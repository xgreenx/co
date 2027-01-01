//! What an index tells of a part of its commit that was not read.

use co_core::SolidityPath as _;
use std::{
    fmt,
    path::Path,
};

/// How many parts that are missing for one reason get a line each.
const EACH: usize = 3;

/// A part of a commit that was not read. An index and its note keep the sentence that tells it, by which the parts of two
/// commits are compared: [`Missing::of`] finds the part again, in the files of an older program too.
///
/// Each place is a folder or a file; the empty one is the top folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Missing<'s> {
    /// All of one language.
    Language(Language),
    /// The Rust of a package or a crate, its tests too.
    Code(&'s str),
    /// The tests alone.
    Tests(&'s str),
    /// An example or a bench.
    Beside(&'s str),
    Contracts(&'s str),
}

/// A language that is read by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// Rust.
    Rust,
    /// JavaScript and TypeScript.
    Scripts,
    /// Solidity.
    Solidity,
}

impl Language {
    /// Whether `file`, one that was read, is of it.
    fn is_of(self, file: &str) -> bool {
        let is_rust = file.ends_with(".rs");
        match self {
            Language::Rust => is_rust,
            Language::Solidity => file.is_solidity(),
            Language::Scripts => !is_rust && !file.is_solidity(),
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Language::Rust => "Rust",
            Language::Scripts => "JavaScript and TypeScript",
            Language::Solidity => "Solidity",
        })
    }
}

/// The sentence that tells it, without its full stop.
impl fmt::Display for Missing<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Missing::Language(language) => write!(f, "The {language} was not read"),
            Missing::Code("") => f.write_str("The code of the top folder was not read"),
            Missing::Code(file) if file.ends_with(".rs") => {
                write!(f, "The code of `{file}` was not read")
            }
            Missing::Code(folder) => write!(f, "The code below `{folder}` was not read"),
            Missing::Tests("") => f.write_str("None of the tests was read"),
            Missing::Tests(file) if file.ends_with(".rs") => {
                write!(f, "The tests of `{file}` were not read")
            }
            Missing::Tests(folder) => {
                write!(f, "None of the tests below `{folder}` was read")
            }
            Missing::Beside(file) => write!(f, "`{file}` was not read"),
            Missing::Contracts("") => {
                f.write_str("The contracts at the top of the repository were not read")
            }
            Missing::Contracts(place) => {
                write!(f, "The contracts in `{place}` were not read")
            }
        }
    }
}

impl<'s> Missing<'s> {
    /// The part that `sentence` tells; none where no part is told so.
    pub(crate) fn of(sentence: &'s str) -> Option<Missing<'s>> {
        let place = sentence.split('`').nth(1).unwrap_or_default();
        let parts = [
            Missing::Language(Language::Rust),
            Missing::Language(Language::Scripts),
            Missing::Language(Language::Solidity),
            Missing::Code(place),
            Missing::Tests(place),
            Missing::Beside(place),
            Missing::Contracts(place),
        ];
        parts.into_iter().find(|part| part.to_string() == sentence)
    }

    /// Whether `sentence` tells that the Rust of the top folder was not read, which clippy cannot have looked at then.
    pub(crate) fn is_of_root(sentence: &str) -> bool {
        matches!(
            Missing::of(sentence),
            Some(
                Missing::Language(Language::Rust)
                    | Missing::Code("")
                    | Missing::Tests("")
            )
        )
    }

    /// The part that `sentence` tells, where it lies in one of `lacked`.
    pub(crate) fn inside(
        sentence: &'s str,
        lacked: &[Missing<'_>],
    ) -> Option<Missing<'s>> {
        Missing::of(sentence).filter(|part| lacked.iter().any(|one| one.holds(*part)))
    }

    fn language(self) -> Language {
        match self {
            Missing::Language(language) => language,
            Missing::Code(_) | Missing::Tests(_) | Missing::Beside(_) => Language::Rust,
            Missing::Contracts(_) => Language::Solidity,
        }
    }

    /// Where it lies; none where it is all of a language.
    fn place(self) -> Option<&'s str> {
        match self {
            Missing::Language(_) => None,
            Missing::Code(place)
            | Missing::Tests(place)
            | Missing::Beside(place)
            | Missing::Contracts(place) => Some(place),
        }
    }

    /// Whether `other` lies in it: with the code its tests are missing too.
    fn holds(self, other: Missing<'_>) -> bool {
        let is_of = match self {
            Missing::Tests(_) => matches!(other, Missing::Tests(_)),
            Missing::Beside(_) => matches!(other, Missing::Beside(_)),
            _ => self.language() == other.language(),
        };
        is_of
            && self.place().is_none_or(|place| {
                other
                    .place()
                    .is_some_and(|other| Path::new(other).starts_with(place))
            })
    }

    /// Whether `other` lies in it and was missing with it, whatever else was read there: tests in missing tests, for a file that
    /// was read tells of its code alone; and the tests at the very place of missing code.
    pub(crate) fn takes(self, other: Missing<'_>) -> bool {
        // A folder is told with a slash at its end too.
        let [own, others] = [self, other].map(|part| part.place().map(Path::new));
        let is_sure = matches!(self, Missing::Tests(_)) || own == others;
        is_sure && self.holds(other)
    }

    /// Whether `file`, one that was read, lies in it.
    pub(crate) fn covers(self, file: &str) -> bool {
        self.language().is_of(file)
            && self
                .place()
                .is_none_or(|place| Path::new(file).starts_with(place))
    }

    /// Its place, as a line that tells of several names it.
    pub(crate) fn named(self) -> String {
        match self.place() {
            None | Some("") => "the top folder".to_owned(),
            Some(place) => format!("`{place}`"),
        }
    }

    /// The lines that tell of `parts`, which are missing for one reason: `why`.
    pub(crate) fn told(parts: &[String], why: &str) -> Vec<String> {
        let shown = match parts.len() > EACH {
            true => EACH,
            false => parts.len(),
        };
        let (each, more) = parts.split_at(shown);
        let lines = each.iter().map(|part| format!("- {part}: {why}"));
        let more = (!more.is_empty()).then(|| format!("- {} more: {why}", more.len()));
        lines.chain(more).collect()
    }
}
