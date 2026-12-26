//! The index joined with what a change does to it.

use crate::{
    Kind,
    Place,
    added::{
        Added,
        crate_folder,
        defines,
    },
    change::{
        Change,
        Hunk,
        runs_nothing,
    },
    contracts::{
        self,
        Outside,
    },
    doors::is_called_there,
    index::{
        How,
        Index,
        Item,
    },
    script,
    testcode::TestCode,
    texts::Texts,
};
use co_core::Sha;
use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    ops::Range,
    path::Path,
};

mod uncalled;

/// How the head of a change differs from what an index knows.
#[derive(Debug, Default)]
pub(crate) struct Differs<'d> {
    /// What the change does.
    pub(crate) change: Change<'d>,
    /// All that is another way than the index has it, by whomever.
    pub(crate) moves: Change<'d>,
    /// What the change does to its base, where that is a later commit than the index's: apart from what others did there.
    pub(crate) beside: Option<Change<'d>>,
}

/// The code at the head of a change: the items of the index by their numbers, then those that the change adds.
pub(crate) struct Graph<'i> {
    index: &'i Index,
    change: &'i Change<'i>,
    /// All that is another way at the head than the index has it, by whomever.
    moves: &'i Change<'i>,
    texts: &'i Texts,
    /// Whether the index is of the head itself.
    is_head: bool,
    /// The same by their lines.
    lines: BTreeMap<&'i str, Vec<&'i str>>,
    /// What the index does not hold: what the change adds, and what others added since the index was made.
    added: Vec<Added>,
    /// The changed files of which the index holds nothing.
    unknown: Vec<&'i str>,
    /// The numbers of those that the change adds.
    fresh: BTreeSet<u32>,
    /// The items of each file that differs, by their lines at the head.
    standing: HashMap<&'i str, Vec<(Range<u32>, u32)>>,
    /// Where the items stand at the head whose definition was found there.
    places: BTreeMap<u32, Place>,
    /// The functions of an `impl` of a trait that stand there, each with that trait.
    implements: Vec<(u32, String)>,
    /// All that the change changes or adds.
    starts: BTreeSet<u32>,
    /// What serves tests alone at the head.
    tests: TestCode<'i>,
    /// Who names an item on a new line.
    calls: HashMap<u32, Vec<Names>>,
    /// The lines of each item that was asked for: a wide change goes through the same few thousands of times.
    bodies: RefCell<HashMap<u32, Range<u32>>>,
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

/// The items of the index in each file that differs.
type Touched<'i> = BTreeMap<&'i str, Vec<(u32, &'i Item)>>;

impl<'i> Graph<'i> {
    /// `index` with what `differs` at the commit `head`, where those files have the `texts`.
    pub(crate) fn of(
        index: &'i Index,
        differs: &'i Differs<'i>,
        texts: &'i Texts,
        head: &Sha,
    ) -> Graph<'i> {
        let Differs {
            change,
            moves,
            beside,
        } = differs;
        let mut touched = Touched::new();
        for (number, item) in (0..).zip(&index.items) {
            let file = item.at.file.as_str();
            if change.files.contains_key(file) || moves.files.contains_key(file) {
                touched
                    .entry(&item.at.file)
                    .or_default()
                    .push((number, item));
            }
        }
        let mut graph = Graph {
            index,
            change,
            moves,
            texts,
            is_head: index.commit == *head,
            lines: texts
                .iter()
                .map(|(file, text)| (file.as_str(), text.lines().collect()))
                .collect(),
            tests: TestCode::of(texts).with(&index.test_modules),
            added: Vec::new(),
            unknown: change
                .files
                .keys()
                .copied()
                .filter(|file| !touched.contains_key(file))
                .collect(),
            fresh: BTreeSet::new(),
            standing: HashMap::new(),
            places: BTreeMap::new(),
            implements: Vec::new(),
            starts: BTreeSet::new(),
            calls: HashMap::new(),
            bodies: RefCell::default(),
        };
        let own = beside.as_ref().unwrap_or(change);
        graph.stand(&touched, own);
        graph.start(&touched, own);
        // An index of the head knows them.
        if !graph.is_head {
            graph.join_new_lines(&touched);
            graph.join_implementations();
        }
        graph
    }

    /// The numbers of all that the change changes or adds.
    pub(crate) fn starts(&self) -> impl Iterator<Item = u32> {
        self.starts.iter().copied()
    }

    /// Whether the index does not hold the item, so that its callers are those alone that a new line names.
    pub(crate) fn is_beyond(&self, number: u32) -> bool {
        self.added(number).is_some()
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

    /// What is missing from the index for this change, a sentence each.
    pub(crate) fn gaps(&self) -> Vec<String> {
        let files: BTreeSet<String> = self
            .unknown
            .iter()
            .filter_map(|file| self.unread(file))
            .collect();
        let own = self.index.gaps.iter().cloned().chain(files);
        own.chain(self.outside_functions()).collect()
    }

    /// What the change does to contracts that nothing is traced from.
    fn outside_functions(&self) -> Vec<String> {
        let items = &self.index.items;
        let is_contract = |item: &Item| contracts::is_contract(&item.at.file);
        if !items.iter().any(is_contract) {
            return Vec::new();
        }
        if !self.is_head {
            let mut files = self.change.files.keys();
            let read = files.any(|file| contracts::is_contract(file));
            return read
                .then(|| {
                    "The contracts were read before the change: what it adds to them is missing."
                        .to_owned()
                })
                .into_iter()
                .collect();
        }
        let holds = |file: &str, line| self.innermost(file, line).is_some();
        Outside::of(self.change, &self.lines, holds)
            .sentences()
            .collect()
    }

    /// Why the index holds nothing of the changed `file`, where the change is in code: one that is newer than the index
    /// is no gap in a crate that was read, and an index made without the compiler read every file.
    fn unread(&self, file: &str) -> Option<String> {
        let hunks = self.change.files.get(file)?;
        if !file.ends_with(".rs")
            || self.tests.is_file(file)
            || !hunks.parts.iter().any(|hunk| hunk.changes_code(false))
        {
            return None;
        }
        let outside = self.index.outside.as_ref()?;
        // A folder sorts before those in it, so the last that holds the file is its own package's.
        let mut folders = outside.iter().rev();
        if let Some((_, package)) =
            folders.find(|(folder, _)| Path::new(file).starts_with(folder))
        {
            return Some(format!(
                "The code of `{package}` was not read: it is no member of the workspace."
            ));
        }
        let lines = self.lines.get(file)?;
        let mut defined = (1..)
            .zip(lines)
            .filter(|(_, line)| defines(file, line).is_some());
        defined.find(|(line, _)| !self.tests.holds(file, *line))?;
        let new = matches!(hunks.parts.as_slice(), [all] if all.removed.is_empty() && all.added.len() == lines.len());
        (!new).then(|| {
            format!(
                "The code of `{file}` was not read: it is in no crate that was compiled."
            )
        })
    }

    /// Whether the compiler left the item out, so that who calls it is not known.
    pub(crate) fn is_off(&self, number: u32) -> bool {
        self.item(number).is_some_and(|item| item.off)
    }

    /// Whether the change adds the item: all its lines are new ones.
    pub(crate) fn is_new(&self, number: u32) -> bool {
        let (place, body) = (self.place(number), self.body(number));
        let hunks = self.change.files.get(place.file.as_str());
        self.fresh.contains(&number)
            || self.item(number).is_some()
                && hunks.is_some_and(|hunks| {
                    let whole = |hunk: &Hunk<'_>| {
                        hunk.new.start <= place.line && body.end <= hunk.new.end
                    };
                    let was = |hunk: &Hunk<'_>| {
                        hunk.removed.iter().any(|line| {
                            defines(&place.file, line) == Some(own(self.name(number)))
                        })
                    };
                    hunks.parts.iter().any(|hunk| whole(hunk) && !was(hunk))
                })
    }

    /// Where the item stands at the head.
    pub(crate) fn place(&self, number: u32) -> Place {
        if let Some(place) = self.places.get(&number) {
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
        let mut bodies = self.bodies.borrow_mut();
        let body = bodies
            .entry(number)
            .or_insert_with(|| self.read_body(number));
        body.clone()
    }

    fn read_body(&self, number: u32) -> Range<u32> {
        match (self.item(number), self.added(number)) {
            (Some(item), _) => {
                let at = self.place(number);
                let lines = self.lines.get(at.file.as_str());
                if let Some(read) =
                    lines.and_then(|lines| Added::read(&at.file, lines, at.line))
                {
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
        self.moves
            .files
            .get(file)
            .map_or(line, |hunks| hunks.moved(line))
    }

    /// How many items there are; their numbers lie below it.
    pub(crate) fn count(&self) -> usize {
        self.index.items.len() + self.added.len()
    }

    /// What the item is to a person or a program, and whether a test starts there.
    pub(crate) fn entry(&self, number: u32) -> Option<(Kind, &str, bool)> {
        if let Some(item) = self.item(number) {
            let (kind, name) = item.entry.as_ref()?;
            return Some((*kind, name, item.tested));
        }
        let added = self.added(number)?;
        let Some((of, implements)) = added.of.as_ref().zip(added.implements.as_ref())
        else {
            let is_used = self.calls.contains_key(&number)
                || self.index.used.contains(crate_folder(&added.at.file));
            let is_test = self.tests.holds(&added.at.file, added.at.line);
            return (added.is_offered && !is_used && !is_test).then_some((
                Kind::Public,
                &added.name,
                false,
            ));
        };
        let Some((_, kind)) = self
            .index
            .traits
            .iter()
            .find(|(name, _)| name == implements)
        else {
            let known = (0..self.known()).filter_map(|number| self.item(number));
            let types = known
                .filter(|item| item.is_type)
                .map(|item| item.name.as_str());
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
                // It is said by the trait's own function, wherever that stands.
                if call.how == How::Trait
                    && (self.places.contains_key(&call.by)
                        || !self.moves.files.contains_key(by.at.file.as_str()))
                {
                    let line = self.place(call.by).line;
                    callers.names.push(Names {
                        by: call.by,
                        line,
                        how: call.how,
                    });
                    continue;
                }
                match self.call_line(item, call.line, &by.at.file) {
                    // The call may have moved to another function with the lines around it.
                    Some(line) => {
                        let differs = self.moves.files.contains_key(by.at.file.as_str());
                        let holds =
                            differs.then(|| self.innermost(&by.at.file, line)).flatten();
                        callers.names.push(Names {
                            by: holds.unwrap_or(call.by),
                            line,
                            how: call.how,
                        });
                    }
                    None if self.takes_out(&by.at.file, call.line) => {}
                    None => callers.gone.push(call.by),
                }
            }
        }
        // After those that the index is sure of: a caller named twice counts by the first.
        callers
            .names
            .extend(self.calls.get(&number).into_iter().flatten());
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
        let named = named
            .filter(|(_, text)| text.holds(name))
            .map(|(line, _)| line);
        named.min_by_key(|line| line.abs_diff(moved))
    }

    /// Whether the change itself takes out the line `line` of `file`.
    fn takes_out(&self, file: &str, line: u32) -> bool {
        if self.change.gone.contains(file) {
            return true;
        }
        let hunks = self.change.files.get(file);
        let hunk = hunks
            .and_then(|hunks| hunks.parts.iter().find(|hunk| hunk.old.contains(&line)));
        // Of another change's lines it holds no text.
        hunk.is_some_and(|hunk| !hunk.removed.is_empty())
    }

    /// Finds where the items of the files that differ stand at the head, and reads what stands there that the index does
    /// not hold, on a new line of `own`, the change to its base, or of another change.
    fn stand(&mut self, touched: &Touched<'i>, own: &Change<'_>) {
        let mut files: Vec<(&'i str, Vec<Definition>)> = Vec::new();
        // Those that no definition of their file is.
        let mut lost: HashMap<(&str, Option<&str>), u32> = HashMap::new();
        for (file, items) in touched {
            if !self.lines.contains_key(file) {
                lost.extend(
                    items
                        .iter()
                        .filter(|(_, item)| !item.test)
                        .map(|(number, item)| (item.known_by(), *number)),
                );
            }
        }
        for file in self.texts.keys() {
            let mut definitions = self.definitions(file);
            let items = touched.get(file.as_str()).map_or(&[][..], Vec::as_slice);
            // Their compiler said where they stand at the head.
            if self.is_head && contracts::is_contract(file) {
                for (number, item) in items {
                    self.places.insert(*number, item.at.clone());
                    let lines = item.first..item.last + 1;
                    self.standing
                        .entry(file)
                        .or_default()
                        .push((lines, *number));
                }
                continue;
            }
            let items = items.iter().filter(|(_, item)| !item.test);
            let mut open: Vec<(u32, &Item, u32)> = items
                .map(|(number, item)| (*number, *item, self.line(file, item.at.line)))
                .collect();
            // The full name says more than the line, which says more where two have one name.
            let fits: [fn(&Added, &Item, u32) -> bool; 3] = [
                |read, item, line| read.name == item.name && read.at.line == line,
                |read, item, _| read.name == item.name,
                |read, item, line| {
                    read.known_by() == item.known_by() && read.at.line == line
                },
            ];
            for fits in fits {
                open.retain(|(number, item, line)| {
                    let free = definitions.iter_mut().filter(|one| one.of.is_none());
                    let nearest = free
                        .filter(|one| fits(&one.read, item, *line))
                        .min_by_key(|one| one.read.at.line.abs_diff(*line));
                    nearest.map(|one| one.of = Some(*number)).is_none()
                });
            }
            lost.extend(
                open.iter()
                    .map(|(number, item, _)| (item.known_by(), *number)),
            );
            files.push((file, definitions));
        }
        for (file, definitions) in files {
            let new: BTreeSet<u32> = self.new_lines(file).map(|(line, _)| line).collect();
            let own = own.files.get(file).map_or(&[][..], |hunks| &hunks.parts);
            let is_own = |line: u32| own.iter().any(|hunk| hunk.new.contains(&line));
            for Definition { read, of } in definitions {
                let line = read.at.line;
                let is_new = new.contains(&line) || is_own(line);
                let moved = lost.get(&read.known_by()).copied();
                let of = of
                    .or(moved
                        .filter(|number| is_new && !self.places.contains_key(number)));
                let lines = read.first..read.last + 1;
                let implements = read.implements.clone();
                let number = match of {
                    Some(number) => {
                        self.places.insert(number, read.at);
                        number
                    }
                    None if is_new => {
                        let number = self.known()
                            + u32::try_from(self.added.len()).unwrap_or(u32::MAX);
                        self.added.push(read);
                        if is_own(line) {
                            self.fresh.insert(number);
                        }
                        number
                    }
                    None => continue,
                };
                self.implements.extend(implements.map(|of| (number, of)));
                self.standing.entry(file).or_default().push((lines, number));
            }
        }
    }

    /// What is defined in `file` at the head outside tests.
    fn definitions(&self, file: &str) -> Vec<Definition> {
        let lines = self.lines.get(file).map_or(&[][..], Vec::as_slice);
        let defined = (1..)
            .zip(lines)
            .filter(|(_, text)| defines(file, text).is_some());
        defined
            .filter(|(line, _)| !self.tests.holds(file, *line))
            .filter_map(|(line, _)| Added::read(file, lines, line))
            .map(|read| Definition { read, of: None })
            .collect()
    }

    /// Finds what `own`, the change to its base, changes: the innermost item on each line of code, and of an item without a
    /// definition, as a macro makes one, what the index says of its lines.
    fn start(&mut self, touched: &Touched<'i>, own: &Change<'_>) {
        let mut starts = BTreeSet::new();
        for (file, hunks) in &own.files {
            let (is_script, imports) = (has_blocks(file), self.imports(file));
            let code = |line: &u32| {
                let text = self
                    .lines
                    .get(file)
                    .and_then(|lines| lines.get(line.checked_sub(1)? as usize));
                text.is_some_and(|text| text.is_code(is_script))
                    && !imports.contains(line)
                    && !self.tests.holds(file, *line)
            };
            for hunk in hunks
                .parts
                .iter()
                .filter(|hunk| hunk.changes_code(is_script))
            {
                let before = starts.len();
                starts.extend(
                    hunk.new
                        .clone()
                        .filter(code)
                        .filter_map(|line| self.innermost(file, line)),
                );
                // Lines are taken out of the item that goes on after them.
                let took = hunk.removed.iter().any(|text| text.is_code(is_script));
                let around = [hunk.new.start.saturating_sub(1), hunk.new.end]
                    .map(|line| self.innermost(file, line));
                let first = self
                    .innermost(file, hunk.new.start)
                    .filter(|_| !hunk.new.is_empty());
                match around {
                    [Some(one), Some(other)]
                        if took && one == other && starts.len() == before =>
                    {
                        starts.insert(one);
                    }
                    // Attributes stand above their item, which begins right after them.
                    [_, Some(below)] if hunk.bares(file) && starts.len() == before => {
                        starts.insert(below);
                    }
                    _ => starts.extend(first.filter(|_| took)),
                }
            }
        }
        for (file, hunks) in &self.change.files {
            let is_script = has_blocks(file);
            let items = touched.get(file).map_or(&[][..], Vec::as_slice);
            for hunk in hunks
                .parts
                .iter()
                .filter(|hunk| hunk.changes_code(is_script))
            {
                for (number, item) in hunk.innermost(items) {
                    // One that a macro makes has no definition: it stays where the macro's call still names it.
                    let defined = hunk
                        .removed
                        .iter()
                        .any(|line| defines(file, line) == Some(item.own()));
                    let named = hunk.added.iter().any(|line| line.holds(item.own()));
                    let goes = hunk.old.contains(&item.at.line) && (defined || !named);
                    if !item.test && !goes && !self.places.contains_key(&number) {
                        starts.insert(number);
                    }
                }
            }
        }
        self.starts = starts;
    }

    /// The lines of `file` at the head that bring names in, where it is a script.
    fn imports(&self, file: &str) -> BTreeSet<u32> {
        let text = self.texts.get(file).filter(|_| script::is_script(file));
        text.map(|text| script::imports(text)).unwrap_or_default()
    }

    /// The innermost item that holds the line `line` of `file` at the head.
    fn innermost(&self, file: &str, line: u32) -> Option<u32> {
        let standing = self.standing.get(file)?;
        let holds = standing.iter().filter(|(lines, _)| lines.contains(&line));
        holds
            .max_by_key(|(lines, _)| lines.start)
            .map(|(_, number)| *number)
    }

    /// The lines of `file` that the index has not read, by their numbers at the head.
    fn new_lines(&self, file: &str) -> impl Iterator<Item = (u32, &'i str)> {
        let lines = self.lines.get(file).map_or(&[][..], Vec::as_slice);
        let hunks = self
            .moves
            .files
            .get(file)
            .map_or(&[][..], |hunks| &hunks.parts);
        let new = hunks.iter().flat_map(|hunk| hunk.new.clone());
        let new: Vec<(u32, &'i str)> = new
            .filter_map(|line| Some((line, *lines.get(line.checked_sub(1)? as usize)?)))
            .collect();
        new.into_iter()
    }

    /// Those of them that may name an item for the program: no comment, no import and no line of a test.
    fn new_code(&self, file: &str) -> Vec<(u32, &'i str)> {
        let (is_script, imports) = (has_blocks(file), self.imports(file));
        let code = self.new_lines(file).filter(|(line, text)| {
            !runs_nothing(text, is_script)
                && !self.tests.holds(file, *line)
                && !imports.contains(line)
        });
        code.collect()
    }

    /// Finds who names an item on a new line: one that stays as it is too, since what changed may lie below it.
    fn join_new_lines(&mut self, touched: &Touched<'i>) {
        let new: Vec<(&'i str, Vec<(u32, &'i str)>)> = self
            .lines
            .keys()
            .filter(|file| !self.tests.is_file(file))
            .map(|file| (*file, self.new_code(file)))
            .collect();
        let lines = new.iter().flat_map(|(_, lines)| lines);
        let said: HashSet<&str> = lines
            .flat_map(|(_, text)| text.words())
            .map(|(_, word)| word)
            .collect();
        let mut wanted: HashMap<&str, Vec<Meant<'_>>> = HashMap::new();
        let added = u32::try_from(self.added.len()).unwrap_or(u32::MAX);
        for number in 0..self.known().saturating_add(added) {
            let name = self.name(number);
            // The program does not name what serves its tests alone.
            if !said.contains(own(name))
                || self.item(number).is_some_and(|item| item.test)
            {
                continue;
            }
            let file = match (
                self.places.get(&number),
                self.item(number),
                self.added(number),
            ) {
                (Some(at), ..)
                | (None, Some(Item { at, .. }), _)
                | (None, None, Some(Added { at, .. })) => &at.file,
                (None, None, None) => continue,
            };
            wanted.entry(own(name)).or_default().push(Meant {
                number,
                of: self.type_of(number),
                module: name.rsplit("::").nth(1),
                is_type: self.is_type(number),
                file,
            });
        }
        let mut found = Vec::new();
        for (file, lines) in &new {
            let whole = self.lines.get(file).into_iter().flatten();
            let said: HashSet<&str> = whole
                .flat_map(|text| text.words())
                .map(|(_, word)| word)
                .collect();
            let items = touched.get(file).map_or(&[][..], Vec::as_slice);
            for (line, text) in lines {
                let named: Vec<(&str, &Vec<Meant<'_>>)> = text
                    .words()
                    .filter_map(|(at, word)| Some((text.get(..at)?, wanted.get(word)?)))
                    .filter(|(before, _)| {
                        !before.ends_with("fn ") && !before.ends_with("function ")
                    })
                    .collect();
                if named.is_empty() {
                    continue;
                }
                for by in self.around(file, *line, items) {
                    let place = Within {
                        file,
                        said: &said,
                        of: self.type_of(by),
                    };
                    for (before, meant) in &named {
                        let means = place.means(before, meant).into_iter();
                        let names = |how| Names {
                            by,
                            line: *line,
                            how,
                        };
                        found.extend(
                            means
                                .filter(|(number, _)| *number != by)
                                .map(|(number, how)| (number, names(how))),
                        );
                    }
                }
            }
        }
        for (number, caller) in found {
            self.calls.entry(number).or_default().push(caller);
        }
    }

    /// Joins each function that implements one of a trait with that one: who calls it by the trait may mean this. An entry
    /// point is reached by itself.
    fn join_implementations(&mut self) {
        if self.implements.is_empty() {
            return;
        }
        let traits: HashSet<&str> =
            self.implements.iter().map(|(_, of)| of.as_str()).collect();
        let mut declared: HashMap<(&str, &str), Vec<u32>> = HashMap::new();
        for number in (0..self.known())
            .chain((self.known()..).zip(&self.added).map(|(number, _)| number))
        {
            if self.item(number).is_some_and(|item| item.test) {
                continue;
            }
            if let Some(of) = self.type_of(number).filter(|of| traits.contains(of)) {
                declared
                    .entry((of, own(self.name(number))))
                    .or_default()
                    .push(number);
            }
        }
        let mut found = Vec::new();
        for (number, of) in self
            .implements
            .iter()
            .filter(|(number, _)| self.entry(*number).is_none())
        {
            let (number, name) = (*number, own(self.name(*number)));
            for by in declared.get(&(of.as_str(), name)).into_iter().flatten() {
                let line = self.place(*by).line;
                found.push((
                    number,
                    Names {
                        by: *by,
                        line,
                        how: How::Trait,
                    },
                ));
            }
        }
        for (number, by_trait) in found {
            self.calls.entry(number).or_default().push(by_trait);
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

    /// What holds the new line `line` of `file`: the innermost item that stands there, else what a macro makes of the
    /// lines that it changes.
    fn around(&self, file: &str, line: u32, items: &[(u32, &Item)]) -> Vec<u32> {
        if let Some(number) = self.innermost(file, line) {
            return vec![number];
        }
        let standing = self.standing.get(file).map_or(&[][..], Vec::as_slice);
        let hunks = self
            .change
            .files
            .get(file)
            .map_or(&[][..], |hunks| &hunks.parts);
        let Some(hunk) = hunks.iter().find(|hunk| hunk.new.contains(&line)) else {
            return Vec::new();
        };
        let met = hunk.innermost(items).into_iter().map(|(number, _)| number);
        met.filter(|number| {
            self.starts.contains(number)
                && !standing.iter().any(|(_, known)| known == number)
        })
        .collect()
    }
}

/// What is defined at the head, with the item of the index that it is.
struct Definition {
    read: Added,
    of: Option<u32>,
}

impl Item {
    /// The last part of its name.
    fn own(&self) -> &str {
        own(&self.name)
    }

    /// Its own name and its type's, which it keeps in another file.
    fn known_by(&self) -> (&str, Option<&str>) {
        (
            self.own(),
            self.name
                .rsplit("::")
                .nth(1)
                .filter(|of| of.starts_with(char::is_uppercase)),
        )
    }
}

impl Added {
    /// As [`Item::known_by`].
    fn known_by(&self) -> (&str, Option<&str>) {
        let of = self
            .of
            .as_deref()
            .filter(|of| of.starts_with(char::is_uppercase));
        (own(&self.name), of)
    }
}

/// An item that a word may mean.
struct Meant<'g> {
    number: u32,
    /// The type it belongs to.
    of: Option<&'g str>,
    /// The last part of the path around it: its type or its module.
    module: Option<&'g str>,
    /// Whether it is a type itself.
    is_type: bool,
    file: &'g str,
}

/// How well an item fits a word that names it, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// The path before the word, or the word's own file, is the item's.
    Path,
    /// The word's file names the item's type or module.
    Near,
    /// The name alone.
    Name,
}

/// How many items a word may mean at once: one that more of them bear tells of none.
const ALIKE: usize = 4;

/// Where a new line stands.
struct Within<'g> {
    file: &'g str,
    /// The words of the file.
    said: &'g HashSet<&'g str>,
    /// The type whose code holds the line.
    of: Option<&'g str>,
}

impl Within<'_> {
    /// Those of `meant`, the items of one name, that this name after the text `before` means: the ones that fit best.
    fn means(&self, before: &str, meant: &[Meant<'_>]) -> Vec<(u32, How)> {
        let fits: Vec<(Fit, &Meant<'_>)> = meant
            .iter()
            .filter_map(|meant| Some((self.fit(before, meant)?, meant)))
            .collect();
        let Some(fit) = fits.iter().map(|(fit, _)| *fit).min() else {
            return Vec::new();
        };
        let best: Vec<&Meant<'_>> = fits
            .iter()
            .filter(|(other, _)| *other == fit)
            .map(|(_, meant)| *meant)
            .collect();
        // A bare word is often a variable, which has the name of a function by chance.
        let by_chance = fit == Fit::Name && best.iter().any(|meant| meant.of.is_none());
        if best.len() > ALIKE || best.len() > 1 && by_chance {
            return Vec::new();
        }
        let sure = fit == Fit::Path && best.len() == 1;
        let how = |meant: &Meant<'_>| match (meant.is_type, sure) {
            (true, _) => How::Type,
            (false, true) => How::Named,
            (false, false) => How::Word,
        };
        best.into_iter()
            .map(|meant| (meant.number, how(meant)))
            .collect()
    }

    /// How well `meant` fits its name after the text `before`; none where that means another.
    fn fit(&self, before: &str, meant: &Meant<'_>) -> Option<Fit> {
        let here = meant.file == self.file;
        let near = here
            || meant
                .module
                .is_some_and(|module| self.said.contains(module));
        let likely = Some(if near { Fit::Near } else { Fit::Name });
        if meant.is_type {
            return if here { Some(Fit::Path) } else { likely };
        }
        if let Some(path) = before.strip_suffix("::") {
            let owner = path
                .trim_end_matches('>')
                .words()
                .last()
                .map_or("", |(_, word)| word);
            let owner = if owner == "Self" {
                self.of
            } else {
                Some(owner)
            };
            return match meant.of {
                Some(_) => (owner == meant.of).then_some(Fit::Path),
                None if owner
                    .is_some_and(|owner| owner.starts_with(char::is_uppercase)) =>
                {
                    None
                }
                None if owner == meant.module => Some(Fit::Path),
                None => likely,
            };
        }
        match (before.strip_suffix('.'), meant.of) {
            (Some(on), Some(_))
                if on.words().last().is_some_and(|(_, word)| word == "self")
                    && on.ends_with("self") =>
            {
                (self.of == meant.of).then_some(Fit::Path)
            }
            (Some(_), Some(_)) => likely,
            (None, None) if here => Some(Fit::Path),
            (None, None) => likely,
            _ => None,
        }
    }
}

/// The last part of `name`, without what a function of a contract takes.
fn own(name: &str) -> &str {
    let own = name.rsplit("::").next().unwrap_or(name);
    own.split_once('(').map_or(own, |(own, _)| own)
}

/// Whether `file` is in a language whose comments go over several lines, with an `import` of its own.
fn has_blocks(file: &str) -> bool {
    script::is_script(file) || contracts::is_contract(file)
}

/// A text by its words.
trait Words {
    /// The words, each with where it begins.
    fn words(&self) -> impl Iterator<Item = (usize, &str)>;

    /// Whether `name` is one of them.
    fn holds(&self, name: &str) -> bool {
        self.words().any(|(_, word)| word == name)
    }

    /// Whether it says more than a comment or the end of a block.
    fn is_code(&self, is_script: bool) -> bool;
}

impl Words for str {
    fn is_code(&self, is_script: bool) -> bool {
        let text = self.trim();
        !runs_nothing(text, is_script) && text.contains(|c: char| !"{}()[];,".contains(c))
    }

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
        let whole =
            |item: &Item| self.old.start >= item.first && self.old.end <= item.last + 1;
        let hidden = |item: &Item| {
            met.iter()
                .any(|(_, inner)| holds(item, inner) && whole(inner))
        };
        met.iter()
            .filter(|(_, item)| !hidden(item))
            .copied()
            .collect()
    }
}
