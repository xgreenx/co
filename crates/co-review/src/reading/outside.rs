//! What stands around a line that is in no function by a name: the statement there, and of a long one a part.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ops::Range,
};

use co_callers::{
    Around,
    Namer,
    Place,
    Reaches,
};
use co_core::Refusal;
use co_lints::{
    Holder,
    Script,
};

/// The text of a file, for what stands in no function by a name.
pub struct Outside<'t> {
    lines: Vec<&'t str>,
    /// None for a file that is no script, or that does not read as one.
    script: Option<Script<'t>>,
}

impl<'t> Outside<'t> {
    /// The most bytes of code that stand around such a line: about 150 lines.
    pub const MOST: usize = 6_000;

    /// That of the file at `path`, which holds `text`.
    pub fn of(path: &str, text: &'t str) -> Outside<'t> {
        let script = Script::is_at(path).then(|| Script::of(path, text));
        Outside {
            lines: text.lines().collect(),
            script: script.and_then(Result::ok),
        }
    }

    /// The bytes that `lines` take in an answer, each with its number and its end.
    fn size(&self, lines: &Range<u32>) -> usize {
        let first = usize::try_from(lines.start).unwrap_or(usize::MAX);
        let there = self.lines.iter().skip(first.saturating_sub(1));
        there.take(lines.len()).map(|line| line.len() + 9).sum()
    }

    /// The nodes of a script that hold `line`, the outermost first.
    fn holders(&self, line: u32) -> Vec<(Range<u32>, bool)> {
        let (Some(script), Ok(line)) = (&self.script, usize::try_from(line)) else {
            return Vec::new();
        };
        let number = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
        let holders = script.around(line).into_iter();
        let holders = holders.map(|Holder { lines, is_function }| {
            (number(lines.start)..number(lines.end), is_function)
        });
        holders.collect()
    }

    /// The whole statement at the top of a script that holds `line`.
    pub fn statement(&self, line: u32) -> Option<Range<u32>> {
        self.holders(line)
            .into_iter()
            .next()
            .map(|(lines, _)| lines)
    }

    /// What stands around `line` of a script: the statement at its top, or the largest part of a longer one that is no longer than
    /// [`Outside::MOST`], though never a part of a function. None in another file, and where nothing stands.
    pub fn around(&self, line: u32) -> Option<Range<u32>> {
        let holders = self.holders(line);
        let fits = |(lines, _): &(Range<u32>, bool)| self.size(lines) <= Outside::MOST;
        let first = holders.iter().position(fits).unwrap_or(holders.len());
        let (long, short) = holders.split_at(first);
        let function = long.iter().rfind(|(_, is_function)| *is_function);
        if let Some((lines, _)) = function.or(short.first()) {
            return Some(lines.clone());
        }
        let (lines, _) = long.last()?;
        Some(self.near(line, lines.clone()))
    }

    /// Those of the lines `within` that stand nearest to `line`, as many as [`Outside::MOST`] bytes take; all where these are no more.
    pub fn near(&self, line: u32, within: Range<u32>) -> Range<u32> {
        if self.size(&within) <= Outside::MOST {
            return within;
        }
        let mut near = line..line + 1;
        loop {
            let above = near.start.saturating_sub(1).max(within.start)..near.end;
            let below = near.start..(near.end + 1).min(within.end);
            let before = near.clone();
            for wider in [above, below] {
                let wider = wider.start.min(near.start)..wider.end.max(near.end);
                if self.size(&wider) <= Outside::MOST {
                    near = wider;
                }
            }
            if near == before {
                return near;
            }
        }
    }
}

/// A place whose lines the index knows too widely, or by a name alone.
struct Loose<'r> {
    at: &'r Place,
    body: &'r mut Range<u32>,
    /// Whether it is a constant, whose lines are its own where it is in no script.
    is_value: bool,
}

/// What stands around code, some of it in no function by a name.
pub trait Cuts {
    /// Has what stands around such a place in the place of the whole script; `texts` gives the text of each file that is there.
    fn cut(
        &mut self,
        texts: impl FnMut(BTreeSet<&str>) -> Result<BTreeMap<String, String>, Refusal>,
    ) -> Result<(), Refusal>;
}

impl Loose<'_> {
    fn of_namers(namers: &mut [Namer]) -> impl Iterator<Item = Loose<'_>> {
        let steps = namers.iter_mut().map(|one| &mut one.step);
        steps
            .filter(|step| step.at.is_script_of(&step.name))
            .map(|step| Loose {
                at: &step.at,
                body: &mut step.body,
                is_value: false,
            })
    }

    fn of_reaches(reaches: &mut Reaches) -> impl Iterator<Item = Loose<'_>> {
        let steps = reaches.steps.iter_mut();
        let callers = steps.flat_map(|step| Loose::of_namers(&mut step.callers));
        let named = reaches.named.iter_mut();
        let named = named.filter(|one| one.is_value || one.at.is_script_of(&one.name));
        callers.chain(named.map(|one| Loose {
            at: &one.at,
            body: &mut one.body,
            is_value: one.is_value,
        }))
    }

    fn cut(
        all: Vec<Loose<'_>>,
        mut texts: impl FnMut(BTreeSet<&str>) -> Result<BTreeMap<String, String>, Refusal>,
    ) -> Result<(), Refusal> {
        if all.is_empty() {
            return Ok(());
        }
        let texts = texts(all.iter().map(|one| &*one.at.file).collect())?;
        let read = texts.iter();
        let read: BTreeMap<&str, Outside<'_>> = read
            .map(|(file, text)| (&**file, Outside::of(file, text)))
            .collect();
        for one in all {
            let Some(outside) = read.get(&*one.at.file) else {
                continue;
            };
            let line = one.at.line;
            *one.body = match outside.around(line) {
                Some(around) => around,
                None if one.is_value => outside.near(line, one.body.clone()),
                None => line..line + 1,
            };
        }
        Ok(())
    }
}

impl Cuts for Reaches {
    fn cut(
        &mut self,
        texts: impl FnMut(BTreeSet<&str>) -> Result<BTreeMap<String, String>, Refusal>,
    ) -> Result<(), Refusal> {
        Loose::cut(Loose::of_reaches(self).collect(), texts)
    }
}

impl Cuts for Around {
    fn cut(
        &mut self,
        texts: impl FnMut(BTreeSet<&str>) -> Result<BTreeMap<String, String>, Refusal>,
    ) -> Result<(), Refusal> {
        let tests = Loose::of_namers(&mut self.tests.nearest);
        let all = Loose::of_reaches(&mut self.reaches).chain(tests);
        Loose::cut(all.collect(), texts)
    }
}
