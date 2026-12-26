//! What a change adds without a caller, and what it leaves behind without one.

use super::{
    Graph,
    Item,
    Words as _,
    own,
};
use crate::{
    Place,
    Uncalled,
    added::{
        Added,
        crate_folder,
    },
    change::runs_nothing,
    contracts,
    index::{
        How,
        Index,
    },
    script,
};
use co_core::{
    pattern,
    regex::Regex,
};
use std::{
    collections::{
        BTreeMap,
        HashMap,
        HashSet,
    },
    sync::LazyLock,
};

/// An attribute that says nothing of who calls its item. Any other may hand the item to a caller of its own, as
/// `#[no_mangle]` and `#[tokio::main]` do.
static PLAIN: LazyLock<Regex> = pattern!(
    r"^#\[(?:allow|cfg|cfg_attr|cold|deprecated|doc|expect|inline|instrument|must_use|track_caller|tracing::instrument)\b"
);
/// A feature that only tests switch on.
static TEST_FEATURE: LazyLock<Regex> =
    pattern!(r#"^#\[cfg\(.*feature = "[^"]*(?:test|fixture)[^"]*""#);

/// What stands before the name of an item where it is defined.
const DEFINES: [&str; 3] = ["fn ", "const ", "static "];

/// The index of a head, by where each item stands.
struct Settled<'i> {
    index: &'i Index,
    places: HashMap<&'i Place, u32>,
}

impl<'i> Settled<'i> {
    fn of(index: &'i Index) -> Settled<'i> {
        let places = (0..).zip(&index.items).map(|(at, item)| (&item.at, at));
        Settled {
            index,
            places: places.collect(),
        }
    }

    /// Whether something outside tests names the item that stands at `place`; none where the index has none there, or one
    /// that the compiler left out.
    fn is_called(&self, place: &Place) -> Option<bool> {
        let number = *self.places.get(place)?;
        let item = |number: u32| self.index.items.get(number as usize);
        let own = item(number).filter(|item| !item.off)?;
        Some(
            own.callers.iter().any(|call| {
                call.by != number && item(call.by).is_some_and(|by| !by.test)
            }),
        )
    }
}

impl Graph<'_> {
    /// The functions and constants that nothing outside tests names at the head: those that the change adds, and those
    /// whose last caller it takes out. `settled` is the index of the head: a new line may name another item by the same
    /// word, and only that one tells which. Without it such a line counts as a caller.
    pub(crate) fn uncalled(&self, settled: Option<&Index>) -> Vec<Uncalled> {
        let settled = settled.map(Settled::of);
        let (quoted, said) = (self.quoted(), self.said());
        let mut served = BTreeMap::new();
        let numbers = 0..self
            .known()
            .saturating_add(u32::try_from(self.added.len()).unwrap_or(u32::MAX));
        let mut uncalled: Vec<Uncalled> = numbers
            .filter_map(|number| {
                let added = self.starts.contains(&number) && self.is_new(number);
                let left = !added && self.lost(number);
                ((added || left)
                    && self.is_callable(number)
                    && !self.is_named(number, &quoted, &said, settled.as_ref())
                    && self.serves(number, &mut served))
                .then(|| Uncalled {
                    name: self.name(number).to_owned(),
                    at: self.place(number),
                    left,
                })
            })
            .collect();
        uncalled.sort_by(|one, other| one.at.cmp(&other.at));
        uncalled
    }

    /// Whether the change itself takes out a call of the item outside tests that the index knows, and the item stands at
    /// the head still.
    fn lost(&self, number: u32) -> bool {
        let Some(item) = self.item(number) else {
            return false;
        };
        let file = item.at.file.as_str();
        let stands = self.places.contains_key(&number)
            || !self.moves.files.contains_key(file) && !self.change.gone.contains(file);
        stands
            && item.callers.iter().any(|call| {
                let by = self.item(call.by).filter(|by| !by.test);
                by.is_some_and(|by| {
                    let file = &by.at.file;
                    call.how != How::Trait
                        && self.call_line(item, call.line, file).is_none()
                        && self.takes_out(file, call.line)
                })
            })
    }

    /// Whether somebody has to name the item for it to run: it is no type, no entry point, none of a trait's and serves
    /// no test, it has a name, and no attribute hands it to a caller.
    fn is_callable(&self, number: u32) -> bool {
        let is_outside = self
            .item(number)
            .is_some_and(|Item { test, off, .. }| *test || *off);
        let at = self.place(number);
        if is_outside
            || self.is_type(number)
            || self.entry(number).is_some()
            || ["main", "_"].contains(&own(self.name(number)))
            || script::is_script(&at.file)
            || contracts::is_contract(&at.file)
            || self.tests.holds(&at.file, at.line)
        {
            return false;
        }
        // Of a file that stays as it is the text is not read: the index named a caller there, which a trait's always has.
        let Some(lines) = self.lines.get(at.file.as_str()) else {
            return true;
        };
        let implements =
            Added::read(&at.file, lines, at.line).is_some_and(|read| read.is_of_trait());
        let first = self.body(number).start;
        let above = (1..)
            .zip(lines)
            .filter(|(line, _)| (first..at.line).contains(line));
        let mut attributes = above
            .map(|(_, text)| text.trim_start())
            .filter(|text| text.starts_with("#["));
        !implements
            && attributes.all(|text| PLAIN.is_match(text) && !TEST_FEATURE.is_match(text))
    }

    /// Whether another item names the item outside tests, or a text among the `quoted` ones, as that of
    /// `#[serde(default = "…")]` does. Without an index of the head each new line that `said` its name may mean it, however
    /// many items share that name.
    fn is_named(
        &self,
        number: u32,
        quoted: &HashSet<&str>,
        said: &HashMap<&str, Vec<(&str, u32)>>,
        settled: Option<&Settled<'_>>,
    ) -> bool {
        let called = settled.and_then(|settled| settled.is_called(&self.place(number)));
        let called = called.unwrap_or_else(|| {
            let (at, body) = (self.place(number), self.body(number));
            let lines = said.get(own(self.name(number)));
            let callers = self.callers(number).names;
            callers.iter().any(|names| names.by != number)
                || lines
                    .into_iter()
                    .flatten()
                    .any(|(file, line)| *file != at.file.as_str() || !body.contains(line))
        });
        called || quoted.contains(own(self.name(number)))
    }

    /// Where a new line of code says each word, but as the name of what it defines.
    fn said(&self) -> HashMap<&str, Vec<(&str, u32)>> {
        let mut said: HashMap<&str, Vec<(&str, u32)>> = HashMap::new();
        for file in self.lines.keys().filter(|file| !self.tests.is_file(file)) {
            for (line, text) in self.new_code(file) {
                for (at, word) in text.words() {
                    let before = text.get(..at).unwrap_or_default();
                    if !DEFINES.iter().any(|defines| before.ends_with(defines)) {
                        said.entry(word).or_default().push((file, line));
                    }
                }
            }
        }
        said
    }

    /// The words within the texts of the changed files, tests left out.
    fn quoted(&self) -> HashSet<&str> {
        let lines = self.lines.iter().flat_map(|(file, lines)| {
            let is_script = script::is_script(file);
            let code = (1..).zip(lines).filter(move |(line, text)| {
                text.contains('"')
                    && !runs_nothing(text, is_script)
                    && !self.tests.holds(file, *line)
            });
            code.map(|(_, text)| *text)
        });
        lines
            .flat_map(|text| text.split('"').skip(1).step_by(2))
            .flat_map(|said| said.words().map(|(_, word)| word))
            .collect()
    }

    /// Whether the item's crate serves the program: one that only tests name is a library of theirs, whose types may
    /// stand in for the program's by a trait. `served` keeps the answer of each crate.
    fn serves(&self, number: u32, served: &mut BTreeMap<String, bool>) -> bool {
        let at = self.place(number);
        let folder = crate_folder(&at.file);
        if let Some(known) = served.get(folder) {
            return *known;
        }
        let within = |item: &Item| crate_folder(&item.at.file) == folder;
        let mut own = self
            .index
            .items
            .iter()
            .filter(|item| within(item))
            .peekable();
        // Of a crate that the index does not know nobody tells who uses it.
        let serves = own.peek().is_some()
            && own.any(|item| {
                item.entry.is_some()
                    || item.callers.iter().any(|call| {
                        call.how == How::Named
                            && self
                                .item(call.by)
                                .is_some_and(|by| !by.test && !within(by))
                    })
            });
        served.insert(folder.to_owned(), serves);
        serves
    }
}
