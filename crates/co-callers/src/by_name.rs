//! Code by its name: what a word means in an index, and what stands around it.

use crate::{
    Asked,
    Namer,
    Place,
    Reaches,
    change::{
        Change,
        Hunks,
    },
    graph::{
        Graph,
        Names,
    },
    index::{
        Call,
        How,
        Index,
        Item,
    },
};
use co_core::{
    CommandRunner,
    RunError,
};
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    fmt,
    ops::Range,
    path::Path,
};

/// What an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// A function or a method.
    Function,
    /// A type or a trait.
    Type,
    /// A constant or a variable.
    Value,
}

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            What::Function => "function",
            What::Type => "type",
            What::Value => "value",
        })
    }
}

/// An item of an index, as a list names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// Its number there.
    pub(crate) number: u32,
    /// Its name, below its crate.
    pub name: String,
    /// Where it stands.
    pub at: Place,
    /// What it is.
    pub what: What,
    /// Whether it serves tests alone.
    pub test: bool,
}

/// By its name and its place.
impl fmt::Display for Listed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` {}, {}", self.name, self.at, self.what)
    }
}

/// What a word means in an index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Meant {
    /// One item, and the others whose names end the same way.
    One(Listed, Vec<Listed>),
    /// Several items, by file and line.
    Several(Vec<Listed>),
    /// A file, with what it holds from its first line down.
    File(String, Vec<Listed>),
    /// Several files.
    Files(Vec<String>),
    /// Nothing that the index holds.
    Nothing,
}

/// What stands around an item that somebody asks for by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Around {
    /// It, as what a change would touch, and what it reaches, without the gaps of the index, which are the same for each.
    pub reaches: Reaches,
    /// Its tests.
    pub tests: NearTests,
    /// What stands for it where a trait declares it.
    pub implemented: Vec<Listed>,
}

/// The tests that are nearest to an item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NearTests {
    /// How many calls lie between them and the item: one where they name it themselves; none where no test is known.
    pub steps: usize,
    /// They, and the helpers of tests among them.
    pub nearest: Vec<Namer>,
    /// The tests that come there by these helpers.
    pub by_helpers: Vec<Namer>,
}

impl Item {
    fn listed(&self, number: u32) -> Listed {
        Listed {
            number,
            name: self.name.clone(),
            at: self.at.clone(),
            what: match (self.is_type, self.is_value) {
                (true, _) => What::Type,
                (false, true) => What::Value,
                (false, false) => What::Function,
            },
            test: self.test,
        }
    }

    /// Whether it has a line, which only an index laid on a folder takes away.
    fn is_there(&self) -> bool {
        self.at.line > 0
    }

    /// Whether `name` is its whole name or the last parts of it.
    fn is_named(&self, name: &str) -> bool {
        let before = self.name.strip_suffix(name);
        before.is_some_and(|before| before.is_empty() || before.ends_with("::"))
    }
}

impl Index {
    /// What `word` means: a file by its path or the end of that, a line of one as `<file>:<line>`, or a name by its last parts.
    pub fn meant(&self, word: &str) -> Meant {
        let word = word.trim_start_matches("./");
        if word.is_empty() {
            return Meant::Nothing;
        }
        if let Some((file, line)) = word.rsplit_once(':')
            && let Ok(line) = line.parse()
        {
            return self.at_line(file, line);
        }
        let mut files = self.files_called(word);
        match (files.pop(), files.is_empty()) {
            (Some(file), true) => return Meant::File(file.to_owned(), self.held_by(file)),
            (Some(last), false) => {
                files.push(last);
                return Meant::Files(files.into_iter().map(str::to_owned).collect());
            }
            (None, _) => {}
        }
        let named = (0..).zip(&self.items);
        let named = named.filter(|(_, item)| item.is_there() && item.is_named(word));
        let mut named: Vec<(usize, Listed)> = named
            .map(|(number, item)| {
                // A test's helper may have the name of what it tests.
                let rank = match (item.test, item.name == word) {
                    (false, true) => 0,
                    (false, false) => 1,
                    (true, _) => 2,
                };
                (rank, item.listed(number))
            })
            .collect();
        named.sort_by(|(one, a), (other, b)| (one, &a.at).cmp(&(other, &b.at)));
        let Some(best) = named.first().map(|(rank, _)| *rank) else {
            return Meant::Nothing;
        };
        let count = named.iter().filter(|(rank, _)| *rank == best).count();
        let mut named = named.into_iter().map(|(_, item)| item);
        match (count, named.next()) {
            (1, Some(one)) => Meant::One(one, named.collect()),
            (_, first) => Meant::Several(first.into_iter().chain(named).collect()),
        }
    }

    /// The files with code whose paths are `word` or end with it.
    fn files_called(&self, word: &str) -> Vec<&str> {
        if !word.contains(['.', '/']) {
            return Vec::new();
        }
        let items = self.items.iter().filter(|item| item.is_there());
        let files: BTreeSet<&str> = items.map(|item| &*item.at.file).collect();
        if let Some(whole) = files.get(word) {
            return vec![whole];
        }
        let ending = format!("/{word}");
        let ends = files.into_iter().filter(|file| file.ends_with(&ending));
        ends.collect()
    }

    /// What `file` holds, from its first line down.
    fn held_by(&self, file: &str) -> Vec<Listed> {
        let items = (0..).zip(&self.items);
        let held = items.filter(|(_, item)| item.is_there() && item.at.file == file);
        let mut held: Vec<Listed> =
            held.map(|(number, item)| item.listed(number)).collect();
        held.sort_by_key(|item| item.at.line);
        held
    }

    /// The innermost item on the `line` of the file that `word` names.
    fn at_line(&self, word: &str, line: u32) -> Meant {
        let files = self.files_called(word);
        let [file] = files[..] else {
            return match files.is_empty() {
                true => Meant::Nothing,
                false => Meant::Files(files.into_iter().map(str::to_owned).collect()),
            };
        };
        let items = (0..).zip(&self.items);
        let holds = items.filter(|(_, item)| {
            item.at.file == file && (item.first..=item.last).contains(&line)
        });
        // Of several on one line the one is meant whose name stands there.
        let innermost = holds.max_by_key(|(_, item)| {
            (item.first, Reverse(item.last), item.at.line == line)
        });
        innermost.map_or(Meant::Nothing, |(number, item)| {
            Meant::One(item.listed(number), Vec::new())
        })
    }

    /// What stands around `item` of this index.
    pub fn around(&self, item: &Listed) -> Around {
        let none = Change::default();
        let graph = Graph::from(self, &none, [item.number].into());
        // A trait's declaration calls each function that stands for it, by its own name.
        let last = item.name.rsplit("::").next().unwrap_or_default();
        let by_trait = |call: &Call| call.how == How::Trait && call.by == item.number;
        let items = (0..).zip(&self.items);
        let implemented = items.filter(|(_, one)| {
            one.is_there() && one.is_named(last) && one.callers.iter().any(by_trait)
        });
        Around {
            reaches: Reaches {
                gaps: Vec::new(),
                ..self.walk(&graph)
            },
            tests: graph.tests(item.number),
            implemented: implemented
                .map(|(number, one)| one.listed(number))
                .collect(),
        }
    }

    /// The same index with the lines that its code has in the folder `clone` now, and the files that differ there. What stands
    /// there no more is named by nobody and has no line.
    pub fn laid_on(
        mut self,
        clone: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<(Index, Vec<String>), RunError> {
        let diff = Asked::folder_diff(clone, &self.commit, runner)?;
        let change = Change::read_all(&diff);
        let files: Vec<&str> = self
            .items
            .iter()
            .map(|item| item.at.file.as_str())
            .collect();
        let hunks: Vec<Option<&Hunks<'_>>> = files
            .into_iter()
            .map(|file| change.files.get(file))
            .collect();
        for (item, hunks) in self.items.iter_mut().zip(&hunks) {
            if let Some(hunks) = hunks {
                let body = hunks.moved(item.first..item.last + 1);
                (item.first, item.last) = (body.start, body.end.saturating_sub(1));
                item.at.line = match body.is_empty() {
                    true => 0,
                    false => hunks.line(item.at.line),
                };
            }
        }
        let stands: Vec<bool> = self.items.iter().map(Item::is_there).collect();
        for item in &mut self.items {
            item.callers
                .retain(|call| stands.get(call.by as usize) == Some(&true));
            for call in &mut item.callers {
                if let Some(Some(hunks)) = hunks.get(call.by as usize) {
                    call.line = hunks.line(call.line);
                }
            }
        }
        let differ = change.files.keys().map(|file| file.to_string()).collect();
        Ok((self, differ))
    }

    /// What is missing from it, a sentence each.
    pub fn gaps(&self) -> &[String] {
        &self.gaps
    }
}

impl Hunks<'_> {
    /// Where the `line` from before the change stands after it: at the new lines where it went.
    fn line(&self, line: u32) -> u32 {
        match self.at(line) {
            Moved::To(line) => line,
            Moved::Into(new) => new.start,
        }
    }

    /// Where `lines` stand after the change, with what came into their place; empty where they went without any.
    fn moved(&self, lines: Range<u32>) -> Range<u32> {
        if self.gone || lines.is_empty() {
            return 0..0;
        }
        let start = self.line(lines.start);
        let end = match self.at(lines.end - 1) {
            Moved::To(line) => line + 1,
            Moved::Into(new) => new.end,
        };
        match start < end {
            true => start..end,
            false => 0..0,
        }
    }

    fn at(&self, line: u32) -> Moved {
        let mut moved = line;
        for hunk in &self.parts {
            if hunk.old.contains(&line) {
                return Moved::Into(hunk.new.clone());
            }
            if hunk.old.end <= line {
                moved = line - hunk.old.end + hunk.new.end;
            }
        }
        Moved::To(moved)
    }
}

/// Where a change moves a line.
enum Moved {
    /// To this one.
    To(u32),
    /// It went, and these came in its place.
    Into(Range<u32>),
}

impl Graph<'_> {
    /// Who names one of `items`, tests too, those that are `met` left out. A type is named and never called, so what names one
    /// counts for `start` alone.
    fn namers(
        &self,
        items: &[u32],
        start: u32,
        met: &HashSet<u32>,
    ) -> BTreeMap<u32, Namer> {
        let mut over: BTreeMap<u32, Namer> = BTreeMap::new();
        let all = items.iter().flat_map(|item| {
            let callers = self.all_callers(*item);
            callers.map(move |names| (*item, names))
        });
        let counts = |(item, names): &(u32, Names)| {
            (names.how != How::Type || *item == start) && !met.contains(&names.by)
        };
        for (item, names) in all.filter(counts) {
            let one = over.entry(names.by).or_insert_with(|| Namer {
                step: self.step(&names),
                uses: Vec::new(),
            });
            let name = self.name(item);
            if !one.uses.iter().any(|known| known == name) {
                one.uses.push(name.to_owned());
            }
        }
        over
    }

    /// The tests that are nearest to `start`.
    fn tests(&self, start: u32) -> NearTests {
        let mut tests = NearTests::default();
        let mut met = HashSet::from([start]);
        let mut below = vec![start];
        let mut steps = 0;
        while !below.is_empty() {
            steps += 1;
            let mut over = self.namers(&below, start, &met);
            met.extend(over.keys());
            if tests.steps > 0 || over.keys().any(|by| self.is_test(*by)) {
                over.retain(|by, _| self.is_test(*by));
            }
            below = over.keys().copied().collect();
            if tests.steps > 0 {
                tests.by_helpers.extend(Namer::sorted(over));
            } else if below.first().is_some_and(|by| self.is_test(*by)) {
                tests.steps = steps;
                tests.nearest = Namer::sorted(over);
            }
        }
        tests
    }
}
