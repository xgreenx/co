//! The program that GitHub built of a version of co, fetched from that version's release and taken only where its
//! SHA-256 is the one the pin holds and GitHub's signed record says what built it of the pinned commit.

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
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use super::Step;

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

/// The release that holds the program of a pinned commit, as the pin's `[package.metadata.co]` names it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Release {
    /// Its tag.
    version: Version,
    /// The commit it was built of.
    commit: Sha,
    /// The SHA-256 of its program for each platform the pin knows one of, by the name Rust gives the platform.
    #[serde(default)]
    sha256: BTreeMap<String, Sum>,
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

    /// The address of its program for this platform among the releases of `repo`.
    fn program(&self, repo: &Repo) -> String {
        let platform = Release::platform();
        format!("https://github.com/{repo}/releases/download/{self}/co-{platform}")
    }
}

/// A SHA-256, as `shasum` prints it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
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
            | FetchError::Absent { .. } => Step::Fetch,
            FetchError::Other { .. } => Step::Checksum,
            FetchError::Unsigned { .. } => Step::Record,
            FetchError::Unwritten { .. } => Step::Other,
        }
    }
}

/// A program that came from a release.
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
        let unwritten = FetchError::unwritten(to);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(to)
            .map_err(&unwritten)?;
        let laid = self.write(file, to, || {
            github
                .built(to, commit, WORKFLOW)
                .map_err(|why| FetchError::Unsigned {
                    commit: commit.clone(),
                    why: Box::new(why),
                })
        });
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

impl Release {
    /// The file of the workflow that builds each, as GitHub's events name it.
    pub(crate) fn workflow() -> &'static str {
        WORKFLOW.rsplit_once('/').map_or(WORKFLOW, |(_, file)| file)
    }

    /// Its version.
    pub(crate) fn version(&self) -> &Version {
        &self.version
    }

    /// Lays the program of `commit` for this platform at `to`, fetched with `env`, once its SHA-256 is the pin's and
    /// `github` shows the signed record of what built it. Without both, no file stands there. One that an update cut
    /// short left there goes first.
    pub(crate) fn lay(
        &self,
        commit: &Commit,
        github: &dyn GitHub,
        env: &Env,
        to: &Path,
    ) -> Result<(), FetchError> {
        let program = self.fetch(&commit.repo, &commit.rev, env)?;
        fs::remove_file(to)
            .if_there()
            .map_err(FetchError::unwritten(to))?;
        program.lay(commit, github, to)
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
        for (platform, sum) in &self.sha256 {
            writeln!(f, "sha256.{platform} = \"{sum}\"")?;
        }
        Ok(())
    }
}
