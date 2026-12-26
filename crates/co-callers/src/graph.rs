//! The index joined with what a change does to it.

use crate::added::{Added, crate_folder, defines};
use crate::change::{Change, Hunk, runs_nothing};
use crate::doors::is_called_there;
use crate::index::{How, Index, Item};
use crate::script;
use crate::testcode::TestCode;
use crate::texts::Texts;
use crate::{Kind, Place};
use co_core::Sha;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// The code at the head of a change: the items of the index by their numbers, then those that the change adds.
pub(crate) struct Graph<'i> {
    index: &'i Index,
    change: &'i Change<'i>,
    /// All that is another way at the head than the index has it, by whomever.
    moves: &'i Change<'i>,
    texts: &'i Texts,
    /// The same by their lines.
    lines: HashMap<&'i str, Vec<&'i str>>,
    added: Vec<Added>,
    /// The changed items of the index, each with where it stands at the head.
    changed: BTreeMap<u32, Place>,
    /// What serves tests alone at the head.
    tests: TestCode<'i>,
    /// Who names an item on a new line.
    calls: HashMap<u32, Vec<Names>>,
}

/// Who names an item, with the line at the head.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Names {
    pub(crate) by: u32,
    pub(crate) line: u32,
    pub(crate) how: How,
}

/// Who names an item.
#[derive(Debug, Default)]
pub(crate) struct Callers {
    pub(crate) names: Vec<Names>,
    /// Who named it when the index was made, and another change than this one took that away.
    pub(crate) gone: Vec<u32>,
}

/// The items of the index in each file that a change touches.
type Touched<'i> = BTreeMap<&'i str, Vec<(u32, &'i Item)>>;

impl<'i> Graph<'i> {
    /// `index` after `change` to the commit `head`, where the changed files have the `texts`. `moves` is all that differs
    /// between the index's commit and the head.
    pub(crate) fn of(
        index: &'i Index,
        (change, moves): (&'i Change<'i>, &'i Change<'i>),
        texts: &'i Texts,
        head: &Sha,
    ) -> Graph<'i> {
        let mut touched = Touched::new();
        for (number, item) in (0..).zip(&index.items) {
            if change.files.contains_key(item.at.file.as_str()) {
                touched.entry(&item.at.file).or_default().push((number, item));
            }
        }
        let mut graph = Graph {
            index,
            change,
            moves,
            texts,
            lines: texts
                .iter()
                .map(|(file, text)| (file.as_str(), text.lines().collect()))
                .collect(),
            tests: TestCode::of(texts).with(&index.test_modules),
            added: Vec::new(),
            changed: BTreeMap::new(),
            calls: HashMap::new(),
        };
        graph.find_changed(&touched);
        // An index of the head knows them.
        if index.commit != *head {
            graph.join_new_lines(&touched);
        }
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

    /// What is missing from the index.
    pub(crate) fn gaps(&self) -> &'i [String] {
        &self.index.gaps
    }

    /// Whether the compiler left the item out, so that who calls it is not known.
    pub(crate) fn is_off(&self, number: u32) -> bool {
        self.item(number).is_some_and(|item| item.off)
    }

    /// Whether the change adds the item: all its lines are new ones.
    pub(crate) fn is_new(&self, number: u32) -> bool {
        let (place, body) = (self.place(number), self.body(number));
        let hunks = self.change.files.get(place.file.as_str());
        self.added(number).is_some()
            || hunks.is_some_and(|hunks| {
                let whole = |hunk: &Hunk<'_>| hunk.new.start <= place.line && body.end <= hunk.new.end;
                let was = |hunk: &Hunk<'_>| {
                    hunk.removed
                        .iter()
                        .any(|line| defines(&place.file, line) == Some(own(self.name(number))))
                };
                hunks.parts.iter().any(|hunk| whole(hunk) && !was(hunk))
            })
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

    /// The item's lines at the head: as its text there has them where its file changes, since a new item beside it may
    /// share its closing line in git's eyes.
    pub(crate) fn body(&self, number: u32) -> Range<u32> {
        match (self.item(number), self.added(number)) {
            (Some(item), _) => {
                let at = self.place(number);
                let lines = self.lines.get(at.file.as_str());
                if let Some(read) = lines.and_then(|lines| Added::read(&at.file, lines, at.line)) {
                    return read.first..read.last + 1;
                }
                let line = |line| self.line(&item.at.file, line);
                line(item.first)..line(item.last) + 1
            }
            (None, Some(added)) => added.first..added.last + 1,
            (None, None) => 0..0,
        }
    }

    /// Where the line `line` of `file` in the index stands at the head.
    fn line(&self, file: &str, line: u32) -> u32 {
        self.moves.files.get(file).map_or(line, |hunks| hunks.moved(line))
    }

    /// What the item is to a person or a program, and whether a test starts there.
    pub(crate) fn entry(&self, number: u32) -> Option<(Kind, &str, bool)> {
        if let Some(item) = self.item(number) {
            let (kind, name) = item.entry.as_ref()?;
            return Some((*kind, name, item.tested));
        }
        let added = self.added(number)?;
        let Some((of, implements)) = added.of.as_ref().zip(added.implements.as_ref()) else {
            let is_used = self.calls.contains_key(&number) || self.index.used.contains(crate_folder(&added.at.file));
            let is_test = self.tests.holds(&added.at.file, added.at.line);
            return (added.is_offered && !is_used && !is_test).then_some((Kind::Public, &added.name, false));
        };
        let Some((_, kind)) = self.index.traits.iter().find(|(name, _)| name == implements) else {
            let known = (0..self.known()).filter_map(|number| self.item(number));
            let types = known.filter(|item| item.is_type).map(|item| item.name.as_str());
            let mut types = types.chain(
                self.added
                    .iter()
                    .filter(|added| added.is_type)
                    .map(|added| added.name.as_str()),
            );
            let there = is_called_there(implements) && !self.calls.contains_key(&number);
            return (there && !types.any(|name| own(name) == implements)).then_some((
                Kind::Handler,
                &added.name,
                false,
            ));
        };
        let tested = self
            .texts
            .iter()
            .any(|(file, text)| self.tests.is_file(file) && text.holds(of));
        Some((*kind, of, tested))
    }

    /// Who names the item at the head, tests left out.
    pub(crate) fn callers(&self, number: u32) -> Callers {
        let mut callers = Callers::default();
        if let Some(item) = self.item(number) {
            for call in &item.callers {
                let Some(by) = self.item(call.by).filter(|by| !by.test) else {
                    continue;
                };
                match self.call_line(item, call.line, &by.at.file) {
                    Some(line) => callers.names.push(Names {
                        by: call.by,
                        line,
                        how: call.how,
                    }),
                    None if self.takes_out(&by.at.file, call.line) => {}
                    None => callers.gone.push(call.by),
                }
            }
        }
        // After those that the index is sure of: a caller named twice counts by the first.
        callers.names.extend(self.calls.get(&number).into_iter().flatten());
        let Callers { names, gone } = &mut callers;
        gone.retain(|by| !names.iter().any(|name| name.by == *by));
        callers
    }

    /// Where the call of `item` on the line `line` of `file` stands at the head; none where it is gone. A line that never
    /// named it, as `.into()` names no `from`, says nothing of that.
    fn call_line(&self, item: &Item, line: u32, file: &str) -> Option<u32> {
        let Some(hunks) = self.moves.files.get(file) else {
            return Some(line);
        };
        if hunks.gone {
            return None;
        }
        let moved = hunks.moved(line);
        let Some(hunk) = hunks.parts.iter().find(|hunk| hunk.old.contains(&line)) else {
            return Some(moved);
        };
        let name = own(&item.name);
        let was = hunk.removed.get((line - hunk.old.start) as usize);
        if !was.is_some_and(|text| text.holds(name)) {
            return Some(moved);
        }
        let named = (hunk.new.start..).zip(&hunk.added);
        let named = named.filter(|(_, text)| text.holds(name)).map(|(line, _)| line);
        named.min_by_key(|line| line.abs_diff(moved))
    }

    /// Whether the change itself takes out the line `line` of `file`.
    fn takes_out(&self, file: &str, line: u32) -> bool {
        if self.change.gone.contains(file) {
            return true;
        }
        let hunks = self.change.files.get(file);
        let hunk = hunks.and_then(|hunks| hunks.parts.iter().find(|hunk| hunk.old.contains(&line)));
        // Of another change's lines it holds no text.
        hunk.is_some_and(|hunk| !hunk.removed.is_empty())
    }

    /// Finds the items that the change changes, and reads the ones it adds. One that goes in one place and comes in
    /// another has moved.
    fn find_changed(&mut self, touched: &Touched<'i>) {
        let mut gone: HashMap<&str, u32> = HashMap::new();
        // Those whose first line goes though the rest stays, as when another function takes over what they held.
        let mut beheaded: Vec<(&str, u32)> = Vec::new();
        let mut new: Vec<(&str, &str, u32)> = Vec::new();
        for (file, hunks) in &self.change.files {
            let items = touched.get(file).map_or(&[][..], Vec::as_slice);
            for hunk in hunks
                .parts
                .iter()
                .filter(|hunk| hunk.changes_code(script::is_script(file)))
            {
                let mut here: BTreeSet<&str> = BTreeSet::new();
                for (number, item) in hunk.innermost(items) {
                    let own = own(&item.name);
                    let defined = |lines: &[&str]| lines.iter().any(|line| defines(file, line) == Some(own));
                    // One that a macro makes has no definition: it stays where the macro's call still names it.
                    let made = || !defined(&hunk.removed) && hunk.added.iter().any(|line| line.holds(own));
                    let stays = || defined(&hunk.added) || made();
                    if item.test {
                        continue;
                    }
                    if hunk.takes(item.at.line, item.last) && !stays() {
                        gone.insert(own, number);
                        continue;
                    }
                    if hunk.old.contains(&item.at.line) && !stays() {
                        beheaded.push((file, number));
                    }
                    here.insert(own);
                    let line = hunks.moved(item.at.line);
                    let file = (*file).to_owned();
                    self.changed.entry(number).or_insert(Place { file, line });
                }
                let begin = (hunk.new.start..).zip(&hunk.added);
                let begin = begin.filter_map(|(line, text)| Some((*file, defines(file, text)?, line)));
                new.extend(begin.filter(|(_, name, line)| !here.contains(name) && !hunk.others.contains(line)));
            }
        }
        for (file, name, line) in new {
            if self.tests.holds(file, line) {
                continue;
            }
            if let Some(number) = gone.get(name) {
                let file = file.to_owned();
                self.changed.entry(*number).or_insert(Place { file, line });
            } else if let Some(added) = self.lines.get(file).and_then(|lines| Added::read(file, lines, line)) {
                let same = |(old, number): &(&str, u32)| *old == file && self.name(*number) == added.name;
                match beheaded.iter().position(same) {
                    Some(at) => {
                        let (_, number) = beheaded.swap_remove(at);
                        self.changed.insert(number, added.at);
                    }
                    None => self.added.push(added),
                }
            }
        }
    }

    /// Finds who names an item on a new line: one that stays as it is too, since what changed may lie below it.
    fn join_new_lines(&mut self, touched: &Touched<'i>) {
        let new = self.change.files.values().flat_map(|hunks| &hunks.parts);
        let said: HashSet<&str> = new
            .flat_map(|hunk| &hunk.added)
            .flat_map(|text| text.words())
            .map(|(_, word)| word)
            .collect();
        let mut wanted: HashMap<&str, Vec<Meant<'_>>> = HashMap::new();
        let mut shared: HashSet<&str> = HashSet::new();
        let added = u32::try_from(self.added.len()).unwrap_or(u32::MAX);
        for number in 0..self.known().saturating_add(added) {
            let name = own(self.name(number));
            if !said.contains(name) {
                continue;
            }
            if self.item(number).is_some_and(|item| item.test) {
                shared.insert(name);
                continue;
            }
            let file = match (self.changed.get(&number), self.item(number), self.added(number)) {
                (Some(at), ..) | (None, Some(Item { at, .. }), _) | (None, None, Some(Added { at, .. })) => &at.file,
                (None, None, None) => continue,
            };
            wanted.entry(name).or_default().push(Meant {
                number,
                of: self.type_of(number),
                is_type: self.is_type(number),
                file,
                alone: true,
            });
        }
        for (name, meant) in &mut wanted {
            if meant.len() > 1 || shared.contains(name) {
                meant.iter_mut().for_each(|meant| meant.alone = false);
            }
        }
        let mut found = Vec::new();
        for (file, hunks) in self.change.files.iter().filter(|(file, _)| !self.tests.is_file(file)) {
            let items = touched.get(file).map_or(&[][..], Vec::as_slice);
            let is_script = script::is_script(file);
            let text = self.texts.get(*file).filter(|_| is_script);
            let imports = text.map(|text| script::imports(text)).unwrap_or_default();
            for hunk in &hunks.parts {
                let code = (hunk.new.start..).zip(&hunk.added).filter(|(line, text)| {
                    !runs_nothing(text, is_script) && !self.tests.holds(file, *line) && !imports.contains(line)
                });
                for (line, text) in code {
                    let named: Vec<(&str, &Meant<'_>)> = text
                        .words()
                        .filter_map(|(at, word)| Some((text.get(..at)?, wanted.get(word)?)))
                        .filter(|(before, _)| !before.ends_with("fn ") && !before.ends_with("function "))
                        .flat_map(|(before, meant)| meant.iter().map(move |meant| (before, meant)))
                        .collect();
                    if named.is_empty() {
                        continue;
                    }
                    for by in self.around(file, line, hunk, items) {
                        let within = self.type_of(by);
                        found.extend(named.iter().filter_map(|(before, meant)| {
                            let how = meant.named_after(before, file, within)?;
                            (meant.number != by).then_some((meant.number, Names { by, line, how }))
                        }));
                    }
                }
            }
        }
        for (number, caller) in found {
            self.calls.entry(number).or_default().push(caller);
        }
    }

    fn is_type(&self, number: u32) -> bool {
        match self.added(number) {
            Some(added) => added.is_type,
            None => self.item(number).is_some_and(|item| item.is_type),
        }
    }

    /// The type that the item belongs to.
    fn type_of(&self, number: u32) -> Option<&str> {
        match self.added(number) {
            Some(added) => added.of.as_deref(),
            None => {
                let around = self.item(number)?.name.rsplit("::").nth(1)?;
                around.starts_with(char::is_uppercase).then_some(around)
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

/// An item that a word may mean.
struct Meant<'g> {
    number: u32,
    /// The type it belongs to.
    of: Option<&'g str>,
    /// Whether it is a type itself.
    is_type: bool,
    file: &'g str,
    /// Whether nothing else in the code has its name.
    alone: bool,
}

impl Meant<'_> {
    /// How its name after the text `before` means it, in `file` and there in code of the type `within`; none where that
    /// means another.
    fn named_after(&self, before: &str, file: &str, within: Option<&str>) -> Option<How> {
        let near = self.alone || self.file == file;
        if self.is_type {
            return near.then_some(How::Type);
        }
        let likely = near.then_some(How::Word);
        if let Some(path) = before.strip_suffix("::") {
            let owner = path.trim_end_matches('>').words().last().map_or("", |(_, word)| word);
            let owner = if owner == "Self" { within } else { Some(owner) };
            return match self.of {
                Some(_) => (owner == self.of).then_some(How::Named),
                None if owner.is_some_and(|owner| owner.starts_with(char::is_uppercase)) => None,
                None => likely,
            };
        }
        match (before.strip_suffix('.'), self.of) {
            (Some(on), Some(_))
                if on.words().last().is_some_and(|(_, word)| word == "self") && on.ends_with("self") =>
            {
                (within == self.of).then_some(How::Named)
            }
            (Some(_), Some(_)) => likely,
            (None, None) if self.file == file => Some(How::Named),
            (None, None) => likely,
            _ => None,
        }
    }
}

/// The last part of `name`.
fn own(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// A text by its words.
trait Words {
    /// The words, each with where it begins.
    fn words(&self) -> impl Iterator<Item = (usize, &str)>;

    /// Whether `name` is one of them.
    fn holds(&self, name: &str) -> bool {
        self.words().any(|(_, word)| word == name)
    }
}

impl Words for str {
    fn words(&self) -> impl Iterator<Item = (usize, &str)> {
        let mut end = 0;
        self.split(|c: char| !c.is_alphanumeric() && c != '_')
            .map(move |word| {
                let begin = end;
                end = begin + word.len();
                let after = self.get(end..).and_then(|rest| rest.chars().next());
                end += after.map_or(0, char::len_utf8);
                (begin, word)
            })
            .filter(|(_, word)| !word.is_empty())
    }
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
            // A script with one function has its lines.
            let below = || {
                inner
                    .name
                    .strip_prefix(&outer.name)
                    .is_some_and(|rest| rest.starts_with("::"))
            };
            let (outer, inner) = ((outer.first, outer.last), (inner.first, inner.last));
            outer.0 <= inner.0 && inner.1 <= outer.1 && (outer != inner || below())
        };
        let whole = |item: &Item| self.old.start >= item.first && self.old.end <= item.last + 1;
        let hidden = |item: &Item| met.iter().any(|(_, inner)| holds(item, inner) && whole(inner));
        met.iter().filter(|(_, item)| !hidden(item)).copied().collect()
    }
}
