//! What stands around a line that is in no function by a name: the statement there, and of a long one a part.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
    ops::Range,
};

use co_callers::{
    Around,
    Named,
    Namer,
    Reaches,
};
use co_core::Refusal;
use co_lints::{
    Holder,
    Script,
};

use super::Printed;

/// The text of a file, for what stands in no function by a name.
pub struct Outside<'t> {
    /// The bytes that the lines before each one take in an answer, and at the end those of all.
    before: Vec<usize>,
    /// None for a file that is no script, or that does not read as one.
    script: Option<Script<'t>>,
}

impl<'t> Outside<'t> {
    /// The most bytes of code that stand around such a line: about 150 lines.
    pub const MOST: usize = 6_000;

    /// That of the file at `path`, which holds `text`.
    pub fn of(path: &str, text: &'t str) -> Outside<'t> {
        let script = Script::is_at(path).then(|| Script::of(path, text));
        let mut before = vec![0];
        let mut size = 0;
        before.extend(text.lines().map(|line| {
            size += Printed::line(line);
            size
        }));
        Outside {
            before,
            script: script.and_then(Result::ok),
        }
    }

    /// The bytes that `lines` take in an answer.
    fn size(&self, lines: &Range<u32>) -> usize {
        let until = |line: u32| {
            let before = usize::try_from(line).unwrap_or(usize::MAX);
            let before = before.saturating_sub(1).min(self.before.len() - 1);
            self.before.get(before).copied().unwrap_or_default()
        };
        until(lines.end).saturating_sub(until(lines.start))
    }

    /// The nodes of a script that hold each of `lines`, the outermost first, and whether each is a function.
    fn holders(&self, lines: &[u32]) -> Vec<Vec<(Range<u32>, bool)>> {
        let Some(script) = &self.script else {
            return vec![Vec::new(); lines.len()];
        };
        let number = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
        let holder = |Holder { lines, is_function }: Holder| {
            (number(lines.start)..number(lines.end), is_function)
        };
        let asked = lines.iter().map(|line| usize::try_from(*line));
        let asked: Vec<usize> = asked.map(Result::unwrap_or_default).collect();
        let holders = script.around(&asked).into_iter();
        holders
            .map(|holders| holders.into_iter().map(holder).collect())
            .collect()
    }

    /// The whole statement at the top of a script that holds `line`.
    pub fn statement(&self, line: u32) -> Option<Range<u32>> {
        let holders = self.holders(&[line]).into_iter().flatten().next();
        holders.map(|(lines, _)| lines)
    }

    /// What stands around each of `lines` of a script: the statement at its top, or the largest part of a longer one that is no
    /// longer than [`Outside::MOST`], though never a part of a function. None in another file, and where nothing stands.
    pub fn around(&self, lines: &[u32]) -> Vec<Option<Range<u32>>> {
        let holders = lines.iter().zip(self.holders(lines));
        holders
            .map(|(line, holders)| self.chosen(*line, &holders))
            .collect()
    }

    fn chosen(&self, line: u32, holders: &[(Range<u32>, bool)]) -> Option<Range<u32>> {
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

/// The files of what is cut, by their paths.
pub struct Read<'t>(BTreeMap<&'t str, Outside<'t>>);

impl Read<'_> {
    /// `namer` as it stands beside code: a script by each statement that names something, with what that one names.
    fn split(&self, namer: Namer) -> Vec<Namer> {
        let at = &namer.step.at;
        let outside = self.0.get(&*at.file);
        let Some(outside) = outside.filter(|_| namer.is_loose()) else {
            return vec![namer];
        };
        let mut calls = namer.calls.clone();
        if calls.is_empty() {
            let uses = namer.uses.iter().cloned();
            calls.extend(uses.map(|name| (at.line, name)));
        }
        calls.sort();
        let lines: Vec<u32> = calls.iter().map(|(line, _)| *line).collect();
        let mut split: Vec<Namer> = Vec::new();
        for ((line, name), around) in calls.into_iter().zip(outside.around(&lines)) {
            let body = around.unwrap_or(line..line + 1);
            // Two calls may stand in one statement, and the parts of a long one may meet.
            let last = split.last().map(|one| one.step.body.end);
            if last.is_none_or(|end| body.start >= end) {
                let mut one = Namer {
                    uses: Vec::new(),
                    calls: Vec::new(),
                    ..namer.clone()
                };
                one.step.at.line = line;
                one.step.body = body.clone();
                split.push(one);
            }
            if let Some(one) = split.last_mut() {
                one.step.body.end = one.step.body.end.max(body.end);
                if !one.uses.contains(&name) {
                    one.uses.push(name.clone());
                }
                one.calls.push((line, name));
            }
        }
        split
    }

    fn split_all(&self, namers: &mut Vec<Namer>) {
        let split = mem::take(namers).into_iter();
        namers.extend(split.flat_map(|namer| self.split(namer)));
        namers.sort_by(|one, other| one.step.at.cmp(&other.step.at));
    }

    /// Gives `named` its statement where it is of a script, and a long constant of another file its lines near the first.
    fn widen(&self, named: &mut Named) {
        let line = named.at.line;
        if let Some(outside) = self.0.get(&*named.at.file).filter(|_| named.is_loose()) {
            let there = outside.around(&[line]).into_iter().flatten().next();
            named.body = there.unwrap_or_else(|| outside.near(line, named.body.clone()));
        }
    }
}

/// Whether the index knows the lines of something too widely, or by its name alone.
trait IsLoose {
    fn is_loose(&self) -> bool;
}

impl IsLoose for Named {
    fn is_loose(&self) -> bool {
        self.is_value || self.at.is_script_of(&self.name)
    }
}

impl IsLoose for Namer {
    fn is_loose(&self) -> bool {
        self.step.at.is_script_of(&self.step.name)
    }
}

/// What stands around code, some of it in no function by a name.
pub trait Cuts {
    /// The files with a place of which the index knows the whole script, or of a constant the name alone.
    fn loose(&self) -> BTreeSet<&str>;

    /// Has the statements there in the place of the script, by what is `read` of these files.
    fn cut_by(&mut self, read: &Read<'_>);

    /// The same; `texts` gives the text of each file that is there.
    fn cut(
        &mut self,
        mut texts: impl FnMut(BTreeSet<&str>) -> Result<BTreeMap<String, String>, Refusal>,
    ) -> Result<(), Refusal> {
        let files = self.loose();
        if !files.is_empty() {
            let texts = texts(files)?;
            let texts = texts.iter();
            let read = texts.map(|(file, text)| (&**file, Outside::of(file, text)));
            self.cut_by(&Read(read.collect()));
        }
        Ok(())
    }
}

impl Cuts for Reaches {
    fn loose(&self) -> BTreeSet<&str> {
        let callers = self.steps.iter().flat_map(|step| &step.callers);
        let callers = callers.filter(|one| one.is_loose());
        let named = self.named.iter().filter(|one| one.is_loose());
        let files = callers.map(|one| &*one.step.at.file);
        files.chain(named.map(|one| &*one.at.file)).collect()
    }

    fn cut_by(&mut self, read: &Read<'_>) {
        for step in &mut self.steps {
            read.split_all(&mut step.callers);
        }
        for named in &mut self.named {
            read.widen(named);
        }
    }
}

impl Cuts for Around {
    fn loose(&self) -> BTreeSet<&str> {
        let tests = self.tests.nearest.iter().filter(|one| one.is_loose());
        let mut files = self.reaches.loose();
        files.extend(tests.map(|one| &*one.step.at.file));
        files
    }

    fn cut_by(&mut self, read: &Read<'_>) {
        self.reaches.cut_by(read);
        read.split_all(&mut self.tests.nearest);
    }
}
