//! Which commits the programs that serve hold: this one, and each other whose commit the settings name.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Refusal,
    Repo,
    Sha,
    Whole as _,
};
use co_github::{
    Arrived,
    GitHubError,
    Mirrors,
};

/// The branch that a program is built from.
pub(crate) const MAIN: &str = "main";

/// Tells whether a program that serves holds a commit of its repository.
pub trait Program: Send + Sync {
    /// Whether it was built from `commit` or a later one.
    fn holds(&self, commit: &Sha) -> Result<bool, GitHubError>;

    /// The commits on its branch that it holds and the program built at `before` doesn't, the oldest first.
    fn brought(&self, before: &str) -> Result<Vec<Arrived>, GitHubError>;
}

/// Tells what serves now.
pub trait Serving: Send + Sync {
    /// What is known of it now.
    fn now(&self) -> Served;
}

/// What serves at one moment.
#[derive(Clone, Default)]
pub struct Served {
    /// The programs whose commits are known, each by its repository.
    pub programs: BTreeMap<Repo, Arc<dyn Program>>,
    /// Why it is not known what else serves. A merge of any other repository waits then; without it, it is live at once.
    pub unread: Option<Refusal>,
}

/// A program built at a commit of main, whose history git tells from a copy of the repository: one read answers for every
/// merge, and none of them takes from GitHub's hourly limit.
pub struct Built {
    repo: Repo,
    commit: String,
    copies: Mirrors,
    /// The history of `commit`, which never changes, once it was read. Its lock is held through that read, so whoever asks
    /// meanwhile waits for it.
    history: Mutex<Option<HashSet<Sha>>>,
}

impl Built {
    /// The one built at `commit` of `repo`. Nobody else fetches into `copies`: a fetch lets go what it does not name.
    pub fn at(repo: Repo, commit: impl Into<String>, copies: Mirrors) -> Built {
        Built {
            repo,
            commit: commit.into(),
            copies,
            history: Mutex::default(),
        }
    }

    /// The history as the copy has it, after one fetch where the copy lacks the program's commit.
    fn read(&self) -> Result<HashSet<Sha>, GitHubError> {
        let copy = self.copies.of(&self.repo);
        copy.history(&self.commit).or_else(|_| {
            copy.fetch(&BTreeSet::from([MAIN.to_owned()]), &BTreeSet::new())?;
            copy.history(&self.commit)
        })
    }
}

impl Built {
    /// What `ask` takes from the copy and the history, once the copy has the program's commit.
    fn known<T>(
        &self,
        ask: impl FnOnce(&HashSet<Sha>) -> Result<T, GitHubError>,
    ) -> Result<T, GitHubError> {
        let mut history = self.history.lock().whole();
        let held = match history.take() {
            Some(held) => held,
            None => self.read()?,
        };
        ask(history.insert(held))
    }
}

impl Program for Built {
    fn holds(&self, commit: &Sha) -> Result<bool, GitHubError> {
        self.known(|held| Ok(held.contains(commit)))
    }

    fn brought(&self, before: &str) -> Result<Vec<Arrived>, GitHubError> {
        self.known(|_| self.copies.of(&self.repo).brought(before, &self.commit))
    }
}
