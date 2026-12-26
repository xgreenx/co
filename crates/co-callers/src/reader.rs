//! What makes the index of a commit, one for each language.

use crate::{
    Bounds,
    Files,
    Index,
    compiled::Build,
    typescript::TypeScript,
};
use co_core::Refusal;
use std::path::Path;

/// Reads the code of one language.
pub trait Reader {
    /// Whether `paths`, those of a commit, hold code that it reads.
    fn reads(&self, paths: &[String]) -> bool;

    /// Whether it starts nothing of the project and is quick, so that it reads the head of each change whole. The changed
    /// files of another are held against the index of a commit before.
    fn heads_whole(&self) -> bool;

    /// The index of `at`, whose folder has the files of that commit with its submodules; else a sentence in our own words
    /// why there is none.
    fn index(&self, at: &Files<'_>) -> Result<Index, Refusal>;
}

/// Whose code is read: a compiler runs its build scripts and macros.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// That of a repository whose changes are reviewed: it runs as any `cargo check` of it does.
    Ours,
    /// Other people's: it runs in a fence of the system, within these bounds.
    Others(Bounds),
}

/// The readers that a commit is given to, each for its own language, with the checkout that they share.
pub struct Readers<'r> {
    /// The folder that is kept for the next commit, and holds nothing else.
    folder: &'r Path,
    /// Whose code it is.
    whose: Whose,
    /// Each with what its code is called.
    each: Vec<(&'static str, Box<dyn Reader + 'r>)>,
}

impl<'r> Readers<'r> {
    /// All there are, which keep their files in `folder`. `program` is this one, which cargo calls in the compiler's place.
    /// Of other people's code Rust alone is read: no fence stands around another reader.
    pub fn all(folder: &'r Path, program: &'r Path, whose: Whose) -> Readers<'r> {
        let rust = Build {
            folder,
            program,
            whose,
        };
        let mut each: Vec<(&str, Box<dyn Reader + 'r>)> = vec![("Rust", Box::new(rust))];
        if whose == Whose::Ours {
            each.push(("JavaScript and TypeScript", Box::new(TypeScript { folder })));
        }
        Readers {
            folder,
            whose,
            each,
        }
    }

    /// The index of `at` with the part of each language that it holds. One that gives none is told as missing; a refusal
    /// where none gives any.
    pub fn index(&self, at: &Files<'_>) -> Result<Index, Refusal> {
        let paths = at.paths()?;
        let mut due = self
            .each
            .iter()
            .filter(|(_, reader)| reader.reads(&paths))
            .peekable();
        if due.peek().is_none() {
            return Err(Refusal::new("it holds no code that can be read here"));
        }
        let code = self.folder.join("code");
        at.lay(&code, self.whose)?;
        let there = Files {
            clone: &code,
            ..*at
        };
        let (mut whole, mut missing): (Option<Index>, Vec<(&str, Refusal)>) =
            (None, Vec::new());
        for (language, reader) in due {
            match reader.index(&there) {
                Ok(part) => match &mut whole {
                    Some(whole) => whole.join(part),
                    None => whole = Some(part),
                },
                Err(why) => missing.push((*language, why)),
            }
        }
        let Some(mut whole) = whole else {
            let each = missing.iter().map(|(_, why)| why.to_string());
            return Err(Refusal::new(each.collect::<Vec<_>>().join("; ")));
        };
        whole.gaps.extend(
            missing
                .iter()
                .map(|(language, why)| format!("The {language} was not read: {why}.")),
        );
        Ok(match self.whose {
            Whose::Ours => whole,
            Whose::Others(_) => whole.cut(),
        })
    }
}
