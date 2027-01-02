//! What a check found, as types and as a text.

use crate::{
    change::{
        Change,
        Differs,
    },
    facts::{
        Unseen,
        Why,
    },
    run::Refused,
    truth::Truth,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

/// How many paths of one name the text shows.
const SHOWN: usize = 4;
/// How many places it shows that are not known, and how many reasons why it is not known whether places are meant.
const OPEN: usize = 20;
const REASONS: usize = 3;
/// How many it names of the files, the words and the reasons that one line counts.
const FILES: usize = 3;

/// What a check found.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    /// The check's name.
    pub check: String,
    /// Whether it asks nothing of its places and only lists them: each holds.
    pub lists: bool,
    /// What a change did to its places, or why the check does not run on the base; none where no change was asked about.
    pub change: Option<Result<Change, Refused>>,
    /// The crates that were read.
    pub crates: Vec<String>,
    /// What each name in the check stands for.
    pub meant: Vec<Meant>,
    /// The names in its groups that the code has not.
    pub gone: Vec<Gone>,
    /// The places that the check is about, by file and line.
    pub places: Vec<Found>,
    /// How many places its lines `where` leave out.
    pub left: usize,
    /// The places of which it is not known whether they are meant, and which it would not hold at: for each reason where
    /// they are, the reason with the most first.
    pub unclear: Vec<(String, Vec<String>)>,
    /// How many places stand in code that a `derive` wrote, which are left aside.
    pub derived: usize,
    /// The functions of which a line `must after` asks that they ran, and whose answer tells how they ended.
    pub by_order: Vec<String>,
    /// Whether a line `must then` holds somewhere only if the future that waits at an `.await` is not dropped there.
    pub to_the_end: bool,
    /// The functions named in `find call of` that code which was not read runs too: those runs are no places here.
    pub elsewhere: Vec<String>,
    /// What its words leave open.
    pub remarks: Vec<Remark>,
    /// What was not read.
    pub not_read: NotRead,
    /// Whether it came to its end. Where the time ended it, another run may know more.
    pub finished: bool,
}

/// What a word of a check does not ask, which an answer says beside what it found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remark {
    /// Nobody tells whether a limit is the right one.
    Limit,
    /// `crash` is about what the language does by itself.
    Crashes,
    /// Where a number overflows, only some builds end.
    Wraps,
}

impl fmt::Display for Remark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Limit => {
                "a comparison says that the value was looked at, not that the limit is the right one"
            }
            Self::Crashes => {
                "`crash` leaves out calls that end the program, such as `unwrap`, `expect`, `panic!` and \
                 the sum of two `Duration`: `find call of` names those"
            }
            Self::Wraps => {
                "a program that is built without overflow checks goes on with a wrong number where one overflows"
            }
        })
    }
}

/// What was not read and may change what an answer says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    /// This word of the check, or of a function that a way to a place goes up through, stands in code that serves.
    Word {
        /// The word.
        word: String,
        /// Whether the way goes through it.
        on_the_way: bool,
        /// The code.
        at: Unseen,
    },
    /// This file is read otherwise, and was not.
    Missed(Unseen),
    /// This crate is built without a look at whether a number is too large.
    Wraps(String),
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Word {
                word,
                on_the_way,
                at,
            } => {
                let way = match on_the_way {
                    true => ", through which a way to a place goes,",
                    false => "",
                };
                write!(f, "`{word}`{way} stands in {at}, which was not read")
            }
            Self::Missed(one) => write!(f, "{one}, {}", one.why),
            Self::Wraps(name) => write!(
                f,
                "{name} is built without overflow checks, so of the places where a number overflows only divisions are told"
            ),
        }
    }
}

/// The first [`FILES`] of these, and how many more there are.
struct First<T>(T);

impl<T> fmt::Display for First<T>
where
    T: Clone + IntoIterator<Item: fmt::Display>,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut all = self.0.clone().into_iter();
        for (at, one) in all.by_ref().take(FILES).enumerate() {
            let between = if at == 0 { "" } else { ", " };
            write!(f, "{between}{one}")?;
        }
        match all.count() {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

/// The code that an answer does not rest on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotRead {
    /// For each reason how many files have code that was not read.
    pub kinds: Vec<(Why, usize)>,
    /// Where a name of the check stands in code that serves and was not read, and each file that is read otherwise and was not.
    pub named: Vec<Named>,
    /// The last words of names in the check that stand there too, and which several functions share, each with the files.
    /// Which of them is meant there is not told.
    pub shared: BTreeMap<String, BTreeSet<String>>,
    /// The same of the functions that a way to a place goes up through.
    pub on_the_way: BTreeMap<String, BTreeSet<String>>,
    /// Whether tests were read.
    pub tests: bool,
}

impl NotRead {
    /// It in one line, without an end: how many names stand in it, in which files and why, and what else there is. Empty where
    /// all was read.
    pub(crate) fn brief(&self) -> String {
        let (mut words, mut wraps) = (BTreeSet::new(), BTreeSet::new());
        let (mut held, mut missed) = (Vec::new(), Vec::new());
        for one in &self.named {
            match one {
                Named::Word { word, at, .. } => {
                    words.insert(format!("`{word}`"));
                    held.push(at);
                }
                Named::Missed(one) => missed.push(one),
                Named::Wraps(name) => {
                    wraps.insert(name);
                }
            }
        }
        let places = |of: &[&Unseen]| {
            let files: BTreeSet<_> = of.iter().map(|one| &one.file).collect();
            let whys: BTreeSet<_> = of.iter().map(|one| &one.why).collect();
            format!("{}: {}", First(&files), First(&whys))
        };
        let plural = |count| if count == 1 { "" } else { "s" };
        let mut parts = Vec::new();
        if !held.is_empty() {
            let count = words.len();
            parts.push(format!(
                "{count} name{} of the check or on a way to a place ({}) in {}",
                plural(count),
                First(&words),
                places(&held)
            ));
        }
        if !missed.is_empty() {
            parts.push(places(&missed));
        }
        if !wraps.is_empty() {
            parts.push(format!(
                "overflows but for divisions, as built without checks of them, in {}",
                First(&wraps)
            ));
        }
        let shared: BTreeSet<_> =
            self.shared.keys().chain(self.on_the_way.keys()).collect();
        if !shared.is_empty() {
            let count = shared.len();
            parts.push(format!(
                "{count} name{} that several functions share",
                plural(count)
            ));
        }
        let told: BTreeSet<_> = held.iter().chain(&missed).map(|one| &one.why).collect();
        let others = self.kinds.iter().map(|(why, _)| why);
        let others = others.filter(|why| **why != Why::Test && !told.contains(why));
        match others.count() {
            0 => {}
            count => parts.push(format!(
                "code for {count} {}reason{}",
                if told.is_empty() { "" } else { "more " },
                plural(count)
            )),
        }
        if !self.tests || self.kinds.iter().any(|(why, _)| *why == Why::Test) {
            parts.push("tests".to_owned());
        }
        parts.join("; ")
    }
}

/// A name in a check and what it stands for.
#[derive(Debug, PartialEq, Eq)]
pub struct Meant {
    /// The name.
    pub said: String,
    /// The paths of what it names.
    pub paths: Vec<String>,
}

/// A name in a group that the code has not. What it stood for may be called otherwise now, so nothing that rests on its
/// absence is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gone {
    /// The group.
    pub group: String,
    /// The line of the list that names it, from 1.
    pub line: usize,
    /// What the code has not, and which names are near.
    pub why: String,
}

/// A place that a check is about.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Found {
    /// The file, as the compiler was given it.
    pub file: String,
    /// The line, from 1.
    pub line: u32,
    /// The function that it stands in.
    pub function: String,
    /// Whether what the check asks holds there.
    pub truth: Truth,
}

/// What an answer comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It holds at each place, or a check that only lists its places has one.
    Yes,
    /// It does not hold at one.
    No,
    /// None is a no, and something is not known or hangs on a call that names no function, nothing is meant, a group has a name that the code has not, or code that serves was not read.
    Open,
    /// It did not come to its end.
    Unfinished,
}

impl Outcome {
    /// The exit code of a program that tells it.
    pub fn code(self) -> u8 {
        match self {
            Outcome::Yes => 0,
            Outcome::No => 1,
            Outcome::Unfinished => Outcome::NOT_ASKED,
            Outcome::Open => 3,
        }
    }

    /// That of one whose check did not run.
    pub const NOT_ASKED: u8 = 2;

    /// That of one that told several, by their `codes`: what could not be asked weighs most, then a no.
    pub fn code_of_all(codes: &[u8]) -> u8 {
        let order = [Outcome::Unfinished, Outcome::No, Outcome::Open].map(Outcome::code);
        let worst = order.into_iter().find(|code| codes.contains(code));
        worst.unwrap_or(Outcome::Yes.code())
    }
}

/// Which places the text lists beside those at which a check does not hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// Those at which it holds.
    pub yes: bool,
    /// All that are not known, in the place of the first ones.
    pub open: bool,
}

/// A line of a file. What the compiler writes of its own, as the program that runs a crate's tests, has no file.
pub(crate) struct At<'a>(pub(crate) &'a str, pub(crate) u32);

impl fmt::Display for At<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(file, line) = self;
        match file.is_empty() {
            true => f.write_str("code that the compiler wrote"),
            false => write!(f, "{file}:{line}"),
        }
    }
}

/// An answer with the places that are to be listed.
pub struct Told<'a> {
    answer: &'a Answer,
    shown: Shown,
    /// The code at a place, lines that end with one; none where nothing is shown of it.
    code: &'a dyn Fn(&str, u32) -> Option<String>,
}

impl Answer {
    /// How many places it holds at, does not hold at, and is not known at, without those of [`Answer::unless`].
    pub fn counted(&self) -> (usize, usize, usize) {
        let mut counted = (0, 0, 0);
        for place in &self.places {
            match place.truth {
                Truth::Holds => counted.0 += 1,
                Truth::DoesNotHold(_) => counted.1 += 1,
                Truth::NotKnown(_) => counted.2 += 1,
                Truth::HoldsUnless(_) | Truth::DoesNotHoldUnless(_) => {}
            }
        }
        counted.2 += self.unclear.iter().map(|(_, of)| of.len()).sum::<usize>();
        counted
    }

    /// How many places it holds at, and does not hold at, unless a call that names no function does the step there.
    pub fn unless(&self) -> (usize, usize) {
        let count = |is: fn(&Truth) -> bool| {
            let places = self.places.iter();
            places.filter(|place| is(&place.truth)).count()
        };
        (
            count(|truth| matches!(truth, Truth::HoldsUnless(_))),
            count(|truth| matches!(truth, Truth::DoesNotHoldUnless(_))),
        )
    }

    /// What it comes to.
    pub fn outcome(&self) -> Outcome {
        if let Some(Ok(change)) = &self.change {
            return self.outcome_of(change);
        }
        match self.counted() {
            _ if !self.finished => Outcome::Unfinished,
            (1.., ..) if self.lists => Outcome::Yes,
            (_, 1.., _) => Outcome::No,
            (1.., 0, 0)
                if self.unless() == (0, 0)
                    && self.not_read.named.is_empty()
                    && self.gone.is_empty()
                    && self.elsewhere.is_empty() =>
            {
                Outcome::Yes
            }
            _ => Outcome::Open,
        }
    }

    /// The same of what a change did: what stands as before counts for nothing.
    fn outcome_of(&self, change: &Change) -> Outcome {
        let Change {
            differs,
            same,
            not_read,
            ..
        } = change;
        let is_whole = not_read.named.is_empty()
            && self.gone.is_empty()
            && self.not_read.named.is_empty()
            && self.elsewhere.is_empty();
        match differs.is_empty() {
            _ if !self.finished => Outcome::Unfinished,
            // A place that nothing tells of is no change that was found.
            _ if self.lists => match differs.iter().all(Differs::is_open) {
                true => Outcome::Open,
                false => Outcome::Yes,
            },
            _ if differs.iter().any(Differs::is_no) => Outcome::No,
            _ if !is_whole || differs.iter().any(Differs::is_open) => Outcome::Open,
            true if *same == 0 => Outcome::Open,
            _ => Outcome::Yes,
        }
    }

    /// Its text with these places.
    pub fn told(&self, shown: Shown) -> Told<'_> {
        Told {
            answer: self,
            shown,
            code: &|_, _| None,
        }
    }

    /// The places below which their code belongs, by file and line: where the check does not hold, and where it only lists them;
    /// of a change those that differ.
    pub fn shown_places(&self) -> Vec<(&str, u32)> {
        if let Some(Ok(change)) = &self.change {
            let differs = change.differs.iter();
            let differs = differs.filter(|one| one.shows_code(self.lists));
            return differs.map(|one| (one.file.as_str(), one.line)).collect();
        }
        let places = self.places.iter().filter(|one| self.shows_code(one));
        places.map(|one| (one.file.as_str(), one.line)).collect()
    }

    fn shows_code(&self, place: &Found) -> bool {
        match place.truth {
            Truth::DoesNotHold(_) => true,
            Truth::Holds => self.lists,
            _ => false,
        }
    }

    /// The same, with the `code` of a file's line below each of [`Answer::shown_places`].
    pub fn told_with<'a>(
        &'a self,
        shown: Shown,
        code: &'a dyn Fn(&str, u32) -> Option<String>,
    ) -> Told<'a> {
        Told {
            answer: self,
            shown,
            code,
        }
    }
}

impl fmt::Display for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.told(Shown::default()).fmt(f)
    }
}

impl Told<'_> {
    /// Lists those places among the answer's that `is` picks, by one word, at most so many.
    fn list(
        &self,
        f: &mut fmt::Formatter<'_>,
        word: &str,
        most: usize,
        is: impl Fn(&Truth) -> Option<&str>,
    ) -> fmt::Result {
        let places = self.answer.places.iter();
        let places: Vec<_> = places
            .filter_map(|place| Some((place, is(&place.truth)?)))
            .collect();
        for (place, why) in places.iter().take(most) {
            let Found {
                file,
                line,
                function,
                ..
            } = place;
            write!(f, "  {word:<10}  {}  {function}", At(file, *line))?;
            if !why.is_empty() {
                write!(f, ": {why}")?;
            }
            writeln!(f)?;
            if self.answer.shows_code(place) {
                f.write_str(&(self.code)(file, *line).unwrap_or_default())?;
            }
        }
        if let Some(more @ 1..) = places.len().checked_sub(most) {
            writeln!(f, "  {word:<10}  and {more} more places")?;
        }
        Ok(())
    }

    /// The places of one end, and how many there are of each kind.
    fn places(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let answer = self.answer;
        self.list(f, "no", usize::MAX, |truth| match truth {
            Truth::DoesNotHold(why) => Some(why),
            _ => None,
        })?;
        let most = if self.shown.open { usize::MAX } else { OPEN };
        self.list(f, "no unless", most, |truth| match truth {
            Truth::DoesNotHoldUnless(why) => Some(why),
            _ => None,
        })?;
        self.list(f, "yes unless", most, |truth| match truth {
            Truth::HoldsUnless(why) => Some(why),
            _ => None,
        })?;
        self.list(f, "can't tell", most, |truth| match truth {
            Truth::NotKnown(why) => Some(why),
            _ => None,
        })?;
        if self.shown.yes || answer.lists {
            let word = if answer.lists { "place" } else { "yes" };
            self.list(f, word, usize::MAX, |truth| match truth {
                Truth::Holds => Some(""),
                _ => None,
            })?;
        }
        self.unclear(f)?;
        let (yes, no, open) = answer.counted();
        let (yes_unless, no_unless) = answer.unless();
        let said = yes + no + open + yes_unless + no_unless;
        let all = said + answer.left;
        match answer.lists {
            true => {
                let plural = if yes == 1 { "" } else { "s" };
                write!(f, "  {yes} place{plural}, {open} can't tell")?;
            }
            false => write!(f, "  {no} no, {yes} yes, {open} can't tell")?,
        }
        if yes_unless + no_unless > 0 {
            write!(
                f,
                "; {no_unless} no and {yes_unless} yes unless a call that names no function does it"
            )?;
        }
        if answer.left > 0 {
            write!(f, "; {} of {all} places are not meant", answer.left)?;
        }
        if answer.derived > 0 {
            write!(
                f,
                "; {} in code that a `derive` wrote are left aside",
                answer.derived
            )?;
        }
        writeln!(f)?;
        if all == 0 && answer.derived > 0 {
            writeln!(
                f,
                "  nothing is meant: only code that a `derive` wrote does what `find` names"
            )?;
        } else if all == 0 {
            writeln!(f, "  nothing is meant: no place does what `find` names")?;
        } else if said == 0 {
            writeln!(f, "  nothing is meant: `where` leaves out all places")?;
        }
        Ok(())
    }

    fn names(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for Meant { said, paths } in &self.answer.meant {
            let more = match paths.len().saturating_sub(SHOWN) {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            let shown = &paths[..paths.len().min(SHOWN)];
            writeln!(f, "  {said}: {}{more}", shown.join(", "))?;
        }
        Ok(())
    }

    fn unclear(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let all = &self.answer.unclear;
        let most = if self.shown.open { all.len() } else { REASONS };
        for (why, of) in all.iter().take(most) {
            let count = of.len();
            writeln!(f, "  {count} more: not known whether they are meant: {why}")?;
            if self.shown.open {
                for place in of {
                    writeln!(f, "    {place}")?;
                }
            }
        }
        let rest: usize = all.iter().skip(most).map(|(_, of)| of.len()).sum();
        if rest > 0 {
            writeln!(
                f,
                "  {rest} more: not known whether they are meant, for other reasons"
            )?;
        }
        Ok(())
    }

    fn not_read(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let NotRead {
            kinds,
            named,
            shared,
            on_the_way,
            tests,
        } = &self.answer.not_read;
        for one in named {
            writeln!(f, "  not read: {one}")?;
        }
        for (word, files) in shared {
            writeln!(
                f,
                "  not read: `{word}`, which several functions are called, stands in {}",
                First(files)
            )?;
        }
        if !on_the_way.is_empty() {
            let all = on_the_way.iter().filter_map(|(word, files)| {
                Some(format!("`{word}` in {}", files.first()?))
            });
            writeln!(
                f,
                "  not read: names that several functions share, one of them on a way to a place: {}",
                First(all)
            )?;
        }
        let mut all: Vec<_> = kinds
            .iter()
            .map(|(why, files)| {
                let plural = if *files == 1 { "" } else { "s" };
                format!("{why} ({files} file{plural})")
            })
            .collect();
        if !tests && !kinds.iter().any(|(why, _)| *why == Why::Test) {
            all.push("tests".to_owned());
        }
        if !all.is_empty() {
            writeln!(f, "  not read: {}", all.join("; "))?;
        }
        Ok(())
    }
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let answer = self.answer;
        writeln!(f, "check {}", answer.check)?;
        self.names(f)?;
        for Gone { group, line, why } in &answer.gone {
            writeln!(
                f,
                "  gone from the group `{group}`, line {line} of the list: {why}"
            )?;
        }
        match &answer.change {
            Some(Ok(change)) => {
                change.write(f, answer.lists, self.code)?;
                if change.differs.is_empty() && change.same == 0 {
                    writeln!(f, "  nothing is meant at either end")?;
                }
            }
            alone => {
                self.places(f)?;
                if let Some(Err(why)) = alone {
                    writeln!(
                        f,
                        "  the base does not run it, {why}: this is the answer of the head alone"
                    )?;
                }
            }
        }
        for name in &answer.by_order {
            writeln!(
                f,
                "  by order alone: what {name} answered is not looked at; `gave` asks for it"
            )?;
        }
        if answer.to_the_end {
            writeln!(
                f,
                "  `then` counts each `.await` as coming to its end: a future that is dropped there does not do the step"
            )?;
        }
        for remark in &answer.remarks {
            writeln!(f, "  {remark}")?;
        }
        for path in &answer.elsewhere {
            writeln!(f, "  code that was not read runs {path} too, by its trait")?;
        }
        if !answer.finished {
            writeln!(f, "  not finished: the time was over")?;
        }
        writeln!(f, "  read: {} crates", answer.crates.len())?;
        let Some(Ok(change)) = &answer.change else {
            return self.not_read(f);
        };
        for (end, left) in [("base", &change.not_read), ("head", &answer.not_read)] {
            let left = left.brief();
            if !left.is_empty() {
                writeln!(f, "  not read at the {end}: {left}")?;
            }
        }
        Ok(())
    }
}
