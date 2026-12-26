//! The index joined with what a change does to it.

use crate::added::{Added, defines};
use crate::change::{Change, Hunk, moved};
use crate::index::{How, Index, Item};
use crate::texts::Texts;
use crate::{Kind, Place};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The code at the head of a change: the items of the index by their numbers, then those that the change adds.
pub(crate) struct Graph<'i> {
    index: &'i Index,
    change: &'i Change<'i>,
    texts: &'i Texts,
    added: Vec<Added>,
    /// The changed items of the index, each with where it stands at the head.
    changed: BTreeMap<u32, Place>,
    /// Who names a changed or added item on a new line.
    calls: HashMap<u32, Vec<Caller>>,
}

/// Who names an item, with the line at the head.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Caller {
    pub(crate) by: u32,
    pub(crate) line: u32,
    pub(crate) how: How,
}

/// The items of the index in each file that a change touches.
type Touched<'i> = BTreeMap<&'i str, Vec<(u32, &'i Item)>>;

impl<'i> Graph<'i> {
    /// `index` after `change`, whose files have the `texts` at its head.
    pub(crate) fn of(index: &'i Index, change: &'i Change<'i>, texts: &'i Texts) -> Graph<'i> {
        let mut touched = Touched::new();
        for (number, item) in (0..).zip(&index.items) {
            if change.0.contains_key(item.at.file.as_str()) {
                touched.entry(&item.at.file).or_default().push((number, item));
            }
        }
        let mut graph = Graph {
            index,
            change,
            texts,
            added: Vec::new(),
            changed: BTreeMap::new(),
            calls: HashMap::new(),
        };
        graph.find_changed(&touched);
        graph.join_new_lines(&touched);
        graph
    }

    /// The numbers of all that the change changes or adds.
    pub(crate) fn starts(&self) -> impl Iterator<Item = u32> {
        self.changed
            .keys()
            .copied()
            .chain((self.known()..).zip(&self.added).map(|(number, _)| number))
    }

    /// How many items the index knows.
    fn known(&self) -> u32 {
        u32::try_from(self.index.items.len()).unwrap_or(u32::MAX)
    }

    fn item(&self, number: u32) -> Option<&'i Item> {
        self.index.items.get(number as usize)
    }

    fn added(&self, number: u32) -> Option<&Added> {
        self.added.get(number.checked_sub(self.known())? as usize)
    }

    pub(crate) fn name(&self, number: u32) -> &str {
        match self.item(number) {
            Some(item) => &item.name,
            None => self.added(number).map_or("", |added| &added.name),
        }
    }

    /// Where the item stands at the head.
    pub(crate) fn place(&self, number: u32) -> Place {
        if let Some(place) = self.changed.get(&number) {
            return place.clone();
        }
        match (self.item(number), self.added(number)) {
            (Some(item), _) => Place {
                file: item.at.file.clone(),
                line: self.line(&item.at.file, item.at.line),
            },
            (None, Some(added)) => added.at.clone(),
            (None, None) => Place {
                file: String::new(),
                line: 0,
            },
        }
    }

    /// Where the line `line` of `file` in the index stands at the head.
    fn line(&self, file: &str, line: u32) -> u32 {
        self.change.0.get(file).map_or(line, |hunks| moved(hunks, line))
    }

    /// What the item is to a person or a program, and whether a test starts there.
    pub(crate) fn entry(&self, number: u32) -> Option<(Kind, &str, bool)> {
        if let Some(item) = self.item(number) {
            let (kind, name) = item.entry.as_ref()?;
            return Some((*kind, name, item.tested));
        }
        let added = self.added(number)?;
        let (of, implements) = (added.of.as_ref()?, added.implements.as_ref()?);
        let (_, kind) = self.index.traits.iter().find(|(name, _)| name == implements)?;
        let tested = self
            .texts
            .iter()
            .any(|(file, text)| file.contains("tests/") && holds(text, of));
        Some((*kind, of, tested))
    }

    /// Who names the item at the head, tests left out.
    pub(crate) fn callers(&self, number: u32) -> Vec<Caller> {
        let mut callers = self.calls.get(&number).cloned().unwrap_or_default();
        if let Some(item) = self.item(number) {
            for call in &item.callers {
                let Some(by) = self.item(call.by).filter(|by| !by.test) else {
                    continue;
                };
                if !self.takes_out(item, call.line, by) {
                    callers.push(Caller {
                        by: call.by,
                        line: self.line(&by.at.file, call.line),
                        how: call.how,
                    });
                }
            }
        }
        callers
    }

    /// Whether the change takes out the line on which `by` names `item`, and names it nowhere in its place.
    fn takes_out(&self, item: &Item, line: u32, by: &Item) -> bool {
        let hunks = self.change.0.get(by.at.file.as_str());
        let hunk = hunks.into_iter().flatten().find(|hunk| hunk.old.contains(&line));
        hunk.is_some_and(|hunk| !hunk.removed.is_empty() && !hunk.added.iter().any(|text| holds(text, own(&item.name))))
    }

    /// Finds the items that the change changes, and reads the ones it adds. One that goes in one place and comes in
    /// another has moved.
    fn find_changed(&mut self, touched: &Touched<'i>) {
        let mut gone: HashMap<&str, u32> = HashMap::new();
        let mut new: Vec<(&str, &str, u32)> = Vec::new();
        for (file, hunks) in &self.change.0 {
            let items = touched.get(file).map_or(&[][..], Vec::as_slice);
            for hunk in hunks.iter().filter(|hunk| hunk.changes_code()) {
                let mut here: BTreeSet<&str> = BTreeSet::new();
                for (number, item) in hunk.innermost(items) {
                    let own = own(&item.name);
                    let stays = || hunk.added.iter().any(|line| defines(line) == Some(own));
                    if item.test {
                        continue;
                    }
                    if hunk.takes(item.at.line, item.last) && !stays() {
                        gone.insert(own, number);
                        continue;
                    }
                    here.insert(own);
                    let line = moved(hunks, item.at.line);
                    let file = (*file).to_owned();
                    self.changed.entry(number).or_insert(Place { file, line });
                }
                let begin = (hunk.new.start..).zip(&hunk.added);
                let begin = begin.filter_map(|(line, text)| Some((*file, defines(text)?, line)));
                new.extend(begin.filter(|(_, name, _)| !here.contains(name)));
            }
        }
        for (file, name, line) in new.into_iter().filter(|(file, ..)| !file.contains("tests/")) {
            if let Some(number) = gone.get(name) {
                let file = file.to_owned();
                self.changed.entry(*number).or_insert(Place { file, line });
            } else if let Some(text) = self.texts.get(file) {
                let lines: Vec<&str> = text.lines().collect();
                self.added.extend(Added::read(file, &lines, line));
            }
        }
    }

    /// Finds who names a changed or added item on a new line.
    fn join_new_lines(&mut self, touched: &Touched<'i>) {
        let mut wanted: HashMap<&str, Vec<(u32, Option<&str>)>> = HashMap::new();
        for number in self.starts() {
            let name = self.name(number);
            let of = match self.added(number) {
                Some(added) => added.of.as_deref(),
                None => name.rsplit("::").nth(1).filter(|of| of.starts_with(char::is_uppercase)),
            };
            wanted.entry(own(name)).or_default().push((number, of));
        }
        let mut found = Vec::new();
        for (file, hunks) in self.change.0.iter().filter(|(file, _)| !file.contains("tests/")) {
            let items = touched.get(file).map_or(&[][..], Vec::as_slice);
            for hunk in hunks {
                for (line, text) in (hunk.new.start..).zip(&hunk.added) {
                    if text.trim_start().starts_with("//") {
                        continue;
                    }
                    let named: Vec<(u32, How)> = words(text)
                        .filter_map(|(at, word)| Some((at, wanted.get(word)?)))
                        .flat_map(|(at, meant)| {
                            let before = text.get(..at).unwrap_or_default();
                            meant
                                .iter()
                                .filter_map(move |(number, of)| Some((*number, how(before, *of)?)))
                        })
                        .collect();
                    if named.is_empty() || defines(text).is_some_and(|own| wanted.contains_key(own) && named.len() == 1)
                    {
                        continue;
                    }
                    for by in self.around(file, line, hunk, items) {
                        found.extend(
                            named
                                .iter()
                                .map(|(number, how)| (*number, Caller { by, line, how: *how })),
                        );
                    }
                }
            }
        }
        for (number, caller) in found {
            if number != caller.by {
                self.calls.entry(number).or_default().push(caller);
            }
        }
    }

    /// What holds the new line `line` of `file`: the innermost item that the change adds there, else those it changes.
    fn around(&self, file: &str, line: u32, hunk: &Hunk<'_>, items: &[(u32, &Item)]) -> Vec<u32> {
        let added = (self.known()..)
            .zip(&self.added)
            .filter(|(_, added)| added.at.file == file && (added.at.line..=added.last).contains(&line));
        match added.max_by_key(|(_, added)| added.at.line) {
            Some((number, _)) => vec![number],
            None => hunk.innermost(items).into_iter().map(|(number, _)| number).collect(),
        }
    }
}

/// How a text that ends in `before` names what follows, where that is defined for the type `of`; none where it means
/// another type's.
fn how(before: &str, of: Option<&str>) -> Option<How> {
    if let Some(path) = before.strip_suffix("::") {
        let path = path.trim_end_matches('>');
        let owner = words(path).last().map_or("", |(_, word)| word);
        let types = owner.starts_with(char::is_uppercase);
        return match of {
            Some(of) if owner == of => Some(How::Named),
            Some(_) if owner == "Self" => Some(How::Word),
            None if !types => Some(How::Named),
            _ => None,
        };
    }
    match (before.ends_with('.'), of) {
        (true, Some(_)) => Some(How::Word),
        (false, None) => Some(How::Named),
        _ => None,
    }
}

/// The last part of `name`.
fn own(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// The words of `text`, each with where it begins.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let parts = text.split(|c: char| !c.is_alphanumeric() && c != '_');
    parts
        .filter(|word| !word.is_empty())
        .map(|word| (word.as_ptr() as usize - text.as_ptr() as usize, word))
}

/// Whether `text` holds the word `name`.
fn holds(text: &str, name: &str) -> bool {
    words(text).any(|(_, word)| word == name)
}

impl Hunk<'_> {
    /// The innermost of `items`, those of its file, that it changes.
    fn innermost<'i>(&self, items: &[(u32, &'i Item)]) -> Vec<(u32, &'i Item)> {
        let met: Vec<(u32, &Item)> = items
            .iter()
            .filter(|(_, item)| self.meets(item.first, item.last))
            .copied()
            .collect();
        let holds = |outer: &Item, inner: &Item| {
            let (outer, inner) = ((outer.first, outer.last), (inner.first, inner.last));
            outer.0 <= inner.0 && inner.1 <= outer.1 && outer != inner
        };
        let whole = |item: &Item| self.old.start >= item.first && self.old.end <= item.last + 1;
        let hidden = |item: &Item| met.iter().any(|(_, inner)| holds(item, inner) && whole(inner));
        met.iter().filter(|(_, item)| !hidden(item)).copied().collect()
    }
}
