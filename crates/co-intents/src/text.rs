//! The language of the checks: its words, and what is wrong with a text and where.

use std::fmt;
use thiserror::Error;

/// Why a text holds no checks.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("line {line}, column {column}: {wrong}")]
pub struct Misread {
    /// The line, from 1.
    pub line: usize,
    /// The column of the word, from 1.
    pub column: usize,
    /// What is wrong there.
    pub wrong: Wrong,
}

/// What is wrong at a word.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Wrong {
    /// Another word belongs there.
    #[error("{} is expected, not {}", .expected, Quoted(.found))]
    Word {
        /// What may stand there.
        expected: &'static str,
        /// What does; empty at the line's end.
        found: String,
    },
    /// A line of a check stands before the first `check`.
    #[error("a check begins with a line `check` and its name")]
    Nameless,
    /// The check has no line `find`.
    #[error("the check has no line `find`: which places is it about?")]
    Placeless,
    /// The check has two lines `find`.
    #[error("the check has a line `find` already")]
    Again,
    /// The check has no line `must`.
    #[error("the check has no line `must`: what has to hold there?")]
    Aimless,
    /// `not after`, which would hold where it ran on some ways.
    #[error(
        "`not after` is not asked: `not maybe after call of` holds where it ran on no way"
    )]
    SomeWays,
    /// It is asked of a place that has no such thing.
    #[error("`{asked}` is asked of `{of}` alone")]
    Unfit {
        /// What is asked.
        asked: &'static str,
        /// The places that have it.
        of: &'static str,
    },
}

struct Quoted<'a>(&'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            f.write_str("the end of the line")
        } else {
            write!(f, "`{}`", self.0)
        }
    }
}

/// A check.
#[derive(Debug)]
pub struct Check {
    pub(crate) name: String,
    pub(crate) find: Find,
    /// What holds at the places that it is about.
    pub(crate) only: Vec<Ask>,
    /// What has to hold there.
    pub(crate) must: Vec<Ask>,
}

/// The name of something in the code, where the check says it: the last names of its path, `*` for any one.
#[derive(Debug)]
pub(crate) struct Name {
    pub(crate) said: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
}

/// The places that a check is about.
#[derive(Debug)]
pub(crate) enum Find {
    /// The calls of a function, and where it is handed on.
    Calls(Name),
    /// Where a struct or a variant is made.
    Makes(Name),
    /// Where a function's answer is set.
    WaysOut(Name),
    /// Where the code branches by an enum's variants.
    Matches(Name),
}

/// What is asked of a place.
#[derive(Debug)]
pub(crate) enum Ask {
    Not(Box<Ask>),
    Either(Vec<Ask>),
    /// It stands in this function.
    In(Name),
    /// What is given there as this argument or field is made of that.
    Given(Name, From),
    /// One of these functions ran before, on every way. That it ran, not how it ended.
    After(Name),
    /// One of them may have run before, in the same function.
    MaybeAfter(Name),
    /// A `?` leaves there.
    ByQuestion,
    /// The way leads out of a loop.
    OutOfLoop,
    /// Each variant is named, or none is left to the rest.
    NamesAll,
}

/// What a value is made of.
#[derive(Debug)]
pub(crate) enum From {
    Calls(Name),
    Field(Name),
}

impl Check {
    /// The checks of a text. What stands behind a `#` is left out.
    pub fn read(text: &str) -> Result<Vec<Self>, Misread> {
        let mut checks = Vec::new();
        let mut open: Option<Draft> = None;
        for (at, line) in text.lines().enumerate() {
            let mut words = Words::of(at + 1, line);
            let Some(first) = words.next() else { continue };
            if first.said == "check" {
                if let Some(draft) = open.take() {
                    checks.push(draft.done()?);
                }
                open = Some(Draft::named(first, words)?);
                continue;
            }
            let Some(draft) = &mut open else {
                return Err(first.wrong(Wrong::Nameless));
            };
            match first.said.as_str() {
                "find" if draft.find.is_some() => return Err(first.wrong(Wrong::Again)),
                "find" => draft.find = Some(words.find()?),
                "where" => draft.only.extend(words.asks()?),
                "must" => draft.must.extend(words.asks()?),
                _ => {
                    return Err(first.unexpected("`check`, `find`, `where` or `must`"));
                }
            }
            words.end()?;
        }
        if let Some(draft) = open {
            checks.push(draft.done()?);
        }
        Ok(checks)
    }
}

/// A check whose lines are still read.
struct Draft {
    check: Name,
    name: String,
    find: Option<Find>,
    only: Vec<(Name, Ask)>,
    must: Vec<(Name, Ask)>,
}

impl Draft {
    fn named(check: Name, words: Words<'_>) -> Result<Self, Misread> {
        let name = words.rest();
        if name.is_empty() {
            return Err(words.nothing("the check's name"));
        }
        Ok(Self {
            check,
            name,
            find: None,
            only: Vec::new(),
            must: Vec::new(),
        })
    }

    fn done(self) -> Result<Check, Misread> {
        let Some(find) = self.find else {
            return Err(self.check.wrong(Wrong::Placeless));
        };
        if self.must.is_empty() {
            return Err(self.check.wrong(Wrong::Aimless));
        }
        let fitting = |asks: Vec<(Name, Ask)>| {
            asks.into_iter()
                .map(|(at, ask)| match ask.unfit(&find) {
                    Some(wrong) => Err(at.wrong(wrong)),
                    None => Ok(ask),
                })
                .collect::<Result<Vec<_>, _>>()
        };
        Ok(Check {
            only: fitting(self.only)?,
            must: fitting(self.must)?,
            name: self.name,
            find,
        })
    }
}

impl Ask {
    /// What it asks that the places of `find` do not have.
    fn unfit(&self, find: &Find) -> Option<Wrong> {
        let (asked, of, fits) = match self {
            Self::Not(ask) => return ask.unfit(find),
            Self::Either(asks) => return asks.iter().find_map(|ask| ask.unfit(find)),
            Self::In(_) | Self::After(_) | Self::MaybeAfter(_) => return None,
            Self::Given(..) => (
                "arg",
                "call of` and `make of",
                matches!(find, Find::Calls(_) | Find::Makes(_)),
            ),
            Self::ByQuestion => ("by ?", "way out of", matches!(find, Find::WaysOut(_))),
            Self::OutOfLoop => (
                "out of a loop",
                "way out of",
                matches!(find, Find::WaysOut(_)),
            ),
            Self::NamesAll => (
                "names every variant",
                "match on",
                matches!(find, Find::Matches(_)),
            ),
        };
        (!fits).then_some(Wrong::Unfit { asked, of })
    }
}

impl Name {
    fn wrong(&self, wrong: Wrong) -> Misread {
        Misread {
            line: self.line,
            column: self.column,
            wrong,
        }
    }

    fn unexpected(&self, expected: &'static str) -> Misread {
        self.wrong(Wrong::Word {
            expected,
            found: self.said.clone(),
        })
    }
}

/// The words of a line that are still to be read.
struct Words<'t> {
    line: usize,
    text: &'t str,
    at: usize,
}

impl<'t> Words<'t> {
    fn of(line: usize, text: &'t str) -> Self {
        let text = text.split('#').next().unwrap_or_default().trim_end();
        Self { line, text, at: 0 }
    }

    fn column(&self, at: usize) -> usize {
        self.text[..at].chars().count() + 1
    }

    /// The next word, which stays to be read.
    fn peek(&self) -> Option<(Name, usize)> {
        let rest = &self.text[self.at..];
        let from = self.at + (rest.len() - rest.trim_start().len());
        let said = self.text[from..].split_whitespace().next()?;
        let name = Name {
            said: said.to_owned(),
            line: self.line,
            column: self.column(from),
        };
        Some((name, from + said.len()))
    }

    fn next(&mut self) -> Option<Name> {
        let (name, end) = self.peek()?;
        self.at = end;
        Some(name)
    }

    fn rest(&self) -> String {
        self.text[self.at..].trim().to_owned()
    }

    /// Why the line ends too early.
    fn nothing(&self, expected: &'static str) -> Misread {
        Misread {
            line: self.line,
            column: self.column(self.text.len()),
            wrong: Wrong::Word {
                expected,
                found: String::new(),
            },
        }
    }

    fn want(&mut self, expected: &'static str) -> Result<Name, Misread> {
        self.next().ok_or_else(|| self.nothing(expected))
    }

    /// Reads these words, one after another.
    fn all(&mut self, words: &str, expected: &'static str) -> Result<(), Misread> {
        for word in words.split(' ') {
            let next = self.want(expected)?;
            if next.said != word {
                return Err(next.unexpected(expected));
            }
        }
        Ok(())
    }

    fn named(&mut self) -> Result<Name, Misread> {
        self.want("a name such as `Store::write`")
    }

    fn end(mut self) -> Result<(), Misread> {
        match self.next() {
            Some(word) => Err(word.unexpected("the end of the line or `or`")),
            None => Ok(()),
        }
    }

    fn find(&mut self) -> Result<Find, Misread> {
        let expected = "`call of`, `make of`, `way out of` or `match on`";
        let first = self.want(expected)?;
        let (rest, find): (_, fn(Name) -> Find) = match first.said.as_str() {
            "call" => ("of", Find::Calls),
            "make" => ("of", Find::Makes),
            "way" => ("out of", Find::WaysOut),
            "match" => ("on", Find::Matches),
            _ => return Err(first.unexpected(expected)),
        };
        self.all(rest, expected)?;
        Ok(find(self.named()?))
    }

    /// One thing that is asked, or several with `or` between them; none are left out where the first is missing.
    fn asks(&mut self) -> Result<Option<(Name, Ask)>, Misread> {
        let expected = "something that is asked";
        let (first, _) = self.peek().ok_or_else(|| self.nothing(expected))?;
        let mut asks = vec![self.ask()?];
        while self.peek().is_some_and(|(word, _)| word.said == "or") {
            self.next();
            asks.push(self.ask()?);
        }
        let ask = match asks.len() {
            1 => asks.pop(),
            _ => Some(Ask::Either(asks)),
        };
        Ok(ask.map(|ask| (first, ask)))
    }

    fn ask(&mut self) -> Result<Ask, Misread> {
        let expected = "`not`, `in`, `arg`, `field`, `after call of`, `maybe after call of`, \
                        `by ?`, `out of a loop` or `names every variant`";
        let first = self.want(expected)?;
        Ok(match first.said.as_str() {
            "not" => match self.ask()? {
                Ask::After(_) => return Err(first.wrong(Wrong::SomeWays)),
                ask => Ask::Not(Box::new(ask)),
            },
            "in" => Ask::In(self.named()?),
            "arg" | "field" => {
                let which = self.want("its name or its number from 1")?;
                self.all("from", "`from`")?;
                Ask::Given(which, self.from()?)
            }
            "after" => {
                self.all("call of", "`call of`")?;
                Ask::After(self.named()?)
            }
            "maybe" => {
                self.all("after call of", "`after call of`")?;
                Ask::MaybeAfter(self.named()?)
            }
            "by" => {
                self.all("?", "`?`")?;
                Ask::ByQuestion
            }
            "out" => {
                self.all("of a loop", "`of a loop`")?;
                Ask::OutOfLoop
            }
            "names" => {
                self.all("every variant", "`every variant`")?;
                Ask::NamesAll
            }
            _ => return Err(first.unexpected(expected)),
        })
    }

    fn from(&mut self) -> Result<From, Misread> {
        let expected = "`call of` or `field`";
        let first = self.want(expected)?;
        match first.said.as_str() {
            "call" => {
                self.all("of", "`of`")?;
                Ok(From::Calls(self.named()?))
            }
            "field" => Ok(From::Field(self.named()?)),
            _ => Err(first.unexpected(expected)),
        }
    }
}
