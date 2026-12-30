//! The branches that a team lead or the manager keeps apart though they wait in no line. Such a branch opens its own request, a
//! draft too, beside one that changes the same files. The word ends with that request or with the branch.

use std::{
    path::PathBuf,
    sync::Mutex,
};

use co_core::{
    PullRequestRef,
    Repo,
    Whole as _,
};
use co_github::OpenPull;
use serde::{
    Deserialize,
    Serialize,
};

use super::Apart;
use crate::state::{
    StateError,
    StateFile,
};

/// A branch that goes in by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Alone {
    /// Its repository.
    repo: Repo,
    /// Its name.
    branch: String,
    /// By whose word.
    apart: Apart,
    /// Its request; none until a look at the open ones shows it.
    opened: Option<PullRequestRef>,
}

impl Alone {
    pub(crate) fn is(&self, repo: &Repo, branch: &str) -> bool {
        self.repo == *repo && self.branch == branch
    }

    /// Whether its request is the one of `number` in `repo`.
    pub(crate) fn opened(&self, repo: &Repo, number: u64) -> bool {
        let opened = self.opened.as_ref();
        opened.is_some_and(|pr| pr.repo == *repo && pr.number == number)
    }
}

/// All of them, kept in one file.
pub(crate) struct Alones(Mutex<StateFile<Vec<Alone>>>);

impl Alones {
    /// The file's name in the daemon's state.
    pub(crate) const FILE: &'static str = "branches-apart.json";

    /// Those kept at `path`; none where that holds none.
    pub(crate) fn open(path: PathBuf) -> Result<Alones, StateError> {
        let kept = StateFile::open_or_set_aside(path, |error| {
            tracing::warn!(%error, "placeline: which branches go in by themselves has to be said again");
        })?;
        Ok(Alones(Mutex::new(kept)))
    }

    /// Changes them; a change that did not save is lost.
    fn change(&self, change: impl FnOnce(&mut Vec<Alone>)) -> Result<(), StateError> {
        let mut kept = self.0.lock().whole();
        let mut now = kept.state().clone();
        change(&mut now);
        kept.save(&now).map(drop)
    }

    /// The branch `branch` of `repo` goes in by itself, by the word `apart`.
    pub(crate) fn says(
        &self,
        repo: &Repo,
        branch: &str,
        apart: Apart,
    ) -> Result<(), StateError> {
        self.change(|all| {
            let before = all.iter().position(|one| one.is(repo, branch));
            let opened = before.and_then(|at| all.remove(at).opened);
            all.push(Alone {
                repo: repo.clone(),
                branch: branch.to_owned(),
                apart,
                opened,
            });
        })
    }

    /// By whose word the branch `branch` of `repo` goes in by itself; none where nobody said so.
    pub(crate) fn of(&self, repo: &Repo, branch: &str) -> Option<Apart> {
        let kept = self.0.lock().whole();
        let one = kept.state().iter().find(|one| one.is(repo, branch))?;
        Some(one.apart.clone())
    }

    /// Ends the word for each that is `over`.
    pub(crate) fn end(&self, over: impl Fn(&Alone) -> bool) {
        if let Err(error) = self.change(|all| all.retain(|one| !over(one))) {
            tracing::warn!(%error, "placeline: a branch goes in by itself still, though its word is over");
        }
    }

    /// Learns the requests of those of `repo` from its `open` ones, and ends the word for each whose request is open no more.
    pub(crate) fn look(&self, repo: &Repo, open: &[OpenPull]) {
        let learnt = self.change(|all| {
            for one in all.iter_mut().filter(|one| one.repo == *repo) {
                let own = open
                    .iter()
                    .find(|pull| !pull.fork && pull.branch == one.branch);
                if let Some(own) = own {
                    one.opened = Some(own.pr.clone());
                }
            }
            all.retain(|one| {
                one.repo != *repo
                    || one
                        .opened
                        .as_ref()
                        .is_none_or(|own| open.iter().any(|pull| pull.pr == *own))
            });
        });
        if let Err(error) = learnt {
            tracing::warn!(%repo, %error, "placeline: the request of a branch that goes in by itself is not kept");
        }
    }
}
