//! `buttons.toml`: what each act behind a button of the owner's page does, in a sentence of the company's own.

use std::collections::BTreeMap;
use std::slice;

use serde::Deserialize;

use crate::globs::Globs;
use crate::subject::Repo;

/// An input's value that stands for each value.
const ANY: &str = "*";
/// The word that has an act asked twice, whatever its entry says.
const MAINNET: &str = "mainnet";

/// What the acts behind the buttons do. An act that no entry covers whole is [`Meaning::Unknown`].
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Buttons {
    #[serde(default, rename = "act")]
    acts: Vec<Entry>,
}

/// What one kind of act does. `says` is the sentence; `once` has one press do where it is read.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "does", rename_all = "snake_case", deny_unknown_fields)]
enum Entry {
    /// A merge into `branch`, or an approval, of a pull request that changes `paths`.
    Merge {
        repository: Repo,
        branch: String,
        paths: Globs,
        says: String,
        #[serde(default)]
        once: bool,
    },
    /// A workflow's start on `branch`. `inputs` names each input the start gives, with the values it may have.
    StartWorkflow {
        repository: Repo,
        workflow: String,
        branch: String,
        #[serde(default)]
        inputs: BTreeMap<String, Vec<String>>,
        says: String,
        #[serde(default)]
        once: bool,
    },
    /// Another attempt of a run on `branch`.
    Rerun {
        repository: Repo,
        workflow: String,
        branch: String,
        says: String,
        #[serde(default)]
        once: bool,
    },
    /// The approval of a run on `branch` that waits for `environment`.
    ApproveRun {
        repository: Repo,
        workflow: String,
        branch: String,
        environment: String,
        says: String,
        #[serde(default)]
        once: bool,
    },
}

/// An act, as far as an entry tells it from others.
#[derive(Clone, Copy, Debug)]
pub enum Doing<'a> {
    /// The merge or the approval of a pull request.
    Merge {
        /// Its repository.
        repo: &'a Repo,
        /// The branch it goes into.
        branch: &'a str,
        /// Every path it changes, the old one of a rename too.
        paths: &'a [String],
    },
    /// The start of a workflow.
    StartWorkflow {
        /// Its repository.
        repo: &'a Repo,
        /// Its file's name.
        workflow: &'a str,
        /// The branch it starts on.
        branch: &'a str,
        /// The inputs it is given.
        inputs: &'a BTreeMap<String, String>,
    },
    /// Another attempt of a run.
    Rerun {
        /// Its repository.
        repo: &'a Repo,
        /// Its workflow's file name.
        workflow: &'a str,
        /// The branch of the repository it ran on.
        branch: &'a str,
    },
    /// The approval of a run that waits.
    ApproveRun {
        /// Its repository.
        repo: &'a Repo,
        /// Its workflow's file name.
        workflow: &'a str,
        /// The branch of the repository it runs on.
        branch: &'a str,
        /// The environment it waits for.
        environment: &'a str,
    },
}

/// What an act does, and how often its owner is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Meaning {
    /// Nobody wrote it down, so the owner is asked twice.
    Unknown,
    /// One press is enough.
    Once(String),
    /// The owner is asked twice.
    Twice(String),
}

impl Meaning {
    /// What the act does; none where nobody wrote it down.
    pub fn says(&self) -> Option<&str> {
        match self {
            Meaning::Unknown => None,
            Meaning::Once(says) | Meaning::Twice(says) => Some(says),
        }
    }

    /// The second question; none where one press is enough.
    pub fn again(&self) -> Option<&str> {
        match self {
            Meaning::Unknown => Some("I don't know what this does."),
            Meaning::Once(_) => None,
            Meaning::Twice(says) => Some(says),
        }
    }
}

impl Entry {
    /// Its sentence.
    fn says(&self) -> &str {
        match self {
            Entry::Merge { says, .. }
            | Entry::StartWorkflow { says, .. }
            | Entry::Rerun { says, .. }
            | Entry::ApproveRun { says, .. } => says,
        }
    }

    /// Whether one press is enough.
    fn once(&self) -> bool {
        match self {
            Entry::Merge { once, .. }
            | Entry::StartWorkflow { once, .. }
            | Entry::Rerun { once, .. }
            | Entry::ApproveRun { once, .. } => *once,
        }
    }

    /// Whether it tells what `doing` does; for a merge, what a part of it does.
    fn covers(&self, doing: Doing<'_>) -> bool {
        match (self, doing) {
            (
                Entry::Merge {
                    repository,
                    branch: base,
                    paths: held,
                    ..
                },
                Doing::Merge { repo, branch, paths },
            ) => repository == repo && base == branch && paths.iter().any(|path| held.holds(path)),
            (
                Entry::StartWorkflow {
                    repository,
                    workflow: file,
                    branch: on,
                    inputs: named,
                    ..
                },
                Doing::StartWorkflow {
                    repo,
                    workflow,
                    branch,
                    inputs,
                },
            ) => {
                let given = |(name, value): (&String, &String)| {
                    let values = named.get(name);
                    values.is_some_and(|values| values.iter().any(|one| one == ANY || one == value))
                };
                // An input left out takes the workflow's own value, which nobody read.
                let whole = named.len() == inputs.len() && inputs.iter().all(given);
                repository == repo && file == workflow && on == branch && whole
            }
            (
                Entry::Rerun {
                    repository,
                    workflow: file,
                    branch: on,
                    ..
                },
                Doing::Rerun { repo, workflow, branch },
            ) => repository == repo && file == workflow && on == branch,
            (
                Entry::ApproveRun {
                    repository,
                    workflow: file,
                    branch: on,
                    environment: place,
                    ..
                },
                Doing::ApproveRun {
                    repo,
                    workflow,
                    branch,
                    environment,
                },
            ) => repository == repo && file == workflow && on == branch && place == environment,
            _ => false,
        }
    }
}

impl Doing<'_> {
    /// Whether one of its parts names mainnet.
    fn on_mainnet(self) -> bool {
        let named = |text: &str| text.to_lowercase().contains(MAINNET);
        let (Doing::Merge { repo, branch, .. }
        | Doing::StartWorkflow { repo, branch, .. }
        | Doing::Rerun { repo, branch, .. }
        | Doing::ApproveRun { repo, branch, .. }) = self;
        if named(repo.as_str()) || named(branch) {
            return true;
        }
        match self {
            Doing::Merge { paths, .. } => paths.iter().any(|path| named(path)),
            Doing::StartWorkflow { workflow, inputs, .. } => {
                named(workflow) || inputs.iter().any(|(name, value)| named(name) || named(value))
            }
            Doing::Rerun { workflow, .. } => named(workflow),
            Doing::ApproveRun {
                workflow, environment, ..
            } => named(workflow) || named(environment),
        }
    }
}

impl Buttons {
    /// Whether an entry says nothing.
    pub(crate) fn silent(&self) -> bool {
        self.acts.iter().any(|entry| entry.says().trim().is_empty())
    }

    /// What `doing` does: the sentence of each entry that covers it, in the file's order. It is asked twice where one
    /// of them is, or it or a sentence names mainnet. A merge with a path that no entry holds is unknown whole.
    pub fn meaning(&self, doing: Doing<'_>) -> Meaning {
        let entries: Vec<&Entry> = self.acts.iter().filter(|entry| entry.covers(doing)).collect();
        let whole = match doing {
            Doing::Merge { repo, branch, paths } => paths.iter().all(|path| {
                let path = Doing::Merge {
                    repo,
                    branch,
                    paths: slice::from_ref(path),
                };
                entries.iter().any(|entry| entry.covers(path))
            }),
            _ => true,
        };
        if entries.is_empty() || !whole {
            return Meaning::Unknown;
        }
        let mut says: Vec<&str> = Vec::new();
        for entry in &entries {
            if !says.contains(&entry.says()) {
                says.push(entry.says());
            }
        }
        let says = says.join(" ");
        let mainnet = doing.on_mainnet() || says.to_lowercase().contains(MAINNET);
        match mainnet || entries.iter().any(|entry| !entry.once()) {
            true => Meaning::Twice(says),
            false => Meaning::Once(says),
        }
    }
}
