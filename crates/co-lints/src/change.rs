//! The free functions that a change adds, told by its own two sides: a repository needs no list for it.

use crate::{
    apart::Sides,
    find::{
        Find,
        Found,
        LintName,
        Linted,
    },
    free::Free,
    lints::{
        FREE_FUNCTION,
        Lint,
    },
    standing::MEND,
};
use std::fmt;

/// A file that a change touches, as it was before and is after.
#[derive(Clone, Copy, Debug)]
pub struct Edited<'c> {
    /// Its path after the change, or before it where the change deletes the file.
    pub path: &'c str,
    /// Its text before; none for a new file.
    pub before: Option<&'c str>,
    /// Its text after; none for a deleted one.
    pub after: Option<&'c str>,
}

/// What a change adds.
#[derive(Debug, Default)]
pub struct Added {
    /// The free functions that belong on a type and stood nowhere in the changed files before, each with its file.
    pub new: Vec<(String, Free)>,
    /// The files that do not read as Rust after the change, each with why; nothing is said of their functions.
    pub unread: Vec<(String, String)>,
    /// What the lints that read one file at a time find.
    pub found: Vec<Found>,
}

impl Added {
    /// What a change adds by the `files` it touches, each with its path; without its sides where it ended who read it. A
    /// function that stood in the same file by its name, or in any of them by its name and its type, is not new: it was
    /// edited or moved.
    pub(crate) fn by<'p>(files: impl Iterator<Item = (&'p str, Option<Sides>)>) -> Added {
        let mut added = Added::default();
        let mut stood = Vec::new();
        let mut new = Vec::new();
        for (path, sides) in files {
            let Some(Sides {
                before,
                after,
                found,
            }) = sides
            else {
                let why = "it nests too deep or takes too long".to_owned();
                added.unread.push((path.to_owned(), why));
                continue;
            };
            added.found.extend(found);
            // What a file held that did not read is not known, so nothing in it is called new.
            let Some(before) = before else { continue };
            let mut before: Vec<Option<Free>> = before.into_iter().map(Some).collect();
            match after {
                Ok(after) => new.extend(after.into_iter().filter_map(|free| {
                    let same = |one: &&mut Option<Free>| {
                        one.as_ref().is_some_and(|one| one.name == free.name)
                    };
                    match before.iter_mut().find(same) {
                        Some(one) => {
                            *one = None;
                            None
                        }
                        None => Some((path.to_owned(), free)),
                    }
                })),
                Err(why) => added.unread.push((path.to_owned(), why)),
            }
            stood.extend(before.into_iter().flatten());
        }
        for (path, free) in new {
            let moved = stood
                .iter()
                .position(|one| one.name == free.name && one.on == free.on);
            match moved {
                Some(at) => drop(stood.swap_remove(at)),
                None => added.new.push((path, free)),
            }
        }
        added
    }

    /// What the lints say of the change, the free functions it adds first.
    pub fn linted(self) -> Linted {
        let free = self.new.into_iter().map(|(file, free)| Found {
            lint: LintName::fixed(FREE_FUNCTION),
            file,
            find: Find {
                line: free.line,
                key: format!("fn {}", free.name),
                says: format!("{free}: {MEND}"),
            },
        });
        let unread = self.unread.into_iter();
        Linted {
            read: Lint::by_text().collect(),
            finds: free.chain(self.found).collect(),
            unread: unread
                .map(|(path, why)| format!("{path} does not read, {why}"))
                .collect(),
        }
    }
}

impl fmt::Display for Added {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (path, free) in &self.new {
            writeln!(
                f,
                "- {path}:{}: fn {} belongs on {}: {MEND}",
                free.line, free.name, free.on
            )?;
        }
        self.unread.iter().try_for_each(|(path, why)| {
            writeln!(f, "- {path} does not read, so nothing is said of it: {why}")
        })
    }
}
