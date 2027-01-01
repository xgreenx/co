//! approvals.toml: the roles, and who may ready, merge, release or push.

use std::{
    collections::BTreeMap,
    iter,
    ops::Range,
    path::PathBuf,
    str::FromStr,
    sync::Arc,
};

use regex::{
    Match,
    Regex,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    globs::Paths,
    named,
    seen::AsSeen,
    subject::Repo,
};

use super::{
    Build,
    ConfigError,
    Group,
    merge::{
        MergeRow,
        MergeTable,
    },
};

/// A gate of approvals.toml.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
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
    const ALL: [GateName; 4] = [
        GateName::Ready,
        GateName::Merge,
        GateName::Release,
        GateName::Push,
    ];
}

crate::named!(GateName);

impl FromStr for GateName {
    type Err = ConfigError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        named(text).ok_or_else(|| ConfigError::Unknown {
            what: "gate",
            named: vec![text.to_owned()],
            known: GateName::ALL.iter().map(|g| g.to_string()).collect(),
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

    /// Whether it needs a verdict in each repo that a rule for `repo` holds in, where `*` is every repo.
    pub(crate) fn asks_wherever(&self, repo: &str) -> bool {
        let named = self.requires.values().filter(|_| repo == "*");
        let mut asked = named.map(Vec::as_slice).chain([self.requires_for(repo)]);
        asked.all(|groups| !groups.is_empty())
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
    push: PushRow,
}

/// `[gate.push]`: a gate, and the approve each path asks for.
#[derive(Deserialize)]
struct PushRow {
    #[serde(flatten)]
    gate: GateRow,
    #[serde(default)]
    asked: Vec<PushAsked>,
}

/// A row of `[[gate.push.asked]]`: a push that changes one of `globs` in one of `repos` goes once an approve of `role`
/// at the pushed commit carries `check`, given by a member who neither pushes it nor asked for it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PushAsked {
    repos: Vec<Repo>,
    globs: Paths,
    /// The role whose approve it asks for.
    pub role: String,
    /// The check that approve carries.
    pub check: String,
}

/// The most bytes that name a credential before its value, as `secret_access_key=` does.
const LONGEST_NAME: usize = 64;

/// The shapes of a credential that a table of approvals.toml refuses.
#[derive(Deserialize)]
pub struct CredentialShapes {
    refuse: Vec<String>,
}

impl CredentialShapes {
    /// How the line that opens a key begins; its end has `END` in place of `BEGIN`.
    pub const OPENS: &str = "-----BEGIN ";

    /// Its patterns, `table` named in an error; an empty list would let every credential pass.
    pub fn patterns(&self, table: &str) -> Result<Arc<[Regex]>, ConfigError> {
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

    /// Each credential of the kind `shape` in `text`. What a shape's `mixed` group names, when it has one, holds a digit
    /// and a letter: a word alone is none, and another credential may begin inside it.
    pub fn each<'t>(shape: &Regex, text: &'t str) -> impl Iterator<Item = Match<'t>> {
        let mut from = 0;
        iter::from_fn(move || {
            loop {
                text.get(from..)?;
                let found = shape.captures_at(text, from)?;
                let whole = found.get(0)?;
                let first = text
                    .get(whole.start()..)?
                    .chars()
                    .next()
                    .map_or(1, char::len_utf8);
                let next = whole.start() + first;
                match found
                    .name("mixed")
                    .filter(|value| !CredentialShapes::mixed(value.as_str()))
                {
                    // A later start inside the word ends where it ends, no more mixed; what counts has its name near there.
                    Some(word) => {
                        let name = text
                            .floor_char_boundary(word.end().saturating_sub(LONGEST_NAME));
                        from = name.max(word.start()).max(next);
                    }
                    None => {
                        from = whole.end().max(next);
                        return Some(whole);
                    }
                }
            }
        })
    }

    fn mixed(value: &str) -> bool {
        let has = |kind: fn(&char) -> bool| value.chars().any(|c| kind(&c));
        has(char::is_ascii_digit) && has(char::is_ascii_alphabetic)
    }
}

#[derive(Default, Deserialize)]
struct Store {
    #[serde(default)]
    writer: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ApprovalsFile {
    roles: Vec<String>,
    #[serde(default)]
    store: Store,
    threads: CredentialShapes,
    notes: CredentialShapes,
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
    /// The approve each path a reviewed push changes asks for.
    push_asked: Vec<PushAsked>,
    /// Shared by its copies: each copy of a pattern would keep a search's memory of its own.
    secrets: Arc<[Regex]>,
    /// The kinds of credential refused in a note alone.
    note_secrets: Arc<[Regex]>,
    /// The checkout that alone writes the company's task store; where the file names none, the main checkout of the
    /// settings writes it. Its `~/` is the user's home as the user database has it, which no variable moves.
    pub writer: Option<PathBuf>,
}

impl Approvals {
    /// The first credential-shaped string in `text`, shortened, or none.
    pub fn secret(&self, text: &str) -> Option<String> {
        Approvals::found(&self.secrets, text)
    }

    /// Where each credential-shaped string stands in `text`, in its order; those that touch one another as one.
    pub fn secrets_in(&self, text: &str) -> Vec<Range<usize>> {
        let kinds = self.secrets.iter();
        let mut found: Vec<Range<usize>> = kinds
            .flat_map(|kind| CredentialShapes::each(kind, text))
            .map(|found| {
                // What follows the line that opens a key is part of it, up to its closing line, or to the end without one.
                let opens = found.as_str().find(CredentialShapes::OPENS);
                let end = opens.map_or(found.end(), |at| {
                    let closing = found.as_str()[at..].replacen("BEGIN", "END", 1);
                    let closes = text[found.end()..].find(&closing);
                    closes.map_or(text.len(), |at| found.end() + at + closing.len())
                });
                found.start()..end
            })
            .collect();
        found.sort_by_key(|one| one.start);
        found.dedup_by(|next, one| {
            let touches = next.start <= one.end;
            if touches {
                one.end = one.end.max(next.end);
            }
            touches
        });
        found
    }

    /// The first credential-shaped string in `text`, shortened, or none: also one that marks a reader does not see split.
    pub fn split_secret(&self, text: &str) -> Option<String> {
        self.secret(text)
            .or_else(|| text.readings().find_map(|text| self.secret(&text)))
    }

    /// The first credential-shaped string in a note's `text`, shortened, or none: a note is held to more kinds than a
    /// message.
    pub fn note_secret(&self, text: &str) -> Option<String> {
        self.secret(text)
            .or_else(|| Approvals::found(&self.note_secrets, text))
    }

    /// The shape by which `text` holds a credential that a note may not, as the settings write it, or none.
    pub fn note_shape(&self, text: &str) -> Option<&str> {
        let mut shapes = self.secrets.iter().chain(&*self.note_secrets);
        shapes
            .find(|shape| CredentialShapes::each(shape, text).next().is_some())
            .map(Regex::as_str)
    }

    fn found(kinds: &[Regex], text: &str) -> Option<String> {
        let found = kinds
            .iter()
            .find_map(|kind| CredentialShapes::each(kind, text).next())?;
        Some(format!(
            "{}…",
            found.as_str().chars().take(6).collect::<String>()
        ))
    }

    /// The row of `[[gate.push.asked]]` that names `path` of `repo`, the first where several do.
    pub fn push_asked(&self, repo: &Repo, path: &str) -> Option<&PushAsked> {
        self.push_asked
            .iter()
            .find(|row| row.repos.contains(repo) && row.globs.hold(path))
    }

    /// The gate `name`; every gate is present once loaded.
    pub fn gate(&self, name: GateName) -> Option<&Gate> {
        self.gates.get(&name)
    }
}

impl TryFrom<ApprovalsFile> for Approvals {
    type Error = ConfigError;

    fn try_from(raw: ApprovalsFile) -> Result<Approvals, ConfigError> {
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
            (GateName::Push, push.gate.gate(GateName::Push)),
        ]);
        let secrets = raw.threads.patterns("threads")?;
        let note_secrets = raw.notes.patterns("notes")?;
        let writer = match raw.store.writer {
            Some(path) => Some(Build::expanded(path)?),
            None => None,
        };
        Ok(Approvals {
            roles: raw.roles,
            gates,
            merge,
            push_asked: push.asked,
            secrets,
            note_secrets,
            writer,
        })
    }
}
