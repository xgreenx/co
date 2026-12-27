//! A change that moves a pinned line (`[[gate.merge.pins]]`) and nothing else.

use co_core::{
    MergeTable,
    PinnedLine,
    Repo,
    Sha,
};
use co_github::FileDiff;

/// A pinned line's move from one commit to another.
pub(crate) struct PinMove<'t> {
    /// The line.
    pub(crate) line: &'t PinnedLine,
    /// The commit it named.
    pub(crate) from: Sha,
    /// The commit it names now.
    pub(crate) to: Sha,
}

impl<'t> PinMove<'t> {
    /// The move that `file`'s change in `repo` makes: it takes out the pinned line and puts one in, and no more.
    pub(crate) fn made(
        table: &'t MergeTable,
        repo: &Repo,
        file: &FileDiff,
    ) -> Option<PinMove<'t>> {
        let named = |pin: &&PinnedLine| pin.repo == *repo && pin.path == file.filename;
        let line = table.pins.iter().find(named)?;
        let commit = |text: &str| -> Option<Sha> {
            let value = text.strip_prefix(&line.key)?.strip_prefix(" = \"")?;
            value.strip_suffix('"')?.parse().ok()
        };
        let [out, put] = file.swapped()?;
        let (from, to) = (commit(out)?, commit(put)?);
        (from != to).then_some(PinMove { line, from, to })
    }
}
