//! approvals.toml's `[[gate.merge.pins]]`: a line of a file that names a commit of another repository.

use serde::Deserialize;
use thiserror::Error;

use super::MergeTable;
use crate::config::Group;
use crate::sha::Sha;
use crate::subject::Repo;

/// A file whose line `key = "<commit>"` may move to another commit on fewer reviews than the file's other lines take.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "PinRow")]
pub(crate) struct Pinned(PinRow);

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PinRow {
    /// The repository that holds the file.
    repo: Repo,
    path: String,
    key: String,
    /// The repository whose commit the line names.
    of: Repo,
    /// The review groups a move of the line needs, in place of all others.
    requires: Vec<Group>,
}

/// A row of `[[gate.merge.pins]]` that asks nobody.
#[derive(Debug, Error)]
#[error("the pins row of {path} in {repo} names no review, or one without a role")]
struct UnaskedPin {
    repo: Repo,
    path: String,
}

impl TryFrom<PinRow> for Pinned {
    type Error = UnaskedPin;

    fn try_from(row: PinRow) -> Result<Pinned, UnaskedPin> {
        match row.requires.is_empty() || row.requires.iter().any(Vec::is_empty) {
            true => Err(UnaskedPin {
                repo: row.repo,
                path: row.path,
            }),
            false => Ok(Pinned(row)),
        }
    }
}

impl Pinned {
    /// The commit that `line` names.
    fn commit(&self, line: &str) -> Option<Sha> {
        let value = line.strip_prefix(&self.0.key)?.strip_prefix(" = \"")?;
        value.strip_suffix('"')?.parse().ok()
    }

    fn is(&self, repo: &Repo, path: &str) -> bool {
        self.0.repo == *repo && self.0.path == path
    }
}

/// A line's move from one commit to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinMove<'t> {
    /// The commits' repository.
    pub of: &'t Repo,
    /// The commit it named.
    pub from: Sha,
    /// The commit it names now.
    pub to: Sha,
    /// The review groups it needs once `to` is proven, in place of all others.
    pub requires: &'t [Group],
}

impl MergeTable {
    /// The groups that the rows of `[[gate.merge.pins]]` ask.
    pub(crate) fn pin_groups(&self) -> impl Iterator<Item = &Group> {
        self.pins.iter().flat_map(|pin| &pin.0.requires)
    }

    /// Whether a line of `path` in `repo` is pinned.
    pub fn pins(&self, repo: &Repo, path: &str) -> bool {
        self.pins.iter().any(|pin| pin.is(repo, path))
    }

    /// The move of the pinned line, when a change of `path` in `repo` takes out the line `out` and puts in `put` alone.
    pub fn pin_move(&self, repo: &Repo, path: &str, [out, put]: [&str; 2]) -> Option<PinMove<'_>> {
        let pin = self.pins.iter().find(|pin| pin.is(repo, path))?;
        let (from, to) = (pin.commit(out)?, pin.commit(put)?);
        (from != to).then_some(PinMove {
            of: &pin.0.of,
            from,
            to,
            requires: &pin.0.requires,
        })
    }
}
