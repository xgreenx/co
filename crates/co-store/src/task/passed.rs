//! The files of a request that a team lead let pass unread.

use std::collections::BTreeMap;

use co_core::{
    LintsPassed,
    Sha,
    UnreadFiles,
};

/// The files of one request that its merge waits for no lint at, with these lints.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassedFiles {
    /// Those of each of its commits.
    always: UnreadFiles,
    /// Those of one commit alone.
    of: BTreeMap<Sha, UnreadFiles>,
}

impl PassedFiles {
    /// Adds what `passed` lets pass.
    pub(crate) fn join(&mut self, passed: &LintsPassed) {
        let files = match &passed.sha {
            Some(sha) => self.of.entry(sha.clone()).or_default(),
            None => &mut self.always,
        };
        files.join(&passed.files);
    }

    /// Those that pass at `head`.
    pub fn at(&self, head: &Sha) -> UnreadFiles {
        let mut files = self.always.clone();
        if let Some(of_head) = self.of.get(head) {
            files.join(of_head);
        }
        files
    }
}
