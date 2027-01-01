//! What this machine kept of the versions of co that it tried, and whether a commit that names one may still merge.

use std::{
    fmt,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Env,
    IfThere as _,
    PullRequestRef,
    Refusal,
    Replace as _,
    Sha,
    VersionMove,
    VersionTried,
    company::ORIGIN_MAIN,
};
use co_github::{
    Commit,
    GitHub,
    Standing,
};
use co_watch::train::{
    End,
    LastCall,
};
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};

use super::{
    fetch::{
        Origins,
        Release,
        Version,
    },
    here::Built,
    next::LAST_CALL,
    notes::{
        Behind,
        Kept,
    },
    pin::{
        LOCKED,
        PIN,
        Pin,
    },
    version::{
        LIVE,
        Passed,
    },
};
use crate::git_in::GitIn;

/// The checkout of a trial, in the folder of its version.
pub(crate) const CHECKOUT: &str = "checkout";
/// What a trial passed on, in the folder of its version.
const TRIAL: &str = "tried.json";
/// The program of a version as it is laid again before its merge, beside it.
const AGAIN: &str = "again";

/// What a version is, in its folder: a tag of GitHub leads to it, and may go while its request is open.
const RELEASE: &str = "release.json";
/// The program that this machine built of a version, beside it.
const PROGRAM: &str = "program";

/// The versions that this machine keeps, each in a folder of its commit's name.
#[derive(Clone, Debug)]
pub(crate) struct Versions(PathBuf);

impl Versions {
    /// How many of the newest keep their folders, the one that serves among them.
    pub(crate) const STAY: usize = 10;

    /// Those in the update's folder `builds`.
    pub(crate) fn of(builds: &Path) -> Versions {
        Versions(builds.join("versions"))
    }

    /// The folder of the version of `rev`.
    pub(crate) fn folder(&self, rev: &Sha) -> PathBuf {
        self.0.join(rev.as_str())
    }

    /// What is kept of the version of `rev`; none where this machine never had its program.
    pub(crate) fn release(&self, rev: &Sha) -> Result<Option<Release>, Refusal> {
        Proofs::read(&self.folder(rev).join(RELEASE))
    }

    /// Where the program that this machine built of `rev` lies.
    pub(crate) fn program(&self, rev: &Sha) -> PathBuf {
        self.folder(rev).join(PROGRAM)
    }

    /// The commit of the kept `version`; none where none has that name.
    pub(crate) fn commit(&self, version: &Version) -> Result<Option<Sha>, Refusal> {
        for rev in self.commits()? {
            if self
                .release(&rev)?
                .is_some_and(|release| release.version() == version)
            {
                return Ok(Some(rev));
            }
        }
        Ok(None)
    }

    /// Whether a program of `rev`, built by this machine, is kept.
    pub(crate) fn has_built(&self, rev: &Sha) -> bool {
        self.program(rev).symlink_metadata().is_ok()
    }

    /// Removes the folder of the version of `rev`, with the checkout of its trial where a stop left one.
    pub(crate) fn forget(&self, rev: &Sha) -> Result<(), Refusal> {
        let own = self.folder(rev);
        let gone = fs::remove_dir_all(&own).if_there();
        gone.map(drop)
            .map_err(|e| Refusal::new(format!("{}: {e}", own.display())))
    }

    /// Keeps `built`, the program that this machine built of `rev`, and its record last: a program without one was never
    /// built.
    pub(crate) fn keep_built(&self, rev: &Sha, built: Built) -> Result<(), Refusal> {
        self.drop_built(rev)?;
        let own = self.folder(rev);
        let record = serde_json::to_vec(&Release::built_here(rev, built.sum))
            .map_err(Refusal::of)?;
        fs::create_dir_all(&own)
            .and_then(|()| self.program(rev).replace_synced(&built.program))
            .and_then(|()| own.join(RELEASE).replace_synced(&record))
            .map_err(|e| Refusal::new(format!("{}: {e}", own.display())))
    }

    /// Removes the program that this machine built of `rev`, its record first: a record alone would name a program that is
    /// not there.
    pub(crate) fn drop_built(&self, rev: &Sha) -> Result<(), Refusal> {
        for file in [self.folder(rev).join(RELEASE), self.program(rev)] {
            fs::remove_file(&file)
                .if_there()
                .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
        }
        Ok(())
    }

    /// The commits that have a folder.
    pub(crate) fn commits(&self) -> Result<Vec<Sha>, Refusal> {
        let unread = |e| Refusal::new(format!("{}: {e}", self.0.display()));
        let Some(folders) = fs::read_dir(&self.0).if_there().map_err(unread)? else {
            return Ok(Vec::new());
        };
        let mut commits = Vec::new();
        for folder in folders {
            let name = folder.map_err(unread)?.file_name();
            // Other files of the way lie beside the folders.
            commits.extend(name.to_str().and_then(|name| name.parse::<Sha>().ok()));
        }
        Ok(commits)
    }
}

/// What a trial passed on.
#[derive(Serialize, Deserialize)]
pub(crate) struct Tried {
    /// The commit of the request that names the version.
    pub(crate) head: Sha,
    /// Whether the request takes the version after it back.
    pub(crate) back: bool,
    /// The files that the version laid in the checkout, which the request brings beside the pin.
    #[serde(default)]
    pub(crate) laid: Vec<String>,
}

impl Tried {
    /// What the last trial of `version` passed on, in the trials' `folder`; none without one that passed.
    pub(crate) fn of(folder: &Path, version: &Commit) -> Result<Option<Tried>, Refusal> {
        Proofs::read(&folder.join(version.rev.as_str()).join(TRIAL))
    }
}

/// The trials' folder, beside where the main checkout and GitHub are read.
pub struct Proofs<'a> {
    /// The main checkout.
    main: GitIn<'a>,
    /// Where a version's commit, its checks and its program are read.
    github: &'a dyn GitHub,
    /// The folder of the trials, one for each commit.
    versions: Versions,
    /// The history of co's repository, beside them.
    kept: Kept<'a>,
}

impl<'a> Proofs<'a> {
    /// Those of the main checkout `main`, whose updates build in the folder `builds`.
    pub fn of(
        main: &'a Path,
        env: &'a Env,
        github: &'a dyn GitHub,
        builds: &Path,
    ) -> Proofs<'a> {
        Proofs {
            main: GitIn::of(main, env),
            github,
            versions: Versions::of(builds),
            kept: Kept::of(main, env, builds),
        }
    }
}

impl Proofs<'_> {
    /// Refused unless `head`, the request of a version, is still right just before it merges: it is the commit that the
    /// version's trial on this machine passed, it changes the pin alone, what it pins is sound and does not lie behind
    /// what main names, and the version before it passed its look.
    pub fn merges(&self, head: &Sha) -> Result<(), Refusal> {
        let (commit, tried) = self.moved_alone(head)?;
        if !self.stands(head)? {
            return Err(Refusal::new(format!(
                "{head} was tried over another version than main names now"
            )));
        }
        let named = self.pin(&ORIGIN_MAIN)?.source();
        if !tried.back && self.kept.is_behind(&commit, &named)? {
            return Err(Behind {
                version: commit,
                named,
            }
            .into());
        }
        if let Some(before) = self.unwatched(head)? {
            return Err(Refusal::new(format!(
                "{before}, which serves, has not passed its look"
            )));
        }
        self.sound(&commit, head)
    }

    /// The move of the request `pr` from one version to another. Refused unless its head `head` is the commit that the trial on
    /// this machine passed, and changes the pin alone.
    pub fn version(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<VersionTried, Refusal> {
        let (commit, tried) = self.moved_alone(head)?;
        Ok(VersionTried {
            url: pr.clone().into(),
            head: head.clone(),
            moves: VersionMove {
                of: commit.repo,
                from: self.pin(&format!("{head}^"))?.source().rev,
                to: commit.rev,
                back: tried.back,
            },
            fails: None,
        })
    }

    /// The commit that `head` pins, with its trial. Refused unless that passed `head` itself, and it changes the pin alone.
    fn moved_alone(&self, head: &Sha) -> Result<(Commit, Tried), Refusal> {
        let commit = self.pin(head)?.source();
        let tried = self.tried(&commit)?.filter(|tried| tried.head == *head);
        let tried = tried.ok_or_else(|| {
            Refusal::new(format!("no trial of this machine passed {head}"))
        })?;
        let changed = self.main.git(&[
            "diff",
            "--name-only",
            "-z",
            &format!("{ORIGIN_MAIN}...{head}"),
        ])?;
        if let Some(other) = changed
            .split_terminator('\0')
            .find(|path| ![PIN, LOCKED].contains(path))
        {
            return Err(Refusal::new(format!(
                "{head} changes {other}, which is no part of the pin"
            )));
        }
        Ok((commit, tried))
    }

    /// Whether origin's main still names the version over which `head`, the request of another one, was tried.
    pub(crate) fn stands(&self, head: &Sha) -> Result<bool, Refusal> {
        let over = self.pin(&format!("{head}^"))?.source();
        Ok(over == self.pin(&ORIGIN_MAIN)?.source())
    }

    /// The version that origin's main names while its look has not passed, for which `head`, the request of the next one,
    /// waits; none where `head` is a way back, or where main names a commit without a version, which nobody looks at.
    pub(crate) fn unwatched(&self, head: &Sha) -> Result<Option<Commit>, Refusal> {
        if self
            .tried(&self.pin(head)?.source())?
            .is_some_and(|tried| tried.back)
        {
            return Ok(None);
        }
        let pin = self.pin(&ORIGIN_MAIN)?;
        if pin.version().is_none() {
            return Ok(None);
        }
        let named = pin.source();
        Ok((!self.looked(&named)?).then_some(named))
    }

    /// Whether the version that `head` requests waits for its checks on main: they have not passed. A way back brings what has
    /// served.
    pub fn unchecked(&self, head: &Sha) -> Result<bool, Refusal> {
        let commit = self.pin(head)?.source();
        if self.tried(&commit)?.is_some_and(|tried| tried.back) {
            return Ok(false);
        }
        let checked = Commit::checked_on_main(&commit.repo, self.github);
        let checked = checked.map_err(Refusal::of)?;
        Ok(checked.standing(&commit, self.github)? != Standing::Passed)
    }

    /// Whether `version` passed its look.
    pub(crate) fn looked(&self, version: &Commit) -> Result<bool, Refusal> {
        Ok(self.kept::<Passed>(version, LIVE)?.is_some())
    }

    /// Whether the daemon's last call stopped, as at a look that failed.
    pub(crate) fn stopped(&self) -> Result<bool, Refusal> {
        let last = Proofs::read::<LastCall>(&self.versions.0.join(LAST_CALL))?;
        Ok(last.is_some_and(|last| matches!(last.end, End::Stopped(_))))
    }

    /// Refused unless what `head` pins is `commit`, on main with its checks passed, and a program of the pinned checksum
    /// with its signed record, or the one that this machine built and keeps.
    pub(crate) fn sound(&self, commit: &Commit, head: &Sha) -> Result<(), Refusal> {
        commit.prove(self.github)?;
        let again = self.own(commit).join(AGAIN);
        let origins = Origins {
            github: self.github,
            env: self.main.env,
            versions: self.versions.clone(),
        };
        let laid = Some(self.pin(head)?)
            .filter(|pin| pin.rev() == commit.rev.as_str())
            .and_then(|pin| pin.lay(&origins, &again))
            .ok_or_else(|| Refusal::new(format!("{head} pins no program of {commit}")))?;
        laid.map_err(Refusal::of)?;
        fs::remove_file(&again)
            .map_err(|e| Refusal::new(format!("{}: {e}", again.display())))
    }

    /// The pin at `head`.
    fn pin(&self, head: &(impl fmt::Display + ?Sized)) -> Result<Pin, Refusal> {
        let manifest = self.main.git(&["show", &format!("{head}:{PIN}")])?;
        let pin = Pin::of(&manifest).map_err(Refusal::of)?;
        pin.ok_or_else(|| Refusal::new(format!("{PIN} pins no commit")))
    }

    /// The folder of the trials, in the update's folder `builds`.
    pub(crate) fn folder_in(builds: &Path) -> PathBuf {
        Versions::of(builds).0
    }

    /// The versions that this machine keeps.
    pub(crate) fn versions(&self) -> &Versions {
        &self.versions
    }

    /// Keeps what the version `release` of `commit` is.
    pub(crate) fn released(
        &self,
        commit: &Commit,
        release: &Release,
    ) -> Result<(), Refusal> {
        self.keep(commit, RELEASE, release)
    }

    /// The folder of the trial of `version`.
    pub(crate) fn own(&self, version: &Commit) -> PathBuf {
        self.versions.folder(&version.rev)
    }

    /// What the last trial of `version` on this machine passed on; none without one that passed.
    pub(crate) fn tried(&self, version: &Commit) -> Result<Option<Tried>, Refusal> {
        Tried::of(&self.versions.0, version)
    }

    /// Keeps what the trial of `version` passed on.
    pub(crate) fn passed(&self, version: &Commit, tried: &Tried) -> Result<(), Refusal> {
        self.keep(version, TRIAL, tried)
    }

    /// What `file` keeps of `version`; none where it is not there.
    pub(crate) fn kept<T: DeserializeOwned>(
        &self,
        version: &Commit,
        file: &str,
    ) -> Result<Option<T>, Refusal> {
        Proofs::read(&self.own(version).join(file))
    }

    /// What `file` keeps; none where it is not there.
    fn read<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, Refusal> {
        let unread = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let text = fs::read(file)
            .if_there()
            .map_err(|e| unread(e.to_string()))?;
        text.map(|text| serde_json::from_slice(&text).map_err(|e| unread(e.to_string())))
            .transpose()
    }

    /// Forgets what `file` keeps of `version`.
    pub(crate) fn forget(&self, version: &Commit, file: &str) -> Result<(), Refusal> {
        let file = self.own(version).join(file);
        let gone = fs::remove_file(&file).if_there();
        gone.map(drop)
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))
    }

    /// Keeps `what` of `version` in `file`.
    pub(crate) fn keep(
        &self,
        version: &Commit,
        file: &str,
        what: &impl Serialize,
    ) -> Result<(), Refusal> {
        let own = self.own(version);
        let file = own.join(file);
        let unwritten = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let text = serde_json::to_vec(what).map_err(|e| unwritten(e.to_string()))?;
        fs::create_dir_all(&own)
            .and_then(|()| file.replace_with(&text))
            .map_err(|e| unwritten(e.to_string()))
    }
}
