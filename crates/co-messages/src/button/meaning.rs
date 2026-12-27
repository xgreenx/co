//! `buttons.toml`: what each act behind a button of the owner's page does, in a sentence of the company's own, and which
//! ones take the owner's passkey.

use std::{
    collections::BTreeMap,
    slice,
};

use co_core::{
    Build,
    ConfigError,
    Globs,
    Repo,
};
use serde::Deserialize;

/// The file's name in the build folder.
const FILE: &str = "buttons.toml";

/// An input's value that stands for each value.
const ANY: &str = "*";

/// What the acts behind the buttons do.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Buttons {
    #[serde(default, rename = "act")]
    acts: Vec<Entry>,
}

/// What one kind of act does, in the sentence `says`. A press that comes over the internet takes the owner's passkey unless
/// `passkey` is false.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "does", rename_all = "snake_case", deny_unknown_fields)]
enum Entry {
    /// A merge into `branch`, or an approval, of a pull request that changes `paths`.
    Merge {
        repository: Repo,
        branch: String,
        paths: Globs,
        says: String,
        #[serde(default = "Entry::unsaid")]
        passkey: bool,
    },
    /// A workflow's start on `branch`. `inputs` names each input the start gives, with the values it may have.
    StartWorkflow {
        repository: Repo,
        workflow: String,
        branch: String,
        #[serde(default)]
        inputs: BTreeMap<String, Vec<String>>,
        says: String,
        #[serde(default = "Entry::unsaid")]
        passkey: bool,
    },
    /// Another attempt of a run on `branch`.
    Rerun {
        repository: Repo,
        workflow: String,
        branch: String,
        says: String,
        #[serde(default = "Entry::unsaid")]
        passkey: bool,
    },
    /// The approval of a run on `branch` that waits for `environment`.
    ApproveRun {
        repository: Repo,
        workflow: String,
        branch: String,
        environment: String,
        says: String,
        #[serde(default = "Entry::unsaid")]
        passkey: bool,
    },
}

/// What an act does, as the entries that cover it tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meaning {
    /// Their sentences.
    pub says: String,
    /// Whether a press on it takes the owner's passkey where it comes over the internet: one of them says so.
    pub passkey: bool,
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

    /// Whether an entry that says nothing of the passkey takes it.
    fn unsaid() -> bool {
        true
    }

    fn passkey(&self) -> bool {
        match self {
            Entry::Merge { passkey, .. }
            | Entry::StartWorkflow { passkey, .. }
            | Entry::Rerun { passkey, .. }
            | Entry::ApproveRun { passkey, .. } => *passkey,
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
                Doing::Merge {
                    repo,
                    branch,
                    paths,
                },
            ) => {
                repository == repo
                    && base == branch
                    && paths.iter().any(|path| held.holds(path))
            }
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
                    values.is_some_and(|values| {
                        values.iter().any(|one| one == ANY || one == value)
                    })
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
                Doing::Rerun {
                    repo,
                    workflow,
                    branch,
                },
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
            ) => {
                repository == repo
                    && file == workflow
                    && on == branch
                    && place == environment
            }
            _ => false,
        }
    }
}

impl Buttons {
    /// What `buttons.toml` in `build` says; without the file, nothing is known of any act.
    pub fn of(build: &Build) -> Result<Buttons, ConfigError> {
        let buttons: Buttons = build.read_if_there(FILE)?.unwrap_or_default();
        match buttons.silent() {
            true => Err(ConfigError::Empty {
                place: format!("{FILE}: says"),
            }),
            false => Ok(buttons),
        }
    }

    /// Whether an entry says nothing.
    fn silent(&self) -> bool {
        self.acts.iter().any(|entry| entry.says().trim().is_empty())
    }

    /// What `doing` does: the sentence of each entry that covers it, in the file's order. None where nobody wrote it
    /// down, as for a merge with a path that no entry holds.
    pub fn meaning(&self, doing: Doing<'_>) -> Option<Meaning> {
        let entries: Vec<&Entry> = self
            .acts
            .iter()
            .filter(|entry| entry.covers(doing))
            .collect();
        let whole = match doing {
            Doing::Merge {
                repo,
                branch,
                paths,
            } => paths.iter().all(|path| {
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
            return None;
        }
        let mut says: Vec<&str> = Vec::new();
        for entry in &entries {
            if !says.contains(&entry.says()) {
                says.push(entry.says());
            }
        }
        Some(Meaning {
            says: says.join(" "),
            passkey: entries.iter().any(|entry| entry.passkey()),
        })
    }
}
