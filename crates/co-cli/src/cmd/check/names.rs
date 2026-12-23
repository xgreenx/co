//! The company's names and record ids in the lines a change adds. The code of co serves any company, so a name belongs
//! in the settings, and a decision, a task or a message in the commit's text.

use std::borrow::Cow;
use std::fmt;
use std::path::Path;

use co_core::ConfigError;
use regex::{Match, Regex};

use super::rules::Added;

/// The build folder's file of names, a pattern a line. In a folder that lies in the checked workspace a pattern is
/// written so that it does not find itself: `A[d]a`.
pub const FILE: &str = "company.words";
/// A decision's, a task's or another record's id. An example's number has one digit after its zeros: `P-0001`.
const ID: &str = r"\b[PDTMRN]-0*[1-9][0-9]+\b";
/// The least digits of an id: `P-42` is none.
const DIGITS: usize = 3;
/// A line's end or another space as code and JSON write it; its last letter is no part of the word after it.
const ESCAPE: &str = r"\\(?:[nrt]|u[0-9a-fA-F]{4})";
/// The folder whose files hold made-up ids.
const TESTS: &str = "tests";

/// What a text of co's code never holds.
#[derive(Debug)]
pub struct Names {
    names: Regex,
    ids: Regex,
    escapes: Regex,
    /// The repository of co's own code, whose links name its owner.
    program: Regex,
}

/// A name or an id on a line.
#[derive(Debug, PartialEq, Eq)]
pub struct Named {
    place: String,
    word: String,
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.word)
    }
}

impl Named {
    fn at(place: &str, word: Match<'_>) -> Named {
        Named {
            place: place.to_owned(),
            word: word.as_str().to_owned(),
        }
    }
}

impl Names {
    /// The patterns of `words`, one a line, each a whole word where it is found; `program` is co's own repository, as
    /// `owner/name`. Refused without a pattern, and with a blank line, which any text holds.
    pub fn of(words: &str, program: &str) -> Result<Names, ConfigError> {
        if words.is_empty() || words.lines().any(|word| word.trim().is_empty()) {
            return Err(ConfigError::Empty {
                place: format!("{FILE}, or a line of it,"),
            });
        }
        let compiled = |pattern: &str| {
            Regex::new(pattern).map_err(|source| ConfigError::Pattern {
                place: format!("{FILE} {pattern:?}"),
                source,
            })
        };
        // One by one first, so an error names the line it stands on.
        for word in words.lines() {
            compiled(word)?;
        }
        let any = words.lines().map(|word| format!("(?:{word})")).collect::<Vec<_>>();
        Ok(Names {
            names: compiled(&format!(r"\b{{start-half}}(?:{})\b{{end-half}}", any.join("|")))?,
            ids: compiled(ID)?,
            escapes: compiled(ESCAPE)?,
            program: compiled(&format!(r"(?i){}\b{{end-half}}", regex::escape(program)))?,
        })
    }

    /// Each name and id on the lines `added` to `file`, whose content is `text`, and each name in its path.
    pub fn read(&self, file: &Path, text: &str, added: &Added) -> Vec<Named> {
        let path = file.display().to_string();
        let mut found: Vec<Named> = self.names(&path).map(|word| Named::at(&path, word)).collect();
        let tests = file.components().any(|part| part.as_os_str() == TESTS);
        for (number, line) in (1..).zip(text.lines()).filter(|(number, _)| added.holds(*number)) {
            let place = format!("{path}:{number}");
            for said in [Cow::Borrowed(line), self.escapes.replace_all(line, " ")] {
                let names = self.names(&said).map(|word| Named::at(&place, word));
                let ids = self.ids(&said).filter(|_| !tests).map(|word| Named::at(&place, word));
                for word in names.chain(ids) {
                    if !found.contains(&word) {
                        found.push(word);
                    }
                }
            }
        }
        found
    }

    /// The names in `line`, but for the owner's in the name of co's own repository.
    fn names<'t>(&self, line: &'t str) -> impl Iterator<Item = Match<'t>> {
        let own: Vec<usize> = self
            .program
            .find_iter(line)
            .filter(|own| !line[own.end()..].starts_with('-'))
            .map(|own| own.start())
            .collect();
        self.names
            .find_iter(line)
            .filter(move |word| !own.contains(&word.start()))
    }

    fn ids<'t>(&self, line: &'t str) -> impl Iterator<Item = Match<'t>> {
        self.ids
            .find_iter(line)
            .filter(|id| id.as_str().bytes().filter(u8::is_ascii_digit).count() >= DIGITS)
    }
}
