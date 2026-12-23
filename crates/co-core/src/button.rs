//! A button on the owner's page: the one act it does, all the owner reads before a press, and what became of the press.
//!
//! The daemon reads a [`Shown`] from GitHub, the page draws it, and a [`Press`] sends back its [`Mark`] alone: a press on
//! anything that has changed since carries another mark. No text comes from the page.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{At, PullRequestRef, Repo, RunRef, Sha};

/// What a press does. Each names all that decides what runs, so nothing is looked up or filled in at the press.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "does", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Approves a pull request where its repository asks for that, then merges it.
    Merge {
        /// The pull request.
        pr: PullRequestRef,
        /// The commit it ends at.
        head: Sha,
    },
    /// Approves a pull request.
    Approve {
        /// The pull request.
        pr: PullRequestRef,
        /// The commit it ends at.
        head: Sha,
    },
    /// Starts a workflow on a branch. GitHub starts it on whatever the branch ends at by then.
    StartWorkflow {
        /// The repository.
        repo: Repo,
        /// The workflow's file in `.github/workflows`.
        workflow: String,
        /// The branch.
        branch: String,
        /// The commit the branch ends at.
        head: Sha,
        /// The workflow's inputs, by name.
        inputs: BTreeMap<String, String>,
    },
    /// Runs a workflow run once more.
    Rerun {
        /// The run.
        run: RunRef,
        /// The attempt that ended: a run keeps its number at each.
        attempt: u32,
        /// The commit it runs on.
        head: Sha,
    },
    /// Lets a run go on that waits for an approval.
    ApproveRun {
        /// The run.
        run: RunRef,
        /// The attempt that waits.
        attempt: u32,
        /// The environment it waits for.
        environment: String,
        /// The commit it runs on.
        head: Sha,
    },
    /// Publishes the draft of a release.
    PublishRelease {
        /// The repository.
        repo: Repo,
        /// GitHub's number of the draft.
        release: u64,
        /// The tag it gets.
        tag: String,
        /// The commit the tag names.
        head: Sha,
    },
}

/// All the owner reads before a press.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    /// What a press does.
    pub act: Act,
    /// What GitHub says of its pull request; none for any other act.
    pub request: Option<Request>,
    /// What still has to be read, as a red check: it stops nothing.
    pub notes: Vec<String>,
    /// The second question, where one press isn't enough.
    pub again: Option<String>,
}

/// What GitHub says of a pull request. Its author wrote the title.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// The login of its author.
    pub author: String,
    /// Its title, as written.
    pub title: String,
    /// The branch it goes into.
    pub base: String,
}

/// The digest of a [`Shown`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Mark(String);

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Shown {
    /// Its mark: another one as soon as any part differs.
    pub fn mark(&self) -> Result<Mark, serde_json::Error> {
        Ok(Mark(hex::encode(Sha256::digest(serde_json::to_vec(self)?))))
    }
}

/// A press: the item it stands at, what was read, and the answer to the second question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Press {
    /// The item's number on the owner's list.
    pub item: u32,
    /// The mark of what the owner read.
    pub mark: Mark,
    /// Whether the owner said yes to the second question.
    pub again: bool,
}

/// Where a button stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stand {
    /// It can be pressed.
    Ready {
        /// What the owner reads.
        shown: Box<Shown>,
        /// Its mark.
        mark: Mark,
    },
    /// It can't be pressed.
    Stopped {
        /// Why not, one reason each.
        why: Vec<String>,
    },
    /// It was pressed, and its act runs.
    Pressed {
        /// When.
        at: At,
    },
    /// Its act is done.
    Done {
        /// When.
        at: At,
        /// The page on GitHub that shows it.
        link: String,
    },
    /// Its act failed.
    Failed {
        /// When.
        at: At,
        /// What GitHub answered.
        why: String,
    },
    /// It was pressed and nothing says what became of it. It is never pressed again by itself.
    Unanswered {
        /// When it was pressed.
        at: At,
        /// The page on GitHub to look at.
        link: String,
    },
}
