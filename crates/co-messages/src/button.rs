//! A button on the owner's page: the one act it does, all the owner reads before a press, and what became of the press.
//!
//! The daemon reads a [`Shown`] from GitHub, the page draws it, and a [`Press`] sends back its [`Mark`] alone: a press on
//! anything that has changed since carries another mark. No text comes from the page. Several pressed at once are a
//! [`list`].

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use co_core::{At, Lenient, PullRequestRef, Repo, RunRef, Sha};
use co_github::MergeMethod;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

use crate::button::list::ListPress;

pub mod fixed;
pub mod list;

/// What a press does. Each names all that decides what runs, so nothing is looked up or filled in at the press.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "does", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Merges a pull request.
    Merge {
        /// The pull request.
        pr: PullRequestRef,
        /// The commit it ends at.
        head: Sha,
        /// How its commits land on the base.
        how: MergeMethod,
        /// Whether the owner's approval at `head` goes first.
        approves: bool,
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
        /// The workflow.
        workflow: WorkflowFile,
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
        /// Whether it is marked as not ready for production.
        prerelease: bool,
        /// What it says of itself.
        text: String,
        /// The digest GitHub gives of each of its files, by name.
        files: BTreeMap<String, String>,
    },
}

/// The file of a workflow in `.github/workflows`: a bare name, so it stays one part of an address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WorkflowFile(String);

/// A text that is no workflow's file name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a workflow's file: letters, digits, `-`, `_` and `.`, ending in `.yml` or `.yaml`")]
pub struct NotAWorkflowFile;

impl FromStr for WorkflowFile {
    type Err = NotAWorkflowFile;

    fn from_str(name: &str) -> Result<WorkflowFile, NotAWorkflowFile> {
        let stem = name.strip_suffix(".yml").or_else(|| name.strip_suffix(".yaml"));
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        match stem {
            Some(stem) if stem.starts_with(|c: char| c.is_ascii_alphanumeric()) && stem.chars().all(plain) => {
                Ok(WorkflowFile(name.to_owned()))
            }
            _ => Err(NotAWorkflowFile),
        }
    }
}

impl fmt::Display for WorkflowFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for WorkflowFile {
    type Error = NotAWorkflowFile;

    fn try_from(name: String) -> Result<WorkflowFile, NotAWorkflowFile> {
        name.parse()
    }
}

impl From<WorkflowFile> for String {
    fn from(file: WorkflowFile) -> String {
        file.0
    }
}

/// One line of what the owner reads: what it is, and its text as it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownPart {
    /// What it is, in a word or two.
    pub name: String,
    /// Its text.
    pub text: String,
}

impl ShownPart {
    /// The part `name` with `text`.
    pub fn new(name: impl Into<String>, text: impl fmt::Display) -> ShownPart {
        ShownPart {
            name: name.into(),
            text: text.to_string(),
        }
    }
}

impl Act {
    /// The act a stored field holds; none for one of another shape, as a newer `co` may write, so that its item still
    /// reads and has no button. It is for `deserialize_with`.
    pub fn known<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Act>, D::Error> {
        Lenient::deserialize(deserializer).map(Lenient::into_option)
    }

    /// The button's words.
    fn words(&self) -> &'static str {
        match self {
            Act::Merge { .. } => "Merge",
            Act::Approve { .. } => "Approve",
            Act::StartWorkflow { .. } => "Start the workflow",
            Act::Rerun { .. } => "Run it again",
            Act::ApproveRun { .. } => "Let it run",
            Act::PublishRelease { .. } => "Publish the release",
        }
    }

    /// Every part of it, as the owner reads it.
    fn facts(&self) -> Vec<ShownPart> {
        match self {
            Act::Merge {
                pr,
                head,
                how,
                approves,
            } => {
                let approval = if *approves {
                    "yours, given first"
                } else {
                    "none is given"
                };
                vec![
                    ShownPart::new("Pull request", pr),
                    ShownPart::new("Commit", head),
                    ShownPart::new("Merged", how),
                    ShownPart::new("Approval", approval),
                ]
            }
            Act::Approve { pr, head } => vec![ShownPart::new("Pull request", pr), ShownPart::new("Commit", head)],
            Act::StartWorkflow {
                repo,
                workflow,
                branch,
                head,
                inputs,
            } => {
                let facts = [
                    ShownPart::new("Repository", repo),
                    ShownPart::new("Workflow", workflow),
                    ShownPart::new("Branch", branch),
                    ShownPart::new("Commit", head),
                ];
                let inputs = inputs
                    .iter()
                    .map(|(name, value)| ShownPart::new(format!("Input {name}"), value));
                facts.into_iter().chain(inputs).collect()
            }
            Act::Rerun { run, attempt, head } => vec![
                ShownPart::new("Run", run),
                ShownPart::new("Attempt that ended", attempt),
                ShownPart::new("Commit", head),
            ],
            Act::ApproveRun {
                run,
                attempt,
                environment,
                head,
            } => vec![
                ShownPart::new("Run", run),
                ShownPart::new("Attempt", attempt),
                ShownPart::new("Environment", environment),
                ShownPart::new("Commit", head),
            ],
            Act::PublishRelease {
                repo,
                release,
                tag,
                head,
                prerelease,
                text,
                files,
            } => {
                let facts = [
                    ShownPart::new("Repository", repo),
                    ShownPart::new("Draft", release),
                    ShownPart::new("Tag", tag),
                    ShownPart::new("Commit", head),
                    ShownPart::new(
                        "Marked as",
                        if *prerelease { "a pre-release" } else { "a full release" },
                    ),
                    ShownPart::new("Text", text),
                ];
                let files = files
                    .iter()
                    .map(|(name, digest)| ShownPart::new(format!("File {name}"), digest));
                facts.into_iter().chain(files).collect()
            }
        }
    }
}

/// All the owner reads before a press. A page draws the words and the facts, and needs to know no act.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    /// What a press does.
    pub act: Act,
    /// The button's words.
    pub words: String,
    /// Every part of the act, then what else GitHub says, as the author and the title of a pull request.
    pub facts: Vec<ShownPart>,
    /// What still has to be read, as a red check: it stops nothing.
    pub notes: Vec<String>,
    /// The second question, where one press isn't enough.
    pub again: Option<String>,
}

/// The digest of all the owner read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Mark(String);

impl Mark {
    /// The mark of `read`: another one as soon as any part of it differs.
    fn of(read: &impl Serialize) -> Result<Mark, serde_json::Error> {
        Ok(Mark(hex::encode(Sha256::digest(serde_json::to_vec(read)?))))
    }
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Shown {
    /// `act` in words, with what else GitHub says of it in `more`.
    pub fn of(act: Act, more: Vec<ShownPart>, notes: Vec<String>, again: Option<String>) -> Shown {
        let mut facts = act.facts();
        facts.extend(more);
        Shown {
            words: act.words().to_owned(),
            act,
            facts,
            notes,
            again,
        }
    }

    /// Its mark: another one as soon as any part differs.
    pub fn mark(&self) -> Result<Mark, serde_json::Error> {
        Mark::of(self)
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

/// All a page can send: one press each. It names the item it is about, so a press on an old page moves no other one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "send", rename_all = "snake_case", deny_unknown_fields)]
pub enum Sent {
    /// One button.
    Press(Press),
    /// Several at once.
    PressList(ListPress),
    /// Run the item a list stopped at, as the owner has read it now, then the rest.
    GoOn {
        /// The list's number.
        list: u32,
        /// The press on that item.
        press: Press,
    },
    /// Leave the item a list stopped at and run the rest.
    Skip {
        /// The list's number.
        list: u32,
        /// The item it stopped at.
        item: u32,
    },
    /// Start no more of a list. What runs now runs to its end.
    End {
        /// The list's number.
        list: u32,
    },
}

/// What the owner can press now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    /// What the owner reads.
    pub shown: Box<Shown>,
    /// Its mark.
    pub mark: Mark,
}

/// Where a button stands. An act has ended when what it started has: a workflow is done once its run succeeded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stand {
    /// It can be pressed.
    Ready(Ready),
    /// It can't be pressed.
    Stopped {
        /// Why not, one reason each.
        why: Vec<String>,
    },
    /// It was pressed in a list and waits for its turn there.
    Listed {
        /// The list's number.
        list: u32,
    },
    /// It was pressed, and its act runs.
    Pressed {
        /// When.
        at: At,
        /// The page on GitHub to follow it on, once there is one.
        link: Option<String>,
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
        /// The page on GitHub that shows it, where there is one.
        link: Option<String>,
        /// What a press would do now; none where it can't be pressed again.
        next: Option<Ready>,
    },
    /// It was pressed and nothing says what became of it. It is never pressed again by itself.
    Unanswered {
        /// When it was pressed.
        at: At,
        /// The page on GitHub to look at.
        link: String,
    },
}
