//! The free functions that a change adds, told by its own two sides: a repository needs no list for it.

use crate::free::{Free, NotRust};
use std::fmt;

/// What to do with a function that belongs on a type.
const MEND: &str = "make it a method, or a trait's where the type is another crate's";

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
    /// The files that do not read as Rust after the change; nothing is said of their functions.
    pub unread: Vec<(String, NotRust)>,
}

impl Added {
    /// What the change of `files` adds. A function that stood in the same file by its name, or in any of them by its name
    /// and its type, is not new: it was edited or moved.
    pub fn by(files: &[Edited<'_>]) -> Added {
        let mut added = Added::default();
        let mut stood = Vec::new();
        let mut new = Vec::new();
        for file in files {
            let before = file.before.map_or_else(|| Ok(Vec::new()), Free::of);
            // What a file held that did not read is not known, so nothing in it is called new.
            let Ok(before) = before else { continue };
            let mut before: Vec<Option<Free>> = before.into_iter().map(Some).collect();
            match file.after.map_or_else(|| Ok(Vec::new()), Free::of) {
                Ok(after) => new.extend(after.into_iter().filter_map(|free| {
                    let same = |one: &&mut Option<Free>| one.as_ref().is_some_and(|one| one.name == free.name);
                    match before.iter_mut().find(same) {
                        Some(one) => {
                            *one = None;
                            None
                        }
                        None => Some((file.path.to_owned(), free)),
                    }
                })),
                Err(error) => added.unread.push((file.path.to_owned(), error)),
            }
            stood.extend(before.into_iter().flatten());
        }
        for (path, free) in new {
            let moved = stood.iter().position(|one| one.name == free.name && one.on == free.on);
            match moved {
                Some(at) => drop(stood.swap_remove(at)),
                None => added.new.push((path, free)),
            }
        }
        added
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
        self.unread
            .iter()
            .try_for_each(|(path, error)| writeln!(f, "- {path} does not read, so nothing is said of it: {error}"))
    }
}
