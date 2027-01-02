//! The language of the checks: its words, and what is wrong with a text and where.

use crate::{
    cases::Case,
    compared::Sides,
    facts::Misfit,
    fate::Fate,
    names::near,
    truth::Asked,
};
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
    #[error("{} is expected, not {}{}", .expected, Quoted(.found), Meant(.meant))]
    Word {
        /// What may stand there.
        expected: &'static str,
        /// What does; empty at the line's end.
        found: String,
        /// The word that is nearest to it, where one is near.
        meant: Option<&'static str>,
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
    /// What a change touched is asked of a place that is meant alone.
    #[error("`changed` stands behind `where` alone")]
    Chooses,
    /// Only a call gives a case.
    #[error("only a call gives a case: `after call of F gave Ok`")]
    Caseless,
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

struct Meant<'a>(&'a Option<&'static str>);

impl fmt::Display for Meant<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(word) => write!(f, "; did you mean `{word}`?"),
            None => Ok(()),
        }
    }
}

/// A check.
#[derive(Debug)]
pub struct Check {
    pub(crate) name: String,
    pub(crate) find: Find,
    /// What holds at the places that it is about.
    pub(crate) only: Vec<Line>,
    /// What has to hold there; empty where it only lists them.
    pub(crate) must: Vec<Line>,
}

/// The name of something in the code, where the check says it: the last names of its path, `*` for any one.
#[derive(Clone, Debug)]
pub(crate) struct Name {
    pub(crate) said: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
}

/// What a step does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Does {
    Call,
    Make,
    Set,
    Read,
}

/// Something that the code does: a call, the making of a type, or the setting or the reading of a field.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub(crate) does: Does,
    /// The path of a field is written as `T.f`, and stands here as `T::f`.
    pub(crate) name: Name,
}

/// The places that a check is about.
#[derive(Debug)]
pub(crate) enum Find {
    /// Where the code does this.
    Steps(Step),
    /// Where a function's answer is set.
    WaysOut(Name),
    /// Where the code branches by an enum's variants.
    Matches(Name),
    /// The function itself.
    Functions(Name),
    /// Where the language itself may end the program, for this reason where one is given.
    Crashes(Option<Misfit>),
}

/// A line `where` or `must`: conditions of which one has to hold.
#[derive(Debug)]
pub(crate) struct Line {
    pub(crate) any: Vec<Condition>,
}

/// A condition and on which ways it has to hold.
#[derive(Debug)]
pub(crate) struct Condition {
    pub(crate) how: Asked,
    pub(crate) ask: Ask,
    /// Its first word.
    pub(crate) at: Name,
}

/// What is asked of the ways to a place.
#[derive(Debug)]
pub(crate) enum Ask {
    /// The step was done before, by this case of its answer where one is given.
    After {
        step: Step,
        gave: Option<Case>,
        /// Whether the function itself has to do it.
        here: bool,
    },
    /// The step is done behind it.
    Then {
        step: Step,
        here: bool,
    },
    /// The way comes through this function.
    In(Name),
    /// It stands in a file whose path begins so.
    Below(Name),
    InLoop,
    /// The change touched its line or its function.
    Changed,
    /// What is given there as this argument or field is made of that.
    Given(Name, From),
    /// What is given there as this argument or field was looked at, or stands so to that.
    Compared(Name, Option<(Sides, From)>),
    /// The function ends there with a failure.
    Error,
    Result(Fate),
    /// Each case of the enum that is branched by, or of this one, is named.
    NamesCases(Option<Name>),
    /// Each field of this struct is read.
    ReadsFields(Name),
}

/// What a value is made of.
#[derive(Debug)]
pub(crate) enum From {
    Step(Step),
    Constant(Name),
    Fixed,
}

impl Line {
    /// Whether it asks what a change touched.
    pub(crate) fn asks_changed(&self) -> bool {
        self.any.iter().any(|one| matches!(one.ask, Ask::Changed))
    }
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
                "where" => draft.only.push(words.line()?),
                "must" => draft.must.push(words.line()?),
                _ => {
                    return Err(first.unexpected(
                        "`check`, `find`, `where` or `must`",
                        &["check", "find", "where", "must"],
                    ));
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
    only: Vec<Line>,
    must: Vec<Line>,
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
        for one in self
            .only
            .iter()
            .chain(&self.must)
            .flat_map(|line| &line.any)
        {
            if let Some(wrong) = one.ask.unfit(&find) {
                return Err(one.at.wrong(wrong));
            }
        }
        let mut asked = self.must.iter().flat_map(|line| &line.any);
        if let Some(one) = asked.find(|one| matches!(one.ask, Ask::Changed)) {
            return Err(one.at.wrong(Wrong::Chooses));
        }
        Ok(Check {
            only: self.only,
            must: self.must,
            name: self.name,
            find,
        })
    }
}

impl Ask {
    /// What it asks that the places of `find` do not have.
    fn unfit(&self, find: &Find) -> Option<Wrong> {
        let (asked, of, fits) = match self {
            Self::Given(..) | Self::Compared(..) => (
                "arg",
                "call of`, `make of`, `set of` and `crash",
                match find {
                    Find::Steps(step) => step.does != Does::Read,
                    Find::Crashes(_) => true,
                    Find::WaysOut(_) | Find::Matches(_) | Find::Functions(_) => false,
                },
            ),
            Self::Error => ("an error", "way out of", matches!(find, Find::WaysOut(_))),
            Self::Result(fate) => (
                match fate {
                    Fate::Lost => "result lost",
                    Fate::HandedOn => "result handed on",
                },
                "call of",
                matches!(find, Find::Steps(step) if step.does == Does::Call),
            ),
            Self::NamesCases(None) => (
                "names every case",
                "match on",
                matches!(find, Find::Matches(_)),
            ),
            Self::After { .. }
            | Self::Then { .. }
            | Self::In(_)
            | Self::Below(_)
            | Self::InLoop
            | Self::Changed
            | Self::NamesCases(Some(_))
            | Self::ReadsFields(_) => return None,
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

    /// Another word belongs here, one of `words` for example.
    fn unexpected(&self, expected: &'static str, words: &[&'static str]) -> Misread {
        let other = OTHERS.iter().find(|(said, _)| *said == self.said);
        self.wrong(Wrong::Word {
            expected,
            found: self.said.clone(),
            meant: other
                .map(|(_, word)| *word)
                .filter(|word| words.contains(word))
                .or_else(|| near(&self.said, words.iter().copied()).first().copied()),
        })
    }
}

/// Words that say the same as one of the language.
const OTHERS: [(&str, &str); 13] = [
    ("argument", "arg"),
    ("before", "then"),
    ("behind", "after"),
    ("calls", "call"),
    ("error", "an"),
    ("field", "arg"),
    ("fixed", "a"),
    ("followed", "then"),
    ("function", "fn"),
    ("inside", "in"),
    ("once", "after"),
    ("touched", "changed"),
    ("within", "in"),
];

/// The names of a case: `Ok(true)` is `Ok` and then `true`, and `Ok(())` is `Ok`. None where it has no such form.
fn case_of(said: &str) -> Option<Case> {
    let said = said.replace("(())", "");
    let open = said.trim_end_matches(')');
    let names: Vec<_> = open.split('(').map(str::to_owned).collect();
    let fits = names.len() == said.len() - open.len() + 1;
    let named = |name: &String| !name.is_empty() && !name.contains(')');
    (fits && names.iter().all(named)).then_some(Case(names))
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
                meant: None,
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
                return Err(next.unexpected(expected, &[]));
            }
        }
        Ok(())
    }

    fn named(&mut self) -> Result<Name, Misread> {
        self.want("a name such as `Store::write`")
    }

    fn end(mut self) -> Result<(), Misread> {
        match self.next() {
            Some(word) => Err(word.unexpected("the end of the line or `or`", &[])),
            None => Ok(()),
        }
    }

    /// Whether the next word is this one, which is read then.
    fn takes(&mut self, word: &str) -> bool {
        let next = self.peek().filter(|(name, _)| name.said == word);
        if let Some((_, end)) = &next {
            self.at = *end;
        }
        next.is_some()
    }

    /// A step, whose first word is read.
    fn step(&mut self, does: Does) -> Result<Step, Misread> {
        self.all("of", "`of`")?;
        let name = match does {
            Does::Call | Does::Make => self.named()?,
            Does::Set | Does::Read => {
                let expected = "a field such as `Store.tip`";
                let mut name = self.want(expected)?;
                let Some((of, field)) = name.said.rsplit_once('.') else {
                    return Err(name.unexpected(expected, &[]));
                };
                name.said = format!("{of}::{field}");
                name
            }
        };
        Ok(Step { does, name })
    }

    /// The step that begins with this word, where one does.
    fn steps_by(&mut self, first: &Name) -> Option<Result<Step, Misread>> {
        let does = match first.said.as_str() {
            "call" => Does::Call,
            "make" => Does::Make,
            "set" => Does::Set,
            "read" => Does::Read,
            _ => return None,
        };
        Some(self.step(does))
    }

    fn find(&mut self) -> Result<Find, Misread> {
        let expected = "`call of`, `make of`, `set of`, `read of`, `way out of`, `match on`, `crash` or `fn`";
        let first = self.want(expected)?;
        if let Some(step) = self.steps_by(&first) {
            return Ok(Find::Steps(step?));
        }
        if first.said == "crash" {
            return self.crash();
        }
        let (rest, find): (_, fn(Name) -> Find) = match first.said.as_str() {
            "way" => (Some("out of"), Find::WaysOut),
            "match" => (Some("on"), Find::Matches),
            "fn" => (None, Find::Functions),
            _ => {
                let words =
                    ["call", "make", "set", "read", "way", "match", "crash", "fn"];
                return Err(first.unexpected(expected, &words));
            }
        };
        if let Some(rest) = rest {
            self.all(rest, expected)?;
        }
        Ok(find(self.named()?))
    }

    /// The crashes of one kind, or all.
    fn crash(&mut self) -> Result<Find, Misread> {
        if !self.takes("of") {
            return Ok(Find::Crashes(None));
        }
        let expected = "`index`, `slice`, `division` or `overflow`";
        let kind = self.want(expected)?;
        let by = match kind.said.as_str() {
            "index" => Misfit::Index,
            "slice" => Misfit::Slice,
            "division" => Misfit::Division,
            "overflow" => Misfit::Overflow,
            _ => {
                let words = ["index", "slice", "division", "overflow"];
                return Err(kind.unexpected(expected, &words));
            }
        };
        Ok(Find::Crashes(Some(by)))
    }

    /// What is asked of an argument.
    fn given(&mut self, which: Name) -> Result<Ask, Misread> {
        let expected =
            "`from`, `compared`, `less than`, `at most`, `more than` or `at least`";
        let first = self.want(expected)?;
        let (second, sides) = match first.said.as_str() {
            "from" => return Ok(Ask::Given(which, self.from()?)),
            "compared" => return Ok(Ask::Compared(which, None)),
            "less" => ("than", Sides::LESS),
            "more" => ("than", Sides::MORE),
            "at" if self.takes("most") => ("", Sides::AT_MOST),
            "at" => ("least", Sides::AT_LEAST),
            _ => {
                let words = ["from", "compared", "less", "more"];
                return Err(first.unexpected(expected, &words));
            }
        };
        if !second.is_empty() {
            self.all(second, expected)?;
        }
        let limit = self.from()?;
        match &limit {
            From::Step(step) if matches!(step.does, Does::Make | Does::Set) => {
                let expected = "`call of`, `read of`, `const` or `a fixed value`";
                Err(step.name.unexpected(expected, &[]))
            }
            _ => Ok(Ask::Compared(which, Some((sides, limit)))),
        }
    }

    /// One condition, or several with `or` between them.
    fn line(&mut self) -> Result<Line, Misread> {
        let mut any = vec![self.condition()?];
        while self.takes("or") {
            any.push(self.condition()?);
        }
        Ok(Line { any })
    }

    fn condition(&mut self) -> Result<Condition, Misread> {
        let expected = "`not`, `maybe`, `after`, `then`, `in`, `arg`, `an error`, `result`, \
                        `names every case`, `reads every field of` or `changed`";
        let (at, _) = self.peek().ok_or_else(|| self.nothing(expected))?;
        let how = match () {
            () if self.takes("not") => Asked::No,
            () if self.takes("maybe") => Asked::Some,
            () => Asked::Every,
        };
        let first = self.want(expected)?;
        let ask = match first.said.as_str() {
            "after" => {
                let step = self.a_step()?;
                let gave = match self.takes("gave") {
                    true if step.does != Does::Call => {
                        return Err(first.wrong(Wrong::Caseless));
                    }
                    true => {
                        let expected = "a case such as `Ok` or `Ok(true)`";
                        let said = self.want(expected)?;
                        let case = case_of(&said.said);
                        Some(case.ok_or_else(|| said.unexpected(expected, &[]))?)
                    }
                    false => None,
                };
                let here = self.takes("here");
                Ask::After { step, gave, here }
            }
            "then" => {
                let step = self.a_step()?;
                let here = self.takes("here");
                Ask::Then { step, here }
            }
            "in" => {
                let place =
                    self.want("a function, a folder such as `crates/x/`, or `a loop`")?;
                match place.said.as_str() {
                    "a" => {
                        self.all("loop", "`loop`")?;
                        Ask::InLoop
                    }
                    path if path.contains('/') => Ask::Below(place),
                    _ => Ask::In(place),
                }
            }
            "arg" => {
                let which = self.want("its name or its number from 1")?;
                self.given(which)?
            }
            "an" => {
                self.all("error", "`error`")?;
                Ask::Error
            }
            "result" => {
                let expected = "`lost` or `handed on`";
                let next = self.want(expected)?;
                match next.said.as_str() {
                    "lost" => Ask::Result(Fate::Lost),
                    "handed" => {
                        self.all("on", "`on`")?;
                        Ask::Result(Fate::HandedOn)
                    }
                    _ => return Err(next.unexpected(expected, &["lost", "handed"])),
                }
            }
            "names" => {
                self.all("every case", "`every case`")?;
                let of = self.takes("of").then(|| self.named()).transpose()?;
                Ask::NamesCases(of)
            }
            "reads" => {
                self.all("every field of", "`every field of`")?;
                Ask::ReadsFields(self.named()?)
            }
            "changed" => Ask::Changed,
            _ => {
                let words = [
                    "not", "maybe", "after", "then", "in", "arg", "an", "result",
                    "names", "reads", "changed",
                ];
                return Err(first.unexpected(expected, &words));
            }
        };
        Ok(Condition { how, ask, at })
    }

    fn a_step(&mut self) -> Result<Step, Misread> {
        let expected = "`call of`, `make of`, `set of` or `read of`";
        let first = self.want(expected)?;
        self.steps_by(&first).unwrap_or_else(|| {
            Err(first.unexpected(expected, &["call", "make", "set", "read"]))
        })
    }

    fn from(&mut self) -> Result<From, Misread> {
        let expected =
            "`call of`, `make of`, `set of`, `read of`, `const` or `a fixed value`";
        let first = self.want(expected)?;
        if let Some(step) = self.steps_by(&first) {
            return Ok(From::Step(step?));
        }
        match first.said.as_str() {
            "const" => Ok(From::Constant(
                self.want("a constant such as `Duration::MAX`")?,
            )),
            "a" => {
                self.all("fixed value", "`fixed value`")?;
                Ok(From::Fixed)
            }
            _ => {
                let words = ["call", "make", "set", "read", "const", "a"];
                Err(first.unexpected(expected, &words))
            }
        }
    }
}
