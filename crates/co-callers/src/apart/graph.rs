//! The code at the head of a change by the index of that commit: which items the change is in, and who names each.

use crate::{
    Kind,
    Named,
    Place,
    apart::change::{
        Change,
        Hunk,
        runs_nothing,
    },
    contracts,
    index::{
        Call,
        How,
        Index,
        Item,
        What,
    },
    script,
};
use co_core::SolidityPath as _;
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    ops::Range,
    path::Path,
};

/// The code at the head of a change: the items of its index by their numbers.
pub(crate) struct Graph<'i> {
    index: &'i Index,
    /// The changed files.
    change: &'i Change<'i>,
    /// All that the change changes or adds.
    starts: BTreeSet<u32>,
    /// Those of them that the change adds.
    new: BTreeSet<u32>,
    /// Where the change is in contracts and in no item of theirs.
    beside: Vec<Place>,
}

/// Who names an item, with the line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Names {
    pub(crate) by: u32,
    pub(crate) line: u32,
    pub(crate) how: How,
}

/// The items of each changed file by their numbers, those that serve tests too.
type Touched<'i> = HashMap<&'i str, Vec<(u32, &'i Item)>>;

impl<'i> Graph<'i> {
    /// What `change` does to the code of `index`, that of its head. `before` is the index without it: an item that is not
    /// there is new. Where none is kept, or it lacks the item's file, one whose lines are all new is.
    pub(crate) fn of(
        index: &'i Index,
        change: &'i Change<'i>,
        before: Option<&Index>,
    ) -> Graph<'i> {
        let mut touched = Touched::new();
        for (number, item) in (0..).zip(&index.items) {
            let file = item.at.file.as_str();
            if change.files.contains_key(file) {
                touched.entry(file).or_default().push((number, item));
            }
        }
        let mut starts = BTreeSet::new();
        let mut beside = Vec::new();
        for (file, hunks) in &change.files {
            let standing = Standing {
                items: touched.get(file.as_ref()).map_or(&[][..], Vec::as_slice),
                has_blocks: has_blocks(file),
            };
            for hunk in &hunks.parts {
                starts.extend(standing.changed(hunk));
                let line = standing
                    .beside(hunk)
                    .filter(|_| index.reads_contracts(file));
                beside.extend(line.map(|line| Place {
                    file: file.to_string(),
                    line,
                }));
            }
        }
        for declared in index.called_as_implemented(&starts) {
            starts.remove(&declared);
        }
        let stood: HashSet<&str> = before
            .iter()
            .flat_map(|before| &before.items)
            .map(|item| item.name.as_str())
            .collect();
        let is_new = |number: &u32| {
            let item = index.items.get(*number as usize);
            item.is_some_and(|item| {
                let tells = before.is_some_and(|before| !before.lacks(&item.at.file));
                !stood.contains(item.name.as_str()) && (tells || change.holds(item))
            })
        };
        Graph {
            index,
            change,
            new: starts.iter().copied().filter(is_new).collect(),
            starts,
            beside,
        }
    }

    /// The code of `index` around `starts`, items that somebody asks for. `none` is a change of nothing.
    pub(crate) fn from(
        index: &'i Index,
        none: &'i Change<'i>,
        starts: BTreeSet<u32>,
    ) -> Graph<'i> {
        Graph {
            index,
            change: none,
            starts,
            new: BTreeSet::new(),
            beside: Vec::new(),
        }
    }

    /// The numbers of all that the change changes or adds.
    pub(crate) fn starts(&self) -> impl Iterator<Item = u32> {
        self.starts.iter().copied()
    }

    fn item(&self, number: u32) -> Option<&'i Item> {
        self.index.items.get(number as usize)
    }

    pub(crate) fn name(&self, number: u32) -> &'i str {
        self.item(number).map_or("", |item| &item.name)
    }

    /// What is missing from the index for this change, a sentence each.
    pub(crate) fn gaps(&self) -> Vec<String> {
        let files: BTreeSet<String> = self
            .change
            .files
            .keys()
            .filter_map(|file| self.unread(file))
            .collect();
        let gaps = self.index.gaps.iter().cloned().chain(files);
        gaps.chain(self.around_contracts()).collect()
    }

    /// What the change does around the contracts, so that it stands in no way: where it is in none of their items, and in
    /// what they are compiled with.
    fn around_contracts(&self) -> impl Iterator<Item = String> {
        let beside = self.beside.first().map(|at| {
            let such = if self.beside.len() == 1 { "" } else { "such as " };
            format!(
                "The change is in contracts where no function, variable or type stands, {such}at {at}: whom it meets is not known."
            )
        });
        let moves =
            |hunk: &Hunk<'_>| hunk.added.iter().any(|line| line.starts_with(SUBMODULE));
        let has_contracts = self
            .index
            .files
            .iter()
            .flatten()
            .any(|file| file.is_solidity());
        let files = self.change.files.iter();
        let with = files.filter(|(file, hunks)| {
            contracts::is_setting(file) || hunks.parts.iter().any(moves)
        });
        let with: Vec<String> = with
            .filter(|_| has_contracts)
            .map(|(file, _)| format!("`{file}`"))
            .collect();
        let with = (!with.is_empty()).then(|| {
            let with = with.join(", ");
            format!("What the contracts are compiled with changes, whom that meets is not known: {with}.")
        });
        beside.into_iter().chain(with)
    }

    /// Why the index holds nothing of the changed `file`, where the change is in code.
    fn unread(&self, file: &str) -> Option<String> {
        let hunks = self.change.files.get(file)?;
        let read = self.index.files.as_ref()?;
        if file.is_solidity() {
            let lacks = !read.contains(file) && !self.index.test_files.hold(file);
            let changes = hunks.parts.iter().any(|hunk| hunk.changes_code(true));
            return (lacks && changes)
                .then(|| format!("The contracts of `{file}` were not read."));
        }
        let outside = self.index.outside.as_ref()?;
        if !file.ends_with(".rs")
            || read.contains(file)
            || self.index.test_files.hold(file)
            || !hunks.parts.iter().any(|hunk| hunk.changes_code(false))
        {
            return None;
        }
        // A folder sorts before those in it, so the last that holds the file is its own package's.
        let mut folders = outside.iter().rev();
        let package = folders.find(|(folder, _)| Path::new(file).starts_with(folder));
        Some(match package {
            Some((_, package)) => format!(
                "The code of `{package}` was not read: it is no member of the workspace."
            ),
            None => format!(
                "The code of `{file}` was not read: it is in no crate that was compiled."
            ),
        })
    }

    /// Whether the compiler left the item out, so that who calls it is not known.
    pub(crate) fn is_off(&self, number: u32) -> bool {
        self.item(number).is_some_and(|item| item.off)
    }

    /// Whether the change adds the item.
    pub(crate) fn is_new(&self, number: u32) -> bool {
        self.new.contains(&number)
    }

    /// Where the item stands.
    pub(crate) fn place(&self, number: u32) -> Place {
        let place = self.item(number).map(|item| item.at.clone());
        place.unwrap_or_else(|| Place {
            file: String::new(),
            line: 0,
        })
    }

    /// The item's lines.
    pub(crate) fn body(&self, number: u32) -> Range<u32> {
        self.item(number)
            .map_or(0..0, |item| item.first..item.last + 1)
    }

    /// How many items there are; their numbers lie below it.
    pub(crate) fn count(&self) -> usize {
        self.index.items.len()
    }

    /// What the item is to a person or a program, and whether a test starts there.
    pub(crate) fn entry(&self, number: u32) -> Option<(Kind, &'i str, bool)> {
        let item = self.item(number)?;
        let (kind, name) = item.entry.as_ref()?;
        Some((*kind, name, item.tested))
    }

    /// Who names the item, tests left out.
    pub(crate) fn callers(&self, number: u32) -> impl Iterator<Item = Names> {
        self.all_callers(number)
            .filter(|names| self.item(names.by).is_some_and(|by| !by.test))
    }

    /// Who names the item, tests too.
    pub(crate) fn all_callers(&self, number: u32) -> impl Iterator<Item = Names> {
        let calls = self.item(number).map_or(&[][..], |item| &item.callers);
        calls.iter().map(|call| Names {
            by: call.by,
            line: call.line,
            how: call.how,
        })
    }

    /// Whether the item is a test, or serves tests alone.
    pub(crate) fn is_test(&self, number: u32) -> bool {
        self.item(number).is_some_and(|item| item.test)
    }
}

impl Graph<'_> {
    /// What the changed functions name and the change leaves as it is, each with its number, tests left out.
    pub(crate) fn named(&self) -> impl Iterator<Item = (u32, Named)> {
        let by_changed = |call: &&Call| self.starts.contains(&call.by);
        let is_added = |call: &Call| {
            self.item(call.by)
                .is_some_and(|by| self.change.adds(&by.at.file, call.line))
        };
        let others = (0..)
            .zip(&self.index.items)
            .filter(|(number, item)| !item.test && !self.starts.contains(number));
        others.filter_map(move |(number, item)| {
            let mut calls = item.callers.iter().filter(by_changed).peekable();
            calls.peek()?;
            Some((number, self.as_named(number, item, calls.any(is_added))))
        })
    }

    fn as_named(&self, number: u32, item: &Item, added: bool) -> Named {
        Named {
            name: item.name.clone(),
            at: item.at.clone(),
            body: self.body(number),
            added,
            is_type: item.what == What::Type,
            is_value: item.what == What::Value,
        }
    }

    /// The types that each item names, by its number: those of tests and those that the change alters left out.
    pub(crate) fn types_by(&self) -> HashMap<u32, BTreeSet<u32>> {
        let mut by: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        for (number, item) in (0..).zip(&self.index.items) {
            if item.what == What::Type && !item.test && !self.starts.contains(&number) {
                for call in &item.callers {
                    by.entry(call.by).or_default().insert(number);
                }
            }
        }
        by
    }

    /// The items of each changed file, by line.
    fn by_file(&self) -> BTreeMap<&str, Vec<(u32, &Item)>> {
        let mut files: BTreeMap<&str, Vec<(u32, &Item)>> = BTreeMap::new();
        for (number, item) in (0..).zip(&self.index.items) {
            let file = item.at.file.as_str();
            if self.change.files.contains_key(file) {
                files.entry(file).or_default().push((number, item));
            }
        }
        for items in files.values_mut() {
            items.sort_by_key(|(_, item)| (item.first, Reverse(item.last)));
        }
        files
    }

    /// What comes before the first item of each changed file, and what the file holds beside the changed names, tests left out.
    pub(crate) fn outline(&self) -> (Vec<Named>, Vec<Named>) {
        let files = self.by_file();
        let heads = files.iter().filter_map(|(file, items)| {
            let (_, item) = items.first().filter(|(_, item)| item.first > 1)?;
            Some(Named {
                name: "the head of the file".to_owned(),
                at: Place {
                    file: (*file).to_owned(),
                    line: 1,
                },
                body: 1..item.first,
                added: false,
                is_type: false,
                is_value: false,
            })
        });
        let others = files.values().flatten();
        let others =
            others.filter(|(number, item)| !item.test && !self.is_start(*number));
        let others = others.map(|(number, item)| self.as_named(*number, item, false));
        (heads.collect(), others.collect())
    }

    /// The item as something that lines beside the change name.
    pub(crate) fn beside(&self, number: u32) -> Option<Named> {
        Some(self.as_named(number, self.item(number)?, false))
    }

    /// Whether the change alters or adds it.
    pub(crate) fn is_start(&self, number: u32) -> bool {
        self.starts.contains(&number)
    }

    /// What it is; a function where nobody knows it.
    pub(crate) fn what(&self, number: u32) -> What {
        self.item(number).map_or(What::Function, |item| item.what)
    }
}

/// What git writes in the place of a submodule's text.
const SUBMODULE: &str = "Subproject commit ";

/// Whether a comment in `file` may go over several lines, each with a star, and what it imports stands in lines of its own.
fn has_blocks(file: &str) -> bool {
    script::is_script(file) || file.is_solidity()
}

impl Index {
    /// Whether it holds the contracts in `file`.
    fn reads_contracts(&self, file: &str) -> bool {
        let read = self.files.as_ref();
        file.is_solidity() && read.is_some_and(|read| read.contains(file))
    }

    /// Those of `among` that a trait declares and nobody calls by it, while who calls an implementation is known: that one
    /// tells the ways, and the declaration would stand there as called by nobody.
    fn called_as_implemented(&self, among: &BTreeSet<u32>) -> BTreeSet<u32> {
        let uncalled = |number: &u32| {
            let item = self.items.get(*number as usize);
            item.is_some_and(|item| item.callers.is_empty() && item.entry.is_none())
        };
        let by_trait = |call: &&Call| call.how == How::Trait;
        let called = self
            .items
            .iter()
            .filter(|item| !item.callers.iter().all(|call| by_trait(&call)));
        called
            .flat_map(|item| item.callers.iter().filter(by_trait))
            .map(|call| call.by)
            .filter(|by| among.contains(by) && uncalled(by))
            .collect()
    }
}

/// The items of a changed file.
struct Standing<'g, 'i> {
    items: &'g [(u32, &'i Item)],
    /// Whether its comments go over several lines, each with a star, and it names what it imports in lines of their own.
    has_blocks: bool,
}

impl Standing<'_, '_> {
    /// What `hunk` changes outside tests: the innermost items on each new line of code, and the one that goes on after the
    /// lines that it takes out.
    fn changed(&self, hunk: &Hunk<'_>) -> BTreeSet<u32> {
        if !hunk.changes_code(self.has_blocks) {
            return BTreeSet::new();
        }
        let is_code = |text: &str| self.is_code(text);
        let new = hunk.new.clone().zip(&hunk.added);
        let new = new.filter(|(_, text)| is_code(text));
        let mut changed: BTreeSet<u32> =
            new.flat_map(|(line, _)| self.innermost(line)).collect();
        if !hunk.removed.iter().any(|text| is_code(text)) {
            return changed;
        }
        let around = [hunk.new.start.saturating_sub(1), hunk.new.end]
            .map(|line| self.innermost(line));
        let [above, below] = around;
        if changed.is_empty() && above == below {
            changed.extend(above);
        } else if changed.is_empty() && hunk.bares() {
            // Attributes stand above their item, which begins right after them.
            changed.extend(below);
        } else if !hunk.new.is_empty() {
            changed.extend(self.innermost(hunk.new.start));
        }
        changed
    }

    /// Whether `text`, a line, is more than signs and a comment.
    fn is_code(&self, text: &str) -> bool {
        let text = text.trim();
        !runs_nothing(text, self.has_blocks)
            && text.contains(|c: char| !"{}()[];,".contains(c))
    }

    /// The first line of code of `hunk` that no item holds, a test's neither.
    fn beside(&self, hunk: &Hunk<'_>) -> Option<u32> {
        let holds = |line: u32| {
            let mut items = self.items.iter();
            items.any(|(_, item)| (item.first..=item.last).contains(&line))
        };
        let mut new = hunk.new.clone().zip(&hunk.added);
        let new = new.find(|(line, text)| self.is_code(text) && !holds(*line));
        // Lines that only go leave none of theirs: what goes on around them held them, or nothing did.
        let gone = || {
            let start = hunk.new.start;
            let goes =
                hunk.new.is_empty() && hunk.removed.iter().any(|text| self.is_code(text));
            (goes && !holds(start.saturating_sub(1)) && !holds(start)).then_some(start)
        };
        new.map(|(line, _)| line).or_else(gone)
    }

    /// The innermost items that hold `line`, several where a macro makes them of the same lines; none where a test does.
    fn innermost(&self, line: u32) -> Vec<u32> {
        let lines = |item: &Item| (item.first, Reverse(item.last));
        let holds = self.items.iter();
        let holds = holds.filter(|(_, item)| (item.first..=item.last).contains(&line));
        let most = holds.clone().map(|(_, item)| lines(item)).max();
        let innermost: Vec<_> = holds
            .filter(|(_, item)| Some(lines(item)) == most)
            .collect();
        // A script is an item too, on the same lines as a function that fills it.
        let is_around = |outer: &Item| {
            innermost.iter().any(|(_, item)| {
                let below = item.name.strip_prefix(&outer.name);
                below.is_some_and(|below| below.starts_with("::"))
            })
        };
        let own = innermost
            .iter()
            .filter(|(_, item)| !item.test && !is_around(item));
        own.map(|(number, _)| *number).collect()
    }
}

impl Change<'_> {
    /// Whether all lines of `item` are new ones.
    fn holds(&self, item: &Item) -> bool {
        let hunks = self.files.get(item.at.file.as_str());
        hunks.is_some_and(|hunks| {
            let mut hunks = hunks.parts.iter();
            hunks.any(|hunk| hunk.new.start <= item.at.line && item.last < hunk.new.end)
        })
    }
}
