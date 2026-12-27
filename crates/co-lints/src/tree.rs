//! A repository at the head of a change, for the lints that compare the change with what it does not touch.

use std::{
    cell::OnceCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
};

use co_core::Globs;
use similar::{
    DiffTag,
    TextDiff,
};

use crate::{
    change::Edited,
    project::Project,
    words::{
        LONGEST,
        Tongue,
    },
};

/// A repository at the head of a change.
#[derive(Debug)]
pub struct Tree<'c> {
    /// The files that the change touches.
    pub(crate) changed: &'c [Edited<'c>],
    /// Each file at the head that [`Tree::reads`], by its path.
    pub(crate) files: &'c BTreeMap<String, String>,
    /// The files where its programs start; none where nobody named them.
    pub(crate) entries: Option<&'c Globs>,
    /// What its scripts say of each other, and what they said before the change; made for the first lint that asks.
    projects: OnceCell<[Project; 2]>,
}

impl<'c> Tree<'c> {
    /// The repository of `files`, which holds the change of `changed`, whose programs start in `entries`.
    pub(crate) fn of(
        changed: &'c [Edited<'c>],
        files: &'c BTreeMap<String, String>,
        entries: Option<&'c Globs>,
    ) -> Tree<'c> {
        Tree {
            changed,
            files,
            entries,
            projects: OnceCell::new(),
        }
    }

    /// The longest file in bytes that a lint reads.
    pub const LONGEST: u64 = LONGEST as u64;

    /// Whether the lints over a whole repository read the file at `path`.
    pub fn reads(path: &str) -> bool {
        Tongue::of(path).is_some()
    }

    /// What its scripts say of each other, and what they said before the change. A project is long to read, so it is read
    /// once for all lints.
    pub(crate) fn projects(&self) -> &[Project; 2] {
        self.projects.get_or_init(|| {
            let texts = self.files.iter();
            let project =
                Project::of(texts.map(|(path, text)| (path.as_str(), text.as_str())));
            let before = project.before(self.changed);
            [project, before]
        })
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
