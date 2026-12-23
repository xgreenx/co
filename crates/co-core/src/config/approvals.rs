//! approvals.toml: the roles, and who may ready, merge, release or push.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use regex::{Captures, Regex};
use serde::Deserialize;

use crate::home::Home;

use super::merge::{MergeRow, MergeTable};
use super::{ConfigError, FormerKey, Group};

/// A gate of approvals.toml.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GateName {
    /// Marking a PR ready.
    Ready,
    /// Merging a PR.
    Merge,
    /// Publishing a release.
    Release,
    /// A push that changes workflows.
    Push,
}

impl GateName {
    const ALL: [GateName; 4] = [GateName::Ready, GateName::Merge, GateName::Release, GateName::Push];

    fn word(self) -> &'static str {
        match self {
            GateName::Ready => "ready",
            GateName::Merge => "merge",
            GateName::Release => "release",
            GateName::Push => "push",
        }
    }
}

impl fmt::Display for GateName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

impl FromStr for GateName {
    type Err = ConfigError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        GateName::ALL
            .into_iter()
            .find(|g| g.word() == text)
            .ok_or_else(|| ConfigError::Unknown {
                what: "gate",
                named: vec![text.to_owned()],
                known: GateName::ALL.iter().map(|g| g.word().to_owned()).collect(),
            })
    }
}

/// A gate: who may run the action, and the verdict groups it needs.
#[derive(Clone, Debug)]
pub struct Gate {
    /// The gate.
    pub name: GateName,
    /// The roles that may run it.
    pub owners: Vec<String>,
    /// The verdict groups, by repo or `*`.
    pub requires: BTreeMap<String, Vec<Group>>,
}

impl Gate {
    /// The verdict groups the gate needs: the repo's own entry, else the one for every repo.
    pub fn requires_for(&self, repo: &str) -> &[Group] {
        self.requires
            .get(repo)
            .or_else(|| self.requires.get("*"))
            .map_or(&[], Vec::as_slice)
    }
}

/// A gate's verdict groups: one list for every repo, or a table by repo.
#[derive(Deserialize)]
#[serde(untagged)]
enum Requires {
    All(Vec<Group>),
    ByRepo(BTreeMap<String, Vec<Group>>),
}

#[derive(Deserialize)]
pub(crate) struct GateRow {
    owners: Vec<String>,
    requires: Requires,
}

impl GateRow {
    pub(crate) fn gate(self, name: GateName) -> Gate {
        let requires = match self.requires {
            Requires::All(groups) => BTreeMap::from([("*".to_owned(), groups)]),
            Requires::ByRepo(table) => table
                .into_iter()
                .map(|(repo, groups)| (repo.to_lowercase(), groups))
                .collect(),
        };
        Gate {
            name,
            owners: self.owners,
            requires,
        }
    }
}

#[derive(Deserialize)]
struct Gates {
    ready: GateRow,
    merge: MergeRow,
    release: GateRow,
    push: GateRow,
}

#[derive(Deserialize)]
struct Refused {
    refuse: Vec<String>,
}

impl Refused {
    /// Its patterns, `table` named in an error; an empty list would let every credential pass.
    fn patterns(&self, table: &str) -> Result<Vec<Regex>, ConfigError> {
        if self.refuse.is_empty() {
            return Err(ConfigError::Empty {
                place: format!("[{table}] refuse"),
            });
        }
        let compiled = |p: &String| {
            Regex::new(p).map_err(|source| ConfigError::Pattern {
                place: format!("[{table}] refuse {p:?}"),
                source,
            })
        };
        self.refuse.iter().map(compiled).collect()
    }
}

#[derive(Default, Deserialize)]
struct Store {
    #[serde(default)]
    writer: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ApprovalsFile {
    roles: Option<Vec<String>>,
    /// The former key of `roles`.
    positions: Option<Vec<String>>,
    #[serde(default)]
    store: Store,
    threads: Refused,
    notes: Refused,
    gate: Gates,
}

/// approvals.toml: the roles, and who may ready, merge, release or push.
#[derive(Clone, Debug)]
pub struct Approvals {
    /// The roles of docs/org.md that a rule of the file may name.
    pub roles: Vec<String>,
    pub(crate) gates: BTreeMap<GateName, Gate>,
    /// How each repository merges.
    pub merge: MergeTable,
    secrets: Vec<Regex>,
    /// The kinds of credential refused in a note alone.
    note_secrets: Vec<Regex>,
    /// The checkout that alone writes the company's task store, none when the file names none. Its `~/` is the user's
    /// home as the user database has it, which no variable moves.
    pub writer: Option<PathBuf>,
}

impl Approvals {
    /// The first credential-shaped string in `text`, shortened, or none.
    pub fn secret(&self, text: &str) -> Option<String> {
        Approvals::found(&self.secrets, text)
    }

    /// The first credential-shaped string in a note's `text`, shortened, or none: a note is held to more kinds than a
    /// message.
    pub fn note_secret(&self, text: &str) -> Option<String> {
        self.secret(text).or_else(|| Approvals::found(&self.note_secrets, text))
    }

    fn found(kinds: &[Regex], text: &str) -> Option<String> {
        let found = kinds.iter().find_map(|kind| {
            let mut all = kind.captures_iter(text).filter(Approvals::counts);
            all.next()?.get(0)
        })?;
        Some(format!("{}…", found.as_str().chars().take(6).collect::<String>()))
    }

    /// Whether what a pattern's `mixed` group names, when it has one, holds a digit and a letter: a word alone is none.
    fn counts(found: &Captures<'_>) -> bool {
        found.name("mixed").is_none_or(|value| {
            let has = |kind: fn(&char) -> bool| value.as_str().chars().any(|c| kind(&c));
            has(char::is_ascii_digit) && has(char::is_ascii_alphabetic)
        })
    }

    /// The gate `name`; every gate is present once loaded.
    pub fn gate(&self, name: GateName) -> Option<&Gate> {
        self.gates.get(&name)
    }
}

impl TryFrom<ApprovalsFile> for Approvals {
    type Error = ConfigError;

    fn try_from(raw: ApprovalsFile) -> Result<Approvals, ConfigError> {
        let former = FormerKey {
            file: "approvals.toml",
            key: "positions",
        };
        let roles = former.or(raw.roles, raw.positions)?.ok_or_else(|| ConfigError::Empty {
            place: "roles of approvals.toml".to_owned(),
        })?;
        let Gates {
            ready,
            merge,
            release,
            push,
        } = raw.gate;
        let (merge_gate, merge) = merge.split();
        let gates = BTreeMap::from([
            (GateName::Ready, ready.gate(GateName::Ready)),
            (GateName::Merge, merge_gate),
            (GateName::Release, release.gate(GateName::Release)),
            (GateName::Push, push.gate(GateName::Push)),
        ]);
        let secrets = raw.threads.patterns("threads")?;
        let note_secrets = raw.notes.patterns("notes")?;
        let writer = match raw.store.writer {
            Some(path) => Some(match path.strip_prefix("~/") {
                Some(rest) => Home::of_user()
                    .map_err(|source| ConfigError::Read {
                        name: "the user database".to_owned(),
                        source,
                    })?
                    .path()
                    .join(rest),
                None => PathBuf::from(path),
            }),
            None => None,
        };
        Ok(Approvals {
            roles,
            gates,
            merge,
            secrets,
            note_secrets,
            writer,
        })
    }
}
