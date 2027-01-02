//! What a change did: the lines that it touched, and the places of a check that are new, gone or answer otherwise for it.
//!
//! A place on a line that the change left alone is the place of the base on that line which does the same. One on a line that
//! it put in is new, and one on a line that it took out is gone: nothing tells which of them stands for which.

use crate::{
    answer::At,
    facts::Unseen,
    names::{
        last,
        short,
    },
    program::Program,
    truth::Truth,
};
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    mem,
    ops::{
        Range,
        RangeInclusive,
    },
};

/// The files that a change touches, each by its path as the facts of both ends name it. One that got another name is gone
/// and new.
#[derive(Debug, Default)]
pub struct Touched {
    /// What it did to each.
    pub files: BTreeMap<String, TouchedFile>,
    /// The files that the facts name and git does not keep, as those that a build writes: nothing tells what changed in them.
    pub unkept: BTreeSet<String>,
}

/// What a change did to one file.
#[derive(Debug, Default)]
pub struct TouchedFile {
    /// The lines that it replaced, from the first one down.
    pub parts: Vec<Replaced>,
    /// The first and the last line of each function, type and constant that stands there now.
    pub items: Vec<RangeInclusive<u32>>,
    /// Whether it was there before, and is now.
    pub came: Came,
}

/// Whether a file stands at both ends of a change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Came {
    /// At both.
    #[default]
    Stayed,
    /// At the head alone.
    New,
    /// At the base alone.
    Gone,
}

/// Lines, from 1, that came into the place of others. Where there are none, both ends name the line that the others stand
/// before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replaced {
    /// Those that it took out, by their numbers at the base.
    pub old: Range<u32>,
    /// Those that it put in, by their numbers at the head.
    pub new: Range<u32>,
}

impl TouchedFile {
    /// Whether this line of the head was put in.
    fn puts_in(&self, line: u32) -> bool {
        self.parts.iter().any(|part| part.new.contains(&line))
    }

    /// Whether this line of the base was taken out.
    fn takes_out(&self, line: u32) -> bool {
        self.parts.iter().any(|part| part.old.contains(&line))
    }

    /// The number that a line of the head had at the base; none for one that was put in.
    fn before(&self, line: u32) -> Option<u32> {
        if self.puts_in(line) {
            return None;
        }
        let above = self.parts.iter().rfind(|part| part.new.end <= line);
        Some(above.map_or(line, |part| line - part.new.end + part.old.end))
    }

    /// Whether the innermost item that holds this line of the head was touched, by lines that were taken out of it too; none
    /// where no item is known to hold it.
    fn touches_around(&self, line: u32) -> Option<bool> {
        let around = self.items.iter().filter(|item| item.contains(&line));
        let item = around.min_by_key(|item| item.end() - item.start())?;
        let (first, last) = (*item.start(), *item.end());
        Some(self.parts.iter().any(|part| match part.new.is_empty() {
            true => first < part.new.start && part.new.start <= last,
            false => part.new.start <= last && first < part.new.end,
        }))
    }
}

impl Touched {
    /// Whether the change touched this line of the head or the function that holds it; none where the end of that is not told.
    pub(crate) fn touches(&self, file: &str, line: u32) -> Option<bool> {
        match self.files.get(file) {
            None if self.unkept.contains(file) => None,
            None => Some(false),
            Some(file) if file.puts_in(line) => Some(true),
            Some(file) => file.touches_around(line),
        }
    }

    fn came(&self, file: &str) -> Came {
        self.files.get(file).map_or(Came::Stayed, |file| file.came)
    }
}

/// How a place stands to a check at one end of a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    /// It is not there.
    Absent,
    /// It is not there, and this is why that may be for want of facts.
    NotRead(String),
    /// Its lines `where` leave it out.
    NotMeant,
    /// The change touched neither it nor its function, and the check asks for those alone.
    Untouched,
    /// It is not known whether the lines `where` leave it out.
    Unclear(String),
    /// This is what the check says of it.
    Is(Truth),
}

impl Stands {
    /// Whether the check is about it, as far as that is known.
    fn is_asked(&self) -> bool {
        matches!(self, Self::Unclear(_) | Self::Is(_))
    }

    /// Whether the check says the same, whatever the reasons are: those name lines, which move.
    fn says_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Is(one), Self::Is(other)) => {
                mem::discriminant(one) == mem::discriminant(other)
            }
            _ => mem::discriminant(self) == mem::discriminant(other),
        }
    }

    /// It in a word, and why.
    fn told(&self, lists: bool) -> (&'static str, &str) {
        match self {
            Self::Absent => ("not there", ""),
            Self::NotRead(why) => ("not read", why),
            Self::NotMeant | Self::Untouched => ("not meant", ""),
            Self::Unclear(why) => ("not known whether it is meant", why),
            Self::Is(Truth::Holds) if lists => ("a place", ""),
            Self::Is(Truth::Holds) => ("yes", ""),
            Self::Is(Truth::DoesNotHold(why)) => ("no", why),
            Self::Is(Truth::DoesNotHoldUnless(why)) => ("no unless", why),
            Self::Is(Truth::HoldsUnless(why)) => ("yes unless", why),
            Self::Is(Truth::NotKnown(why)) => ("can't tell", why),
        }
    }
}

/// A place of a check at one end of a change.
pub(crate) struct Stood<'f> {
    pub(crate) file: &'f str,
    pub(crate) line: u32,
    /// The path of the function that it stands in.
    pub(crate) item: &'f str,
    /// The path of what it calls, makes or sets, or the word for what ends the program; empty where it does something else.
    pub(crate) does: &'f str,
    /// The first file of its crate.
    pub(crate) root: &'f str,
    pub(crate) stands: Stands,
}

/// A place that a change made, took away or has answer otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Differs {
    /// The file.
    pub file: String,
    /// The line at the head; of a place that is gone at the base.
    pub line: u32,
    /// The function that it stands in.
    pub function: String,
    /// How it stood at the base.
    pub was: Stands,
    /// How it stands at the head.
    pub is: Stands,
}

/// How a place differs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    New,
    Gone,
    Otherwise,
    /// The facts of one end do not tell.
    Untold,
}

impl Differs {
    fn how(&self) -> How {
        match (&self.was, &self.is) {
            (Stands::NotRead(_), _) | (_, Stands::NotRead(_)) => How::Untold,
            (Stands::Absent, _) => How::New,
            (_, Stands::Absent) => How::Gone,
            _ => How::Otherwise,
        }
    }

    /// Whether the check does not hold there now, and the facts of both ends tell of it.
    pub fn is_no(&self) -> bool {
        self.how() != How::Untold && matches!(self.is, Stands::Is(Truth::DoesNotHold(_)))
    }

    /// Whether something about it is not known.
    pub fn is_open(&self) -> bool {
        let known = match &self.is {
            Stands::Is(truth) => {
                matches!(truth, Truth::Holds | Truth::DoesNotHold(_))
            }
            Stands::Unclear(_) | Stands::NotRead(_) => false,
            Stands::Absent | Stands::NotMeant | Stands::Untouched => true,
        };
        !known || self.how() == How::Untold
    }

    /// The word that stands before it, and what stands behind its function.
    fn told(&self, lists: bool) -> (String, String) {
        let because = |(word, why): (&str, &str)| match why.is_empty() {
            true => word.to_owned(),
            false => format!("{word}: {why}"),
        };
        let (was, _) = self.was.told(lists);
        let is = because(self.is.told(lists));
        match (&self.was, &self.is) {
            (Stands::NotRead(why), _) => (
                "can't tell".to_owned(),
                format!("{is}; not known whether it is new: {why}"),
            ),
            (_, Stands::NotRead(why)) => (
                "can't tell".to_owned(),
                format!("was {was}; not known whether it is gone: {why}"),
            ),
            (Stands::Absent, _) => ("new".to_owned(), is),
            (_, Stands::Absent) => ("gone".to_owned(), format!("was {was}")),
            _ => (format!("was {was}"), format!("now {is}")),
        }
    }
}

/// What a change did to the places of a check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The places that differ, those at which the check does not hold now first, then by file and line.
    pub differs: Vec<Differs>,
    /// How many the check says the same of as before.
    pub same: usize,
    /// What the base did not read that may hold places or a name of the check.
    pub not_read: Vec<String>,
    /// Whether the check asks for touched code alone.
    pub of_touched: bool,
}

/// What stands on one line of the base and does one thing, in one crate.
type Key<'k> = (&'k str, &'k str, u32, &'k str);

impl Change {
    /// What lies between the places of `base` and those of `head`.
    pub(crate) fn between(
        (base, was): (&Program<'_>, &[Stood<'_>]),
        (head, is): (&Program<'_>, &[Stood<'_>]),
        touched: &Touched,
    ) -> (Vec<Differs>, usize) {
        let mut lines: BTreeMap<Key<'_>, [Vec<&Stood<'_>>; 2]> = BTreeMap::new();
        let mut pairs = Vec::new();
        for one in was {
            if touched.unkept.contains(one.file) {
                pairs.push((Some(one), None));
                continue;
            }
            let file = touched.files.get(one.file);
            match file.is_some_and(|file| file.takes_out(one.line)) {
                true => pairs.push((Some(one), None)),
                false => {
                    let key = (one.root, one.file, one.line, one.does);
                    lines.entry(key).or_default()[0].push(one);
                }
            }
        }
        for one in is {
            let line = match touched.files.get(one.file) {
                _ if touched.unkept.contains(one.file) => None,
                Some(file) => file.before(one.line),
                None => Some(one.line),
            };
            match line {
                None => pairs.push((None, Some(one))),
                Some(line) => {
                    let key = (one.root, one.file, line, one.does);
                    lines.entry(key).or_default()[1].push(one);
                }
            }
        }
        for [mut was, is] in lines.into_values() {
            // Several on one line are compared as a whole: first those that say the same go together.
            let mut left = Vec::new();
            for one in is {
                let same = was.iter().position(|of| of.stands.says_as(&one.stands));
                match same {
                    Some(at) => pairs.push((Some(was.remove(at)), Some(one))),
                    None => left.push(one),
                }
            }
            let mut was = was.into_iter();
            pairs.extend(left.into_iter().map(|one| (was.next(), Some(one))));
            pairs.extend(was.map(|one| (Some(one), None)));
        }
        let (mut differs, mut same) = (Vec::new(), 0);
        for (was, is) in pairs {
            let stood = |one: Option<&Stood<'_>>| one.map(|one| one.stands.clone());
            let lacks = |program: &Program<'_>, of: Option<&Stood<'_>>, came| {
                let why = of.and_then(|of| program.lacks_place(of, touched, came));
                why.map_or(Stands::Absent, Stands::NotRead)
            };
            let Some(at) = is.or(was) else { continue };
            let (before, now) = (
                stood(was).unwrap_or_else(|| lacks(base, is, Came::New)),
                stood(is).unwrap_or_else(|| lacks(head, was, Came::Gone)),
            );
            if now == Stands::Untouched || !(before.is_asked() || now.is_asked()) {
                continue;
            }
            if before.says_as(&now) {
                same += 1;
                continue;
            }
            differs.push(Differs {
                file: at.file.to_owned(),
                line: at.line,
                function: short(at.item),
                was: before,
                is: now,
            });
        }
        differs.sort_by(|one, other| {
            let place = |of: &Differs| (Reverse(of.is_no()), of.is == Stands::Absent);
            let by_place = place(one).cmp(&place(other));
            by_place.then_with(|| (&one.file, one.line).cmp(&(&other.file, other.line)))
        });
        (differs, same)
    }

    /// Writes them, with `code` below each one that is a no or is listed.
    pub(crate) fn write(
        &self,
        f: &mut fmt::Formatter<'_>,
        lists: bool,
        code: &dyn Fn(&str, u32) -> Option<String>,
    ) -> fmt::Result {
        for one in &self.differs {
            let (word, said) = one.told(lists);
            let Differs {
                file,
                line,
                function,
                ..
            } = one;
            let at = At(file, *line);
            writeln!(f, "  {word:<10}  {at}  {function}: {said}")?;
            if one.shows_code(lists) {
                f.write_str(&code(file, *line).unwrap_or_default())?;
            }
        }
        let count = |how| self.differs.iter().filter(|one| one.how() == how).count();
        let (new, gone) = (count(How::New), count(How::Gone));
        writeln!(
            f,
            "  {new} new, {gone} gone, {} otherwise, {} can't tell; {} as before",
            count(How::Otherwise),
            count(How::Untold),
            self.same
        )?;
        if new > 0 && gone > 0 {
            writeln!(
                f,
                "  a place on a line that was written anew is gone and new, and so is all of a function that moved or of a file with another name"
            )?;
        }
        if self.of_touched {
            writeln!(
                f,
                "  only touched functions are asked about: without `where changed` the answers that changed elsewhere stand here too"
            )?;
        }
        for one in &self.not_read {
            writeln!(f, "  not read at the base: {one}")?;
        }
        Ok(())
    }
}

impl Differs {
    /// Whether the code at the head belongs below it.
    pub(crate) fn shows_code(&self, lists: bool) -> bool {
        match &self.is {
            Stands::Is(Truth::DoesNotHold(_)) => true,
            Stands::Is(Truth::Holds) => lists,
            _ => false,
        }
    }
}

impl Program<'_> {
    /// Why this end of a change may have a place that its facts do not tell of; none where it has not, as in a crate whose
    /// first file `came` so.
    fn lacks_place(
        &self,
        place: &Stood<'_>,
        touched: &Touched,
        came: Came,
    ) -> Option<String> {
        if touched.unkept.contains(place.file) {
            return Some(
                "git does not keep its file, so its lines are not compared".to_owned(),
            );
        }
        if touched.came(place.root) == came {
            return None;
        }
        if !self.roots().any(|root| root == place.root) {
            return Some(format!("the crate of {} has no facts there", place.root));
        }
        if touched.came(place.file) == came {
            return None;
        }
        let is_it = |one: &&Unseen| {
            let name = one.name.as_deref();
            one.file == place.file
                && (one.lines.is_none() || name == Some(last(place.item)))
        };
        let one = self.unread().iter().find(is_it)?;
        Some(format!("{one} was not read there, {}", one.why))
    }
}
