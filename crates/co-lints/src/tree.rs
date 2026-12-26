//! A repository at the head of a change, for the lints that compare the change with what it does not touch.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::Globs;
use similar::{
    DiffTag,
    TextDiff,
};

use crate::{
    change::Edited,
    project::Project,
    words::Tongue,
};

/// A repository at the head of a change.
#[derive(Clone, Copy, Debug)]
pub struct Tree<'c> {
    /// The files that the change touches.
    pub changed: &'c [Edited<'c>],
    /// Each file at the head that [`Tree::reads`], by its path.
    pub files: &'c BTreeMap<String, String>,
    /// The files where its programs start; none where nobody named them.
    pub entries: Option<&'c Globs>,
}

impl Tree<'_> {
    /// Whether the lints over a whole repository read the file at `path`.
    pub fn reads(path: &str) -> bool {
        Tongue::of(path).is_some()
    }

    /// What its scripts say of each other.
    pub(crate) fn project(&self) -> Project {
        let texts = self.files.iter();
        Project::of(texts.map(|(path, text)| (path.as_str(), text.as_str())))
    }
}

impl Edited<'_> {
    /// The lines that the change adds or edits, from 1.
    pub(crate) fn added_lines(&self) -> BTreeSet<usize> {
        let (before, after) = (
            self.before.unwrap_or_default(),
            self.after.unwrap_or_default(),
        );
        let diff = TextDiff::from_lines(before, after);
        let edited = diff
            .ops()
            .iter()
            .filter(|op| matches!(op.tag(), DiffTag::Insert | DiffTag::Replace));
        edited
            .flat_map(|op| op.new_range().map(|line| line + 1))
            .collect()
    }
}
