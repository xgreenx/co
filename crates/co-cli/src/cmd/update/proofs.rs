//! What this machine kept of the versions of co that it tried, and whether a commit that names one may still merge.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Env,
    IfThere as _,
    ORIGIN_MAIN,
    Refusal,
    Replace as _,
    Sha,
};
use co_github::{
    Commit,
    GitHub,
};
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};

use super::pin::{
    LOCKED,
    PIN,
    Pin,
};
use crate::git_in::GitIn;

/// The checkout of a trial, in the folder of its version.
pub(crate) const CHECKOUT: &str = "checkout";
/// What a trial passed on, in the folder of its version.
const TRIAL: &str = "tried.json";
/// The program of a version as it is laid again before its merge, beside it.
const AGAIN: &str = "again";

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
    folder: PathBuf,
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
            folder: Proofs::folder_in(builds),
        }
    }
}

impl Proofs<'_> {
    /// Refused unless `head`, the request of a version, is still right just before it merges: it is the commit that the
    /// version's trial on this machine passed, it changes the pin alone, and what it pins is sound.
    pub fn merges(&self, head: &Sha) -> Result<(), Refusal> {
        let commit = self.pin(head)?.source();
        if self.tried(&commit)?.is_none_or(|tried| tried.head != *head) {
            return Err(Refusal::new(format!(
                "no trial of this machine passed {head}"
            )));
        }
        let changed = self.main.git(&[
            "diff",
            "--name-only",
            &format!("{ORIGIN_MAIN}...{head}"),
        ])?;
        if let Some(other) = changed.lines().find(|path| ![PIN, LOCKED].contains(path)) {
            return Err(Refusal::new(format!(
                "{head} changes {other}, which is no part of the pin"
            )));
        }
        self.sound(&commit, head)
    }

    /// Refused unless what `head` pins is `commit`, on main with its checks passed, and a program of the pinned checksum
    /// with its signed record.
    pub(crate) fn sound(&self, commit: &Commit, head: &Sha) -> Result<(), Refusal> {
        commit.prove(self.github)?;
        let again = self.own(commit).join(AGAIN);
        let laid = Some(self.pin(head)?)
            .filter(|pin| pin.rev() == commit.rev.as_str())
            .and_then(|pin| pin.lay(self.github, self.main.env, &again))
            .ok_or_else(|| Refusal::new(format!("{head} pins no program of {commit}")))?;
        laid.map_err(Refusal::of)?;
        fs::remove_file(&again)
            .map_err(|e| Refusal::new(format!("{}: {e}", again.display())))
    }

    /// The pin at `head`.
    fn pin(&self, head: &Sha) -> Result<Pin, Refusal> {
        let manifest = self.main.git(&["show", &format!("{head}:{PIN}")])?;
        let pin = Pin::of(&manifest).map_err(Refusal::of)?;
        pin.ok_or_else(|| Refusal::new(format!("{PIN} pins no commit")))
    }

    /// The folder of the trials, in the update's folder `builds`.
    pub(crate) fn folder_in(builds: &Path) -> PathBuf {
        builds.join("versions")
    }

    /// The folder of the trial of `version`.
    pub(crate) fn own(&self, version: &Commit) -> PathBuf {
        self.folder.join(version.rev.as_str())
    }

    /// What the last trial of `version` on this machine passed on; none without one that passed.
    pub(crate) fn tried(&self, version: &Commit) -> Result<Option<Tried>, Refusal> {
        Tried::of(&self.folder, version)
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
