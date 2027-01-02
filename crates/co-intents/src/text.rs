//! The language of the checks: its words, and what is wrong with a text and where.

use crate::{
    cases::Case,
    compared::Sides,
    facts::Misfit,
    fate::Fate,
    groups::Groups,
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
        meant: Option<String>,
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
    /// A way comes through functions alone.
    #[error(
        "a way comes through functions alone, and the group `{0}` has other steps too"
    )]
    Uncalled(String),
    /// A step stands in a list of groups before the first `group`.
    #[error("a step of a list stands behind a line `group` and its name")]
    Ungrouped,
    /// A group has no step.
    #[error("the group has no step: what does its name stand for?")]
    Stepless,
    /// Two groups have this name.
    #[error("the list has a group `{0}` already")]
    Twice(String),
    /// A group's name holds a word that it cannot.
    #[error(
        "`{0}` can't stand there in a group's name: that has words of letters, digits, `-` and `_`, begins with none that begins a line's \
         part, such as `call`, and holds no `or`, `gave` and `here`"
    )]
    Taken(String),
    /// What a function is given stands where a step belongs.
    #[error("what a function is given is no step: `{0}` stands behind `from` alone")]
    Valued(String),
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

struct Meant<'a>(&'a Option<String>);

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
    /// The group that it is of, where the check says that one.
    pub(crate) group: Option<Name>,
}

impl Step {
    /// What the check says for it.
    pub(crate) fn said(&self) -> &Name {
        self.group.as_ref().unwrap_or(&self.name)
    }
}

/// Which of the things that are given somewhere.
#[derive(Clone, Debug)]
pub(crate) enum Which {
    /// The one with this name, or this number from 1.
    One(Name),
    /// Every one by itself.
    Each,
}

/// What a function is given, as something that a value comes from.
#[derive(Clone, Debug)]
pub(crate) struct Given {
    pub(crate) which: Which,
    /// The call of the function.
    pub(crate) of: Step,
}

impl fmt::Display for Given {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.which {
            Which::One(name) => write!(f, "arg {}", name.said)?,
            Which::Each => f.write_str("each arg")?,
        }
        write!(f, " of {}", self.of.name.said)
    }
}

/// What a value may come from, and what the name of a group stands for.
#[derive(Clone, Debug)]
pub(crate) enum Item {
    Step(Step),
    Given(Given),
}

impl Item {
    /// The step, or the call of the function that is given it.
    pub(crate) fn step(&self) -> &Step {
        match self {
            Self::Step(step) | Self::Given(Given { of: step, .. }) => step,
        }
    }

    /// The same as what a group with this name stands for.
    fn in_group(mut self, name: &Name) -> Self {
        let (Self::Step(step) | Self::Given(Given { of: step, .. })) = &mut self;
        step.group = Some(name.clone());
        self
    }

    /// The step, where something has to be done.
    fn done(self) -> Result<Step, Misread> {
        match self {
            Self::Step(step) => Ok(step),
            Self::Given(given) => {
                let group = given.of.group.as_ref().map(|group| group.said.clone());
                let said = group.unwrap_or_else(|| given.to_string());
                Err(given.of.said().wrong(Wrong::Valued(said)))
            }
        }
    }
}

/// The places that a check is about.
#[derive(Debug)]
pub(crate) enum Find {
    /// Where the code does one of these.
    Steps(Vec<Step>),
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
    /// One of the steps was done before, by this case of its answer where one is given.
    After {
        steps: Vec<Step>,
        gave: Option<Case>,
        /// Whether the function itself has to do it.
        here: bool,
    },
    /// One of the steps is done behind it.
    Then {
        steps: Vec<Step>,
        here: bool,
    },
    /// The way comes through a function that one of these names.
    In(Vec<Step>),
    /// It stands in a file whose path begins so.
    Below(Name),
    InLoop,
    /// The change touched its line or its function.
    Changed,
    /// What is given there as this argument or field is made of that.
    Given(Which, From<Item>),
    /// What is given there as this argument or field was looked at, or stands so to that.
    Compared(Which, Option<(Sides, From<Step>)>),
    /// What is given there as this argument has that type.
    Is(Name, Name),
    /// The function ends there with a failure.
    Error,
    Result(Fate),
    /// Each case of the enum that is branched by, or of this one, is named.
    NamesCases(Option<Name>),
    /// Each field of this struct is read.
    ReadsFields(Name),
}

/// What a value is made of, or the limit that it is held against.
#[derive(Debug)]
pub(crate) enum From<S> {
    Steps(Vec<S>),
    Constant(Name),
    Fixed,
}

impl Line {
    /// Whether it asks what a change touched.
    pub(crate) fn asks_changed(&self) -> bool {
        self.any.iter().any(|one| matches!(one.ask, Ask::Changed))
    }
}

impl Ask {
    /// Which of the things that are given at a place it asks about, but for the type of one.
    pub(crate) fn which(&self) -> Option<&Which> {
        match self {
            Self::Given(which, _) | Self::Compared(which, _) => Some(which),
            Self::After { .. }
            | Self::Then { .. }
            | Self::In(_)
            | Self::Below(_)
            | Self::InLoop
            | Self::Changed
            | Self::Is(..)
            | Self::Error
            | Self::Result(_)
            | Self::NamesCases(_)
            | Self::ReadsFields(_) => None,
        }
    }
}

impl Check {
    /// The checks of a text. What stands behind a `#` is left out.
    pub fn read(text: &str) -> Result<Vec<Self>, Misread> {
        Self::read_with(text, &Groups::default())
    }

    /// The same, where the name of one of these groups may stand in the place of a step.
    pub fn read_with(text: &str, groups: &Groups) -> Result<Vec<Self>, Misread> {
        let mut checks = Vec::new();
        let mut open: Option<Draft> = None;
        for (at, line) in text.lines().enumerate() {
            let mut words = Words::of(at + 1, line, groups);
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
                    Find::Steps(steps) => steps.iter().all(|one| one.does != Does::Read),
                    Find::Crashes(_) => true,
                    Find::WaysOut(_) | Find::Matches(_) | Find::Functions(_) => false,
                },
            ),
            Self::Is(..) => (
                "arg … is",
                "call of",
                matches!(find, Find::Steps(steps) if steps.iter().all(|one| one.does == Does::Call)),
            ),
            Self::Error => ("an error", "way out of", matches!(find, Find::WaysOut(_))),
            Self::Result(fate) => (
                match fate {
                    Fate::Lost => "result lost",
                    Fate::HandedOn => "result handed on",
                },
                "call of",
                matches!(find, Find::Steps(steps) if steps.iter().all(|one| one.does == Does::Call)),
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
    /// The number from 0 that it says, where it counts from 1.
    pub(crate) fn number(&self) -> Option<usize> {
        self.said.parse::<usize>().ok()?.checked_sub(1)
    }

    pub(crate) fn wrong(&self, wrong: Wrong) -> Misread {
        Misread {
            line: self.line,
            column: self.column,
            wrong,
        }
    }

    /// Another word belongs here, one of `words` for example.
    fn unexpected(&self, expected: &'static str, words: &[&str]) -> Misread {
        let other = OTHERS.iter().find(|(said, _)| *said == self.said);
        self.wrong(Wrong::Word {
            expected,
            found: self.said.clone(),
            meant: other
                .map(|(_, word)| *word)
                .filter(|word| words.contains(word))
                .or_else(|| near(&self.said, words.iter().copied()).first().copied())
                .map(str::to_owned),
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
pub(crate) struct Words<'t> {
    line: usize,
    text: &'t str,
    at: usize,
    groups: &'t Groups,
}

impl<'t> Words<'t> {
    pub(crate) fn of(line: usize, text: &'t str, groups: &'t Groups) -> Self {
        let text = text.split('#').next().unwrap_or_default().trim_end();
        Self {
            line,
            text,
            at: 0,
            groups,
        }
    }

    fn column(&self, at: usize) -> usize {
        self.text[..at].chars().count() + 1
    }

    /// The next word, which stays to be read.
    pub(crate) fn peek(&self) -> Option<(Name, usize)> {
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

    pub(crate) fn next(&mut self) -> Option<Name> {
        let (name, end) = self.peek()?;
        self.at = end;
        Some(name)
    }

    fn rest(&self) -> String {
        self.text[self.at..].trim().to_owned()
    }

    /// Why the line ends too early.
    pub(crate) fn nothing(&self, expected: &'static str) -> Misread {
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

    pub(crate) fn end(mut self) -> Result<(), Misread> {
        match self.next() {
            Some(word) => Err(word.unexpected("the end of the line or `or`", &[])),
            None => Ok(()),
        }
    }

    /// Whether the next word is this one, which is read then.
    fn takes(&mut self, word: &str) -> bool {
        self.takes_named(word).is_some()
    }

    /// The next word where it is this one, which is read then.
    pub(crate) fn takes_named(&mut self, word: &str) -> Option<Name> {
        let (name, end) = self.peek().filter(|(name, _)| name.said == word)?;
        self.at = end;
        Some(name)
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
        Ok(Step {
            does,
            name,
            group: None,
        })
    }

    /// What the group stands for whose name stands here, the longest where several do.
    fn group(&mut self) -> Option<Vec<Item>> {
        let (mut name, _) = self.peek()?;
        let start = self.at;
        let mut words: Vec<String> = Vec::new();
        let mut found = None;
        while let Some(word) = self.next() {
            words.push(word.said);
            let said = words.join(" ");
            if let Some(items) = self.groups.items(&said) {
                found = Some((self.at, said, items));
            }
        }
        self.at = start;
        let (end, said, items) = found?;
        self.at = end;
        name.said = said;
        let items = items.iter().cloned();
        Some(items.map(|item| item.in_group(&name)).collect())
    }

    /// What is read behind `arg q of` or `each arg of`, where that stands here. `arg q from` begins a condition.
    fn given_to(&mut self) -> Option<Which> {
        let start = self.at;
        let which = match self.takes("each") {
            true => self.takes("arg").then_some(Which::Each),
            false if self.takes("arg") => self.next().map(Which::One),
            false => None,
        };
        let which = which.filter(|_| self.takes("of"));
        if which.is_none() {
            self.at = start;
        }
        which
    }

    /// What the functions are given that stand here, one or those of a group.
    fn given_of(&mut self, which: Which) -> Result<Vec<Item>, Misread> {
        let of = match self.group() {
            Some(items) => Self::calls(items)?,
            None => vec![Step {
                does: Does::Call,
                name: self.named()?,
                group: None,
            }],
        };
        let given = of.into_iter().map(|of| {
            let which = which.clone();
            Item::Given(Given { which, of })
        });
        Ok(given.collect())
    }

    /// The functions that a group stands for.
    fn calls(items: Vec<Item>) -> Result<Vec<Step>, Misread> {
        let steps = items.into_iter().map(|item| match item {
            Item::Step(step) if step.does == Does::Call => Ok(step),
            other => {
                let said = other.step().said();
                Err(said.wrong(Wrong::Uncalled(said.said.clone())))
            }
        });
        steps.collect()
    }

    /// The step, the group or what a function is given that stands here, where one does.
    fn item(&mut self) -> Result<Option<Vec<Item>>, Misread> {
        if let Some(items) = self.group() {
            return Ok(Some(items));
        }
        if let Some(which) = self.given_to() {
            return self.given_of(which).map(Some);
        }
        let Some((first, end)) = self.peek() else {
            return Ok(None);
        };
        let does = match first.said.as_str() {
            "call" => Does::Call,
            "make" => Does::Make,
            "set" => Does::Set,
            "read" => Does::Read,
            _ => return Ok(None),
        };
        self.at = end;
        Ok(Some(vec![Item::Step(self.step(does)?)]))
    }

    /// The same with all that follow behind an `or`. What else stands behind one is left to be read.
    fn items(&mut self) -> Result<Option<Vec<Item>>, Misread> {
        let Some(mut all) = self.item()? else {
            return Ok(None);
        };
        loop {
            let before = self.at;
            let more = match self.takes("or") {
                true => self.item()?,
                false => None,
            };
            let Some(more) = more else {
                self.at = before;
                return Ok(Some(all));
            };
            all.extend(more);
        }
    }

    /// The same where something has to be done.
    fn steps(&mut self) -> Result<Option<Vec<Step>>, Misread> {
        let items = self.items()?;
        let steps = items.map(|items| items.into_iter().map(Item::done).collect());
        steps.transpose()
    }

    /// What is wrong with `word`, where a step, a group or one of `words` belongs.
    fn no_step(
        &self,
        word: &Name,
        expected: &'static str,
        words: &[&'static str],
    ) -> Misread {
        let words: Vec<&str> = words.iter().copied().chain(self.groups.names()).collect();
        word.unexpected(expected, &words)
    }

    fn find(&mut self) -> Result<Find, Misread> {
        let expected = "`call of`, `make of`, `set of`, `read of`, a group, `way out of`, `match on`, `crash` or `fn`";
        if let Some(steps) = self.steps()? {
            return Ok(Find::Steps(steps));
        }
        let first = self.want(expected)?;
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
                return Err(self.no_step(&first, expected, &words));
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
    fn given(&mut self, which: Which) -> Result<Ask, Misread> {
        let expected =
            "`from`, `is`, `compared`, `less than`, `at most`, `more than` or `at least`";
        let first = self.want(expected)?;
        let (second, sides) = match first.said.as_str() {
            "from" => return Ok(Ask::Given(which, self.from()?)),
            "is" => {
                // Of a field that is asked by itself the facts tell no type.
                let Which::One(name) = which else {
                    let expected = "`from` or `compared`, as `is` asks of one argument,";
                    return Err(first.unexpected(expected, &[]));
                };
                return Ok(Ask::Is(name, self.named()?));
            }
            "compared" => return Ok(Ask::Compared(which, None)),
            "less" => ("than", Sides::LESS),
            "more" => ("than", Sides::MORE),
            "at" if self.takes("most") => ("", Sides::AT_MOST),
            "at" => ("least", Sides::AT_LEAST),
            _ => {
                let words = ["from", "is", "compared", "less", "more"];
                return Err(first.unexpected(expected, &words));
            }
        };
        if !second.is_empty() {
            self.all(second, expected)?;
        }
        let limit = match self.from()? {
            From::Steps(items) => {
                let steps = items.into_iter().map(Item::done);
                let steps = steps.collect::<Result<Vec<_>, _>>()?;
                let wrong = |step: &&Step| matches!(step.does, Does::Make | Does::Set);
                if let Some(step) = steps.iter().find(wrong) {
                    let expected = "`call of`, `read of`, `const` or `a fixed value`";
                    return Err(step.name.unexpected(expected, &[]));
                }
                From::Steps(steps)
            }
            From::Constant(name) => From::Constant(name),
            From::Fixed => From::Fixed,
        };
        Ok(Ask::Compared(which, Some((sides, limit))))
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
        let expected = "`not`, `maybe`, `after`, `then`, `in`, `arg`, `each arg`, `an error`, `result`, \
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
                let steps = self.a_step()?;
                let gave = match self.takes("gave") {
                    true if steps.iter().any(|one| one.does != Does::Call) => {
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
                Ask::After { steps, gave, here }
            }
            "then" => {
                let steps = self.a_step()?;
                let here = self.takes("here");
                Ask::Then { steps, here }
            }
            "in" => {
                if let Some(items) = self.group() {
                    return Ok(Condition {
                        how,
                        ask: Ask::In(Self::calls(items)?),
                        at,
                    });
                }
                let place = self.want(
                    "a function, a group, a folder such as `crates/x/`, or `a loop`",
                )?;
                match place.said.as_str() {
                    "a" => {
                        self.all("loop", "`loop`")?;
                        Ask::InLoop
                    }
                    path if path.contains('/') => Ask::Below(place),
                    _ => Ask::In(vec![Step {
                        does: Does::Call,
                        name: place,
                        group: None,
                    }]),
                }
            }
            "arg" => {
                let which = self.want("its name or its number from 1")?;
                self.given(Which::One(which))?
            }
            "each" => {
                self.all("arg", "`arg`")?;
                self.given(Which::Each)?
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
                    "not", "maybe", "after", "then", "in", "arg", "each", "an", "result",
                    "names", "reads", "changed",
                ];
                return Err(first.unexpected(expected, &words));
            }
        };
        Ok(Condition { how, ask, at })
    }

    /// What a line of a group says that it stands for.
    pub(crate) fn of_group(&mut self) -> Result<Vec<Item>, Misread> {
        match self.items()? {
            Some(items) => Ok(items),
            None => Ok(self.a_step()?.into_iter().map(Item::Step).collect()),
        }
    }

    /// The steps that have to stand here.
    fn a_step(&mut self) -> Result<Vec<Step>, Misread> {
        let expected = "`call of`, `make of`, `set of`, `read of` or a group";
        if let Some(steps) = self.steps()? {
            return Ok(steps);
        }
        let first = self.want(expected)?;
        Err(self.no_step(&first, expected, &["call", "make", "set", "read"]))
    }

    fn from(&mut self) -> Result<From<Item>, Misread> {
        let expected = "`call of`, `make of`, `set of`, `read of`, `arg q of`, `each arg of`, a group, `const` or `a fixed value`";
        if let Some(items) = self.items()? {
            return Ok(From::Steps(items));
        }
        let first = self.want(expected)?;
        match first.said.as_str() {
            "const" => Ok(From::Constant(
                self.want("a constant such as `Duration::MAX`")?,
            )),
            "a" => {
                self.all("fixed value", "`fixed value`")?;
                Ok(From::Fixed)
            }
            _ => {
                let words = ["call", "make", "set", "read", "arg", "each", "const", "a"];
                Err(self.no_step(&first, expected, &words))
            }
        }
    }
}
