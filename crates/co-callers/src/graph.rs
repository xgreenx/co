//! The code at the head of a change by the index of that commit: which items the change is in, and who names each.

use crate::{
    Kind,
    Place,
    change::{
        Change,
        Hunk,
        runs_nothing,
    },
    index::{
        Call,
        How,
        Index,
        Item,
    },
    script,
    testcode::TestCode,
};
use std::{
    cmp::Reverse,
    collections::{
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
    /// there is new. Where none is kept, one whose lines are all new is.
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
        for (file, hunks) in &change.files {
            let standing = Standing {
                items: touched.get(file).map_or(&[][..], Vec::as_slice),
                is_script: script::is_script(file),
            };
            let hunks = hunks.parts.iter();
            starts.extend(hunks.flat_map(|hunk| standing.changed(hunk)));
        }
        for declared in index.called_as_implemented(&starts) {
            starts.remove(&declared);
        }
        let stood: Option<HashSet<&str>> = before
            .map(|before| before.items.iter().map(|item| item.name.as_str()).collect());
        let is_new = |number: &u32| {
            let item = index.items.get(*number as usize);
            item.is_some_and(|item| match &stood {
                Some(stood) => !stood.contains(item.name.as_str()),
                None => change.holds(item),
            })
        };
        Graph {
            index,
            change,
            new: starts.iter().copied().filter(is_new).collect(),
            starts,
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
        self.index.gaps.iter().cloned().chain(files).collect()
    }

    /// Why the index holds nothing of the changed `file`, where the change is in code.
    fn unread(&self, file: &str) -> Option<String> {
        let hunks = self.change.files.get(file)?;
        let (read, outside) = (self.index.files.as_ref()?, self.index.outside.as_ref()?);
        if !file.ends_with(".rs")
            || read.contains(file)
            || TestCode::is_beside(file)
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
        let calls = self.item(number).map_or(&[][..], |item| &item.callers);
        let calls = calls
            .iter()
            .filter(|call| self.item(call.by).is_some_and(|by| !by.test));
        calls.map(|call| Names {
            by: call.by,
            line: call.line,
            how: call.how,
        })
    }
}

impl Index {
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
    is_script: bool,
}

impl Standing<'_, '_> {
    /// What `hunk` changes outside tests: the innermost items on each new line of code, and the one that goes on after the
    /// lines that it takes out.
    fn changed(&self, hunk: &Hunk<'_>) -> BTreeSet<u32> {
        if !hunk.changes_code(self.is_script) {
            return BTreeSet::new();
        }
        let is_code = |text: &str| {
            let text = text.trim();
            !runs_nothing(text, self.is_script)
                && text.contains(|c: char| !"{}()[];,".contains(c))
        };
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
