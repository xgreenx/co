//! What a change says by its own two sides: a repository needs no list for it.

use std::collections::BTreeSet;

use crate::{
    apart::Sides,
    find::{
        Found,
        Gap,
        LintName,
        Linted,
    },
};

/// A file that a change touches, as it was before and is after.
#[derive(Clone, Copy, Debug)]
pub struct Edited<'c> {
    /// Its path after the change, or before it where the change deletes the file.
    pub path: &'c str,
    /// Its text before; none for a new file.
    pub before: Option<&'c str>,
    /// Its text after; none for a deleted one.
    pub after: Option<&'c str>,
    /// Its text at the head of each other change that this one stands on: what those add is none of this one's.
    pub below: &'c [String],
}

/// What a change adds.
#[derive(Debug, Default)]
pub struct Added {
    /// The files that do not read after the change, each with why; nothing is said of them.
    pub unread: Vec<(String, String)>,
    /// What the lints that read one file at a time find.
    pub found: Vec<Found>,
    /// The lints that ran.
    pub read: BTreeSet<LintName>,
}

impl Added {
    /// What the `lints` said of the `files` that a change touches, each with its path; without its sides where it ended who
    /// read it.
    pub(crate) fn by<'p>(
        lints: BTreeSet<LintName>,
        files: impl Iterator<Item = (&'p str, Option<Sides>)>,
    ) -> Added {
        let mut added = Added {
            read: lints,
            ..Added::default()
        };
        for (path, sides) in files {
            let unread = match sides {
                Some(Sides { found, unread }) => {
                    added.found.extend(found);
                    unread
                }
                None => Some("it nests too deep or takes too long".to_owned()),
            };
            added
                .unread
                .extend(unread.map(|why| (path.to_owned(), why)));
        }
        added
    }

    /// What the lints say of the change.
    pub fn linted(self) -> Linted {
        let mut linted = Linted {
            finds: self.found,
            ..Linted::default()
        };
        for name in self.read {
            let missed = self.unread.iter();
            let missed = missed.filter(|(path, _)| name.reads_text(path));
            let missed = missed.map(|(path, why)| (path.clone(), Gap::Tool(why.clone())));
            let missed = missed.collect();
            linted.looks.insert(name, missed);
        }
        linted
    }
}
