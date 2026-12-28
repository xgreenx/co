//! The program that GitHub built of a version of co, fetched from that version's release and taken only where its
//! SHA-256 is the one the pin holds and GitHub's signed record says what built it of the pinned commit. Or the program that
//! this machine built of it, where the pin says so: the one file that it kept, by the same SHA-256.

use std::{
    collections::BTreeMap,
    env::consts::{
        ARCH,
        OS,
    },
    fmt,
    fs::{
        self,
        File,
        OpenOptions,
        Permissions,
    },
    io::{
        self,
        Read as _,
        Write as _,
    },
    os::unix::fs::{
        OpenOptionsExt as _,
        PermissionsExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_command::curl::CurlCall;
use co_core::{
    CommandRunner,
    Env,
    Hex as _,
    IfThere as _,
    Repo,
    Sha,
    System,
    checked_text,
};
use co_github::{
    Commit,
    GitHub,
    GitHubError,
};
use co_sys::PlainFile as _;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use super::{
    Step,
    proofs::Versions,
};

/// How long GitHub has to take the connection.
const CONNECT: Duration = Duration::from_secs(30);
/// How long one fetch may take.
const FETCH: Duration = Duration::from_secs(10 * 60);
/// The most bytes a program has.
const LARGEST: u64 = 500_000_000;
/// The workflow file that builds the program of each release.
const WORKFLOW: &str = ".github/workflows/release.yml";

/// The pin's table that names a release.
const TABLE: &str = "[package.metadata.co]";

/// The machine that built a program in GitHub's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Builder {
    /// The company's own: GitHub has no signed record of what it built.
    Here,
}

/// The release that holds the program of a pinned commit, as the pin's `[package.metadata.co]` names it, and as this machine
/// keeps it once it has the program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Release {
    /// Its tag.
    version: Version,
    /// The commit it was built of.
    commit: Sha,
    /// Who built it; none where GitHub did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    built: Option<Builder>,
    /// The SHA-256 of its program for each platform the pin knows one of, by the name Rust gives the platform.
    #[serde(default)]
    sha256: BTreeMap<String, Sum>,
}

/// A release, as GitHub's REST interface tells it.
#[derive(Deserialize)]
struct Published {
    tag_name: Version,
    target_commitish: String,
    assets: Vec<Asset>,
}

/// A file of a release.
#[derive(Deserialize)]
struct Asset {
    name: String,
    /// `sha256:` and the SHA-256; none of a file from before GitHub told it.
    digest: Option<String>,
}

impl TryFrom<Published> for Release {
    type Error = String;

    fn try_from(published: Published) -> Result<Release, String> {
        let commit: Sha = published.target_commitish.parse().map_err(|_| {
            let named = &published.target_commitish;
            format!("it names {named:?}, which is no commit")
        })?;
        let mut sha256 = BTreeMap::new();
        for asset in published.assets {
            let platform = asset.name.strip_prefix("co-");
            let digest = asset.digest.as_deref();
            let sum = digest.and_then(|digest| digest.strip_prefix("sha256:"));
            // Its other files are the checksum of a program and the licences.
            if let (Some(platform), Some(sum)) = (platform, sum)
                && !platform.contains('.')
            {
                let sum = sum.to_owned().try_into();
                sha256.insert(platform.to_owned(), sum.map_err(|e| format!("{e}"))?);
            }
        }
        Ok(Release {
            version: published.tag_name,
            commit,
            built: None,
            sha256,
        })
    }
}

/// The name of a version, the tag of its release: a number, `0.2.0`, or a state of `main` by the first eight characters of
/// its commit, `main-1a2b3c4d`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version(String);

checked_text!(Version, Version::holds, String, |text| format!(
    "{text:?} is no version, such as \"0.2.0\" or \"main-1a2b3c4d\""
));

impl Version {
    /// What stands before the commit in the name of a state of `main`.
    const STATE: &str = "main-";

    fn holds(text: &str) -> bool {
        if let Some(commit) = text.strip_prefix(Version::STATE) {
            return commit.len() == 8 && commit.is_hex();
        }
        let numbers: Vec<&str> = text.split('.').collect();
        numbers.len() == 3
            && numbers.iter().all(|number| {
                number
                    .parse::<u32>()
                    .is_ok_and(|n| n.to_string() == *number)
            })
    }

    /// Its three numbers, by which versions go; none for a state of `main`.
    pub(crate) fn number(&self) -> Option<Vec<u32>> {
        self.0.split('.').map(|part| part.parse().ok()).collect()
    }

    /// Refuses `commit` where this is a state of `main` whose name has another one. A number says nothing of a commit.
    fn names(&self, commit: &Sha) -> Result<(), FetchError> {
        let named = self.0.strip_prefix(Version::STATE);
        match named.is_none_or(|named| commit.as_str().starts_with(named)) {
            true => Ok(()),
            false => Err(FetchError::Misnamed {
                version: self.to_string(),
                commit: commit.clone(),
            }),
        }
    }

    /// The name of the state of `main` at `commit`.
    pub(crate) fn of_main(commit: &Sha) -> Version {
        let short: String = commit.as_str().chars().take(8).collect();
        Version(format!("{}{short}", Version::STATE))
    }

    /// The address of its program for this platform among the releases of `repo`.
    fn program(&self, repo: &Repo) -> String {
        let platform = Release::platform();
        format!("https://github.com/{repo}/releases/download/{self}/co-{platform}")
    }
}

/// A SHA-256, as `shasum` prints it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sum(String);

checked_text!(
    Sum,
    |text| text.len() == 64 && text.is_hex(),
    String,
    |text| format!("{text:?} is no SHA-256 of 64 characters `0` to `9` and `a` to `f`")
);

impl Sum {
    pub(crate) fn of(bytes: &[u8]) -> Sum {
        Sum(hex::encode(Sha256::digest(bytes)))
    }

    /// Lays the file `program` at `to`, once this is its SHA-256. One that an update cut short left there goes first.
    pub(crate) fn lay_from(&self, program: &Path, to: &Path) -> Result<(), FetchError> {
        let unwritten = FetchError::unwritten(to);
        fs::remove_file(to).if_there().map_err(&unwritten)?;
        let bytes = fs::read(program).map_err(FetchError::unwritten(program))?;
        match Sum::of(&bytes) {
            got if got == *self => Program(bytes).lay_once(to, || Ok(())),
            got => Err(FetchError::Other {
                url: program.display().to_string(),
                got: got.to_string(),
                pinned: self.to_string(),
            }),
        }
    }
}

/// Why a release gave no program.
#[derive(Debug, Error)]
pub enum FetchError {
    /// The release was built of another commit than the pinned one.
    #[error(
        "the release {version} the pin names was built of {commit}, not of the pinned commit"
    )]
    Stale {
        /// The version.
        version: String,
        /// The commit it was built of.
        commit: Sha,
    },
    /// The release is a state of `main` that its name gives another commit.
    #[error("{version} is no release of {commit}: its name has another commit")]
    Misnamed {
        /// The version.
        version: String,
        /// The commit it should be of.
        commit: Sha,
    },
    /// The pin holds no checksum for the platform this program runs on.
    #[error("the pin holds no checksum of {version} for {platform}")]
    NoSum {
        /// The version.
        version: String,
        /// The platform.
        platform: String,
    },
    /// The release has no program for the platform this one runs on.
    #[error(
        "{version} has no program for {platform}: build that version, and put it at bin/co-current"
    )]
    NoProgram {
        /// The version.
        version: String,
        /// The platform.
        platform: String,
    },
    /// The file is not there, or did not come whole.
    #[error("{url} was not fetched: {why}")]
    Absent {
        /// Its address.
        url: String,
        /// Why.
        why: String,
    },
    /// The file came, and is not the pinned one.
    #[error("{url} has the SHA-256 {got}, not the pinned {pinned}")]
    Other {
        /// Its address.
        url: String,
        /// The SHA-256 of what came.
        got: String,
        /// The pinned one.
        pinned: String,
    },
    /// GitHub did not prove by a signed record that [`WORKFLOW`] built the file of the pinned commit: it has none, one of
    /// something else, or gave no answer.
    #[error("GitHub did not prove that {WORKFLOW} built the program of {commit}: {why}")]
    Unsigned {
        /// The pinned commit.
        commit: Commit,
        /// What GitHub answered.
        #[source]
        why: Box<GitHubError>,
    },
    /// The pin says that this machine built the program, and it keeps none such.
    #[error("this machine keeps no program that it built of {commit}: {why}")]
    Unkept {
        /// The pinned commit.
        commit: Sha,
        /// What is missing.
        why: String,
    },
    /// The file was not written.
    #[error("{}: {why}", path.display())]
    Unwritten {
        /// Where.
        path: PathBuf,
        /// Why.
        #[source]
        why: io::Error,
    },
}

impl FetchError {
    /// That `to` was not written, by its cause.
    fn unwritten(to: &Path) -> impl Fn(io::Error) -> FetchError {
        move |why| FetchError::Unwritten {
            path: to.to_owned(),
            why,
        }
    }

    /// The step of an update that it stops.
    pub(crate) fn step(&self) -> Step {
        match self {
            FetchError::Stale { .. }
            | FetchError::Misnamed { .. }
            | FetchError::NoSum { .. }
            | FetchError::NoProgram { .. }
            | FetchError::Absent { .. }
            | FetchError::Unkept { .. } => Step::Fetch,
            FetchError::Other { .. } => Step::Checksum,
            FetchError::Unsigned { .. } => Step::Record,
            FetchError::Unwritten { .. } => Step::Other,
        }
    }
}

/// A program that came from a release, or from what this machine built.
struct Program(Vec<u8>);

impl Program {
    /// Lays it at `to`, where nothing may stand, once `github` shows the signed record that a release built it of
    /// `commit`. Without one, no file stands there.
    fn lay(
        &self,
        commit: &Commit,
        github: &dyn GitHub,
        to: &Path,
    ) -> Result<(), FetchError> {
        self.lay_once(to, || {
            github
                .built(to, commit, WORKFLOW)
                .map_err(|why| FetchError::Unsigned {
                    commit: commit.clone(),
                    why: Box::new(why),
                })
        })
    }

    /// Lays it at `to`, where nothing may stand, once `proven` passes. Without that, no file stands there.
    fn lay_once(
        &self,
        to: &Path,
        proven: impl FnOnce() -> Result<(), FetchError>,
    ) -> Result<(), FetchError> {
        let unwritten = FetchError::unwritten(to);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(to)
            .map_err(&unwritten)?;
        let laid = self.write(file, to, proven);
        if laid.is_err() {
            fs::remove_file(to).if_there().map_err(unwritten)?;
        }
        laid
    }

    /// Writes it to `file`, the new one at `to`, which anybody may run only once `proven` says what built it.
    fn write(
        &self,
        mut file: File,
        to: &Path,
        proven: impl FnOnce() -> Result<(), FetchError>,
    ) -> Result<(), FetchError> {
        let unwritten = FetchError::unwritten(to);
        file.write_all(&self.0).map_err(&unwritten)?;
        proven()?;
        file.set_permissions(Permissions::from_mode(0o755))
            .map_err(unwritten)
    }
}

/// What shows that a program is the one of its release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    /// GitHub's signed record of what built it.
    Built,
    /// Its SHA-256 alone: nobody is signed in to GitHub here, and only then is that enough.
    Hash,
    /// It is the one that serves already.
    Serves,
}

/// What an update says of it.
impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Shown::Built => "fetched the program GitHub built",
            Shown::Hash => {
                "fetched the program by the SHA-256 of its release; nobody is signed in to `gh` here, so GitHub's signed \
                 record of what built it was not read"
            }
            Shown::Serves => "took the program that serves",
        })
    }
}

/// Where a pinned program may come from.
pub(crate) struct Origins<'o> {
    /// Where the signed record of a release's program is read.
    pub(crate) github: &'o dyn GitHub,
    /// The environment of its fetch.
    pub(crate) env: &'o Env,
    /// The versions that this machine keeps, those that it built among them.
    pub(crate) versions: Versions,
}

impl Release {
    /// The file of the workflow that builds each, as GitHub's events name it.
    pub(crate) fn workflow() -> &'static str {
        WORKFLOW.rsplit_once('/').map_or(WORKFLOW, |(_, file)| file)
    }

    /// That of `commit`, whose program with the SHA-256 `sum` this machine built.
    pub(crate) fn built_here(commit: &Sha, sum: Sum) -> Release {
        Release {
            version: Version::of_main(commit),
            commit: commit.clone(),
            built: Some(Builder::Here),
            sha256: BTreeMap::from([(Release::platform(), sum)]),
        }
    }

    /// That of `version` in `repo`, or without one the newest that is no pre-release, as GitHub tells anybody by one answer.
    pub(crate) fn published(
        repo: &Repo,
        version: Option<&Version>,
        env: &Env,
    ) -> Result<Release, FetchError> {
        let which = match version {
            Some(version) => format!("tags/{version}"),
            None => "latest".to_owned(),
        };
        let url = format!("https://api.github.com/repos/{repo}/releases/{which}");
        let answer = Download::of(&url).bytes(env, &System::default())?;
        let unread = |why: String| FetchError::Absent {
            url: url.clone(),
            why,
        };
        let published: Published =
            serde_json::from_slice(&answer).map_err(|e| unread(e.to_string()))?;
        let release = Release::try_from(published).map_err(unread)?;
        let platform = Release::platform();
        match release.sha256.contains_key(&platform) {
            true => Ok(release),
            false => Err(FetchError::NoProgram {
                version: release.version.to_string(),
                platform,
            }),
        }
    }

    /// The commit it was built of.
    pub(crate) fn commit(&self) -> &Sha {
        &self.commit
    }

    /// Its version.
    pub(crate) fn version(&self) -> &Version {
        &self.version
    }

    /// Whether this machine built it, so that GitHub has no signed record of it.
    pub(crate) fn is_ours(&self) -> bool {
        self.built == Some(Builder::Here)
    }

    /// Lays the program of `commit` for this platform at `to`, once its SHA-256 is the pin's: fetched, and only
    /// where GitHub shows the signed record of what built it, or the one that this machine built and keeps, where the pin
    /// says so. Without that, no file stands there. One that an update cut short left there goes
    /// first.
    pub(crate) fn lay(
        &self,
        commit: &Commit,
        origins: &Origins<'_>,
        to: &Path,
    ) -> Result<(), FetchError> {
        let program = match self.built {
            Some(Builder::Here) => self.kept(&commit.rev, &origins.versions)?,
            None => self.fetch(&commit.repo, &commit.rev, origins.env)?,
        };
        fs::remove_file(to)
            .if_there()
            .map_err(FetchError::unwritten(to))?;
        match self.built {
            Some(Builder::Here) => program.lay_once(to, || Ok(())),
            None => program.lay(commit, origins.github, to),
        }
    }

    /// The same for one that no pin names, whose SHA-256 its page gave: that is enough where nobody is signed in to ask
    /// GitHub for the signed record.
    pub(crate) fn lay_unpinned(
        &self,
        commit: &Commit,
        origins: &Origins<'_>,
        to: &Path,
    ) -> Result<Shown, FetchError> {
        let program = self.fetch(&commit.repo, &commit.rev, origins.env)?;
        fs::remove_file(to)
            .if_there()
            .map_err(FetchError::unwritten(to))?;
        match program.lay(commit, origins.github, to) {
            Err(FetchError::Unsigned { why, .. }) if why.nobody_signed_in() => {
                program.lay_once(to, || Ok(())).map(|()| Shown::Hash)
            }
            laid => laid.map(|()| Shown::Built),
        }
    }

    /// The program that this machine built of `rev` and keeps among `versions`, read once, where its record and its bytes
    /// have the SHA-256 of this release.
    fn kept(&self, rev: &Sha, versions: &Versions) -> Result<Program, FetchError> {
        let pinned = self.sum(rev)?;
        let unkept = |why: String| FetchError::Unkept {
            commit: rev.clone(),
            why,
        };
        let record = versions.release(rev).map_err(|e| unkept(e.to_string()))?;
        let record = record
            .filter(Release::is_ours)
            .ok_or_else(|| unkept("it has no record of one".to_owned()))?;
        let file = versions.program(rev);
        let other = |got: &Sum| FetchError::Other {
            url: file.display().to_string(),
            got: got.to_string(),
            pinned: pinned.to_string(),
        };
        let recorded = record.sum(rev)?;
        if recorded != pinned {
            return Err(other(recorded));
        }
        let unread = |e: io::Error| unkept(format!("{}: {e}", file.display()));
        let mut bytes = Vec::new();
        file.open_plain()
            .map_err(unread)?
            .ok_or_else(|| unkept(format!("{} is no plain file", file.display())))?
            .read_to_end(&mut bytes)
            .map_err(unread)?;
        match Sum::of(&bytes) {
            got if got == *pinned => Ok(Program(bytes)),
            got => Err(other(&got)),
        }
    }

    /// The release `version` of `commit`, which no pin names yet, its program for this platform laid at `to` on
    /// the signed record alone. Where something stands at `to`, it stays and nothing is fetched.
    pub(crate) fn unpinned(
        version: Version,
        commit: &Commit,
        github: &dyn GitHub,
        env: &Env,
        to: &Path,
    ) -> Result<Release, FetchError> {
        if to
            .symlink_metadata()
            .if_there()
            .map_err(FetchError::unwritten(to))?
            .is_some()
        {
            return Err(FetchError::unwritten(to)(
                io::ErrorKind::AlreadyExists.into(),
            ));
        }
        version.names(&commit.rev)?;
        let url = version.program(&commit.repo);
        let from = Download::of(&url).redirected();
        let program = Program(from.bytes(env, &System::default())?);
        program.lay(commit, github, to)?;
        Ok(Release {
            version,
            commit: commit.rev.clone(),
            built: None,
            sha256: BTreeMap::from([(Release::platform(), Sum::of(&program.0))]),
        })
    }

    /// `manifest`, which pins `named`, as one that pins this release: its commit in the old one's place, and its lines in
    /// place of those of the release before.
    pub(crate) fn pinned_in(
        &self,
        manifest: &str,
        named: &Commit,
    ) -> Result<String, String> {
        if manifest.matches(named.rev.as_str()).count() == 0 {
            return Err(format!("the manifest does not name {named}"));
        }
        let mut old = false;
        let kept = manifest.lines().filter(|line| {
            if line.starts_with('[') {
                old = line.trim_end() == TABLE;
            }
            !old
        });
        let kept: String = kept.map(|line| format!("{line}\n")).collect();
        let kept = kept.replace(named.rev.as_str(), self.commit.as_str());
        Ok(format!("{}\n\n{self}", kept.trim_end()))
    }

    /// The program of `rev` for this platform out of the releases of `repo`, asked with `env`. One of another SHA-256
    /// is fetched once more, and is the answer unless the right one comes then.
    fn fetch(&self, repo: &Repo, rev: &Sha, env: &Env) -> Result<Program, FetchError> {
        let pinned = self.sum(rev)?.to_string();
        let url = self.version.program(repo);
        let from = Download::of(&url).redirected();
        let fetched = || from.pinned(&pinned, env, &System::default()).map(Program);
        let other = match fetched() {
            Err(other @ FetchError::Other { .. }) => other,
            answer => return answer,
        };
        fetched().map_err(|_| other)
    }

    /// The SHA-256 of the program of `rev` for this platform.
    pub(crate) fn sum(&self, rev: &Sha) -> Result<&Sum, FetchError> {
        let version = self.version.to_string();
        if self.commit != *rev {
            let commit = self.commit.clone();
            return Err(FetchError::Stale { version, commit });
        }
        self.version.names(rev)?;
        let platform = Release::platform();
        self.sha256
            .get(&platform)
            .ok_or(FetchError::NoSum { version, platform })
    }

    /// The platform this program runs on: `aarch64-apple-darwin`.
    fn platform() -> String {
        let system = match OS {
            "macos" => "apple-darwin",
            "linux" => "unknown-linux-gnu",
            other => other,
        };
        format!("{ARCH}-{system}")
    }
}

/// A file at an address, as curl brings it.
pub(crate) struct Download<'d> {
    url: &'d str,
    call: CurlCall,
}

impl Download<'_> {
    /// That at `url`, which https alone brings, from that address and no other.
    pub(crate) fn of(url: &str) -> Download<'_> {
        let call = CurlCall::to(url, FETCH)
            .flag("fail")
            .text("proto", "=https")
            .number("connect-timeout", CONNECT.as_secs())
            .number("max-filesize", LARGEST);
        Download { url, call }
    }

    /// The same by the curl at `program`.
    pub(crate) fn by(self, program: &Path) -> Self {
        Download {
            call: self.call.by(program),
            ..self
        }
    }

    /// The same, also from where the address leads on to.
    fn redirected(self) -> Self {
        let call = self.call.flag("location").text("proto-redir", "=https");
        Download { call, ..self }
    }

    /// What it holds, brought in `env` by `runner`.
    fn bytes(
        &self,
        env: &Env,
        runner: &dyn CommandRunner,
    ) -> Result<Vec<u8>, FetchError> {
        let absent = |why: String| FetchError::Absent {
            url: self.url.to_owned(),
            why,
        };
        let done = runner
            .run(&self.call.command(CONNECT).env(env.clone()))
            .map_err(|e| absent(e.to_string()))?;
        if !done.succeeded() {
            return Err(absent(done.said()));
        }
        Ok(done.stdout)
    }

    /// The same, where its SHA-256 is `pinned`.
    pub(crate) fn pinned(
        &self,
        pinned: &str,
        env: &Env,
        runner: &dyn CommandRunner,
    ) -> Result<Vec<u8>, FetchError> {
        let bytes = self.bytes(env, runner)?;
        let got = Sum::of(&bytes).to_string();
        match got == pinned {
            true => Ok(bytes),
            false => Err(FetchError::Other {
                url: self.url.to_owned(),
                got,
                pinned: pinned.to_owned(),
            }),
        }
    }
}

/// The lines by which a pin names it.
impl fmt::Display for Release {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{TABLE}")?;
        writeln!(f, "version = \"{}\"", self.version)?;
        writeln!(f, "commit = \"{}\"", self.commit)?;
        match self.built {
            Some(Builder::Here) => writeln!(f, "built = \"here\"")?,
            None => {}
        }
        for (platform, sum) in &self.sha256 {
            writeln!(f, "sha256.{platform} = \"{sum}\"")?;
        }
        Ok(())
    }
}
