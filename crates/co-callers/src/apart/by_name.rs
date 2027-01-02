//! Code by its name: what a word means in an index, and what stands around it.

use crate::{
    Asked,
    Changed,
    Namer,
    Place,
    Reaches,
    Step,
    apart::{
        change::{
            Change,
            Hunks,
        },
        graph::{
            Graph,
            Names,
        },
    },
    index::{
        Call,
        How,
        Index,
        Item,
        PartKind,
        TypePart,
        What,
    },
    script::is_script,
};
use co_core::{
    Done,
    RunError,
    Sha,
    TestPath as _,
};
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    fmt,
    ops::{
        Range,
        RangeInclusive,
    },
    path::Path,
};

/// The folders of a package that hold its code.
const PARTS: [&str; 4] = ["src", "tests", "examples", "benches"];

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
    /// Variants and fields, each with the type that holds it, by file and line.
    Parts(Vec<(Listed, TypePart)>),
    /// Nothing that the index holds.
    Nothing,
}

impl Meant {
    /// Whether it is code that has the name, and no file.
    pub fn is_item(&self) -> bool {
        matches!(self, Meant::One(..) | Meant::Several(_) | Meant::Parts(_))
    }
}

/// What stands nearest to a path that names nothing, where the index knows the type or the trait before its last name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nearest {
    /// That type or trait: the name may be a variant or a field of one whose parts the index does not tell.
    pub owner: Meant,
    /// What else has the last name.
    pub named: Meant,
}

/// The lines of a commit whose names the compiler told, as that commit has them. Of a script or a contract some calls are missing.
#[derive(Debug)]
pub struct CompiledLines<'i> {
    files: Option<&'i BTreeSet<String>>,
    /// The lines of the code that the compiler left out, by file.
    off: BTreeMap<&'i str, Vec<RangeInclusive<u32>>>,
}

impl CompiledLines<'_> {
    /// Whether `line` of `file` is one.
    pub fn holds(&self, file: &str, line: u32) -> bool {
        let mut off = self.off.get(file).into_iter().flatten();
        file.ends_with(".rs")
            && self.files.is_some_and(|read| read.contains(file))
            && !off.any(|lines| lines.contains(&line))
    }
}

/// Which parts of a type a name may mean as it is typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AsPart {
    /// None: it is defined there, is called behind a value, or begins a path.
    Nothing,
    /// A variant or a field, as of a bare name.
    Any,
    /// A variant that is made or taken apart, as `Kind::Hook {`.
    Variant,
    /// A field that is read, before a method of that name.
    Field,
}

impl AsPart {
    fn takes(self, kind: PartKind) -> bool {
        match self {
            AsPart::Nothing => false,
            AsPart::Any => true,
            AsPart::Variant => kind == PartKind::Variant,
            AsPart::Field => kind == PartKind::Field,
        }
    }
}

/// A name as somebody types it: bare, or as code writes it where it is defined, called or made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written<'w> {
    /// The name by its last parts.
    pub name: &'w str,
    /// What alone may have it there; none where the code around it does not say.
    what: Option<What>,
    /// Whether a value stands before it, so that it is a method.
    is_method: bool,
    as_part: AsPart,
}

impl<'w> Written<'w> {
    /// The words before a definition that say nothing of what it is. A `const` is one before a `fn`.
    const BEFORE: [&'static str; 6] =
        ["pub", "async", "unsafe", "default", "export", "abstract"];
    /// The words that begin a definition, each with what it defines.
    const DEFINES: [(&'static str, What); 14] = [
        ("fn", What::Function),
        ("function", What::Function),
        ("modifier", What::Function),
        ("struct", What::Type),
        ("enum", What::Type),
        ("union", What::Type),
        ("trait", What::Type),
        ("type", What::Type),
        ("class", What::Type),
        ("interface", What::Type),
        ("contract", What::Type),
        ("library", What::Type),
        ("const", What::Value),
        ("static", What::Value),
    ];

    /// What `word` names where it is a piece of code around one name; none where it is a bare name, or another text.
    pub fn of(word: &'w str) -> Option<Written<'w>> {
        let word = word.trim();
        Written::defined(word)
            .or_else(|| Written::used(word))
            .or_else(|| Written::read(word))
    }

    /// A field that is read, as `.lines` or `self.lines`. Before another dot the name of a file may stand.
    fn read(word: &'w str) -> Option<Written<'w>> {
        let (before, name) = word.rsplit_once('.')?;
        let is_value =
            before.is_empty() || before == "self" || before.starts_with("self.");
        let (name, behind) = Written::name_in(name).filter(|_| is_value)?;
        (behind.is_empty() && !name.contains("::")).then_some(Written {
            name,
            what: Some(What::Function),
            is_method: true,
            as_part: AsPart::Field,
        })
    }

    /// A definition such as `pub fn judge(` or `struct Question`.
    fn defined(mut word: &'w str) -> Option<Written<'w>> {
        loop {
            let (first, rest) = word.split_once(' ')?;
            let rest = rest.trim_start();
            let is_before = Written::BEFORE.contains(&first)
                || (first.starts_with("pub(") && first.ends_with(')'))
                || (first == "const" && rest.starts_with("fn "));
            if is_before {
                word = rest;
                continue;
            }
            let (_, what) = Written::DEFINES.iter().find(|(head, _)| *head == first)?;
            let (name, behind) = Written::name_in(rest)?;
            let behind = behind.trim_start();
            // A sentence goes on with a word.
            return (behind.is_empty()
                || behind.starts_with(['(', '<', '{', ':', '=', ';']))
            .then_some(Written {
                name,
                what: Some(*what),
                is_method: false,
                as_part: AsPart::Nothing,
            });
        }
    }

    /// A call such as `judge(` or `.judge(task`, a value that is made, as `Question {`, an arm, as `Kind::Push =>`, or the
    /// beginning of a path, as `Kind::`.
    fn used(word: &'w str) -> Option<Written<'w>> {
        let receiver = word.find('(').and_then(|end| word[..end].rfind('.'));
        let (before, path) = match receiver {
            Some(dot) => (Some(&word[..dot]), &word[dot + 1..]),
            None => (None, word),
        };
        let is_sign = |sign: char| sign.is_alphanumeric() || "_.:&* ()".contains(sign);
        if before.is_some_and(|before| !before.chars().all(is_sign)) {
            return None;
        }
        let (name, behind) = Written::name_in(path)?;
        let is_method = before.is_some();
        // What is handed over is no more of the question than names: another text may be meant.
        let is_call = behind.strip_prefix('(').is_some_and(|given| {
            let is_given =
                |sign: char| sign.is_alphanumeric() || "_.:&*, )".contains(sign);
            given.chars().all(is_given)
        });
        let (what, as_part) = match behind.trim() {
            _ if is_call && is_method => (Some(What::Function), AsPart::Nothing),
            "{" if !is_method => (Some(What::Type), AsPart::Variant),
            "::" if !is_method => (Some(What::Type), AsPart::Nothing),
            _ if is_call => (None, AsPart::Any),
            "=>" if !is_method => (None, AsPart::Any),
            _ => return None,
        };
        Some(Written {
            name,
            what,
            is_method,
            as_part,
        })
    }

    /// The name or path that `text` begins with, and what stands behind it.
    fn name_in(text: &'w str) -> Option<(&'w str, &'w str)> {
        let end =
            text.find(|sign: char| !(sign.is_alphanumeric() || "_:".contains(sign)));
        let name = text[..end.unwrap_or(text.len())].trim_end_matches(':');
        let is_name = name.starts_with(|sign: char| sign.is_alphabetic() || sign == '_')
            && name
                .split("::")
                .all(|part| !part.is_empty() && !part.contains(':'));
        is_name.then(|| (name, &text[name.len()..]))
    }

    /// Whether `item` may be meant.
    fn may_be(&self, item: &Item) -> bool {
        self.what.is_none_or(|what| item.what == what)
            && (!self.is_method || item.bare().contains("::"))
    }
}

/// What stands on some lines of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnLines {
    /// The innermost item of each line, from the first one down, but for those that stand in another of them.
    pub items: Vec<Listed>,
    /// The lines that are in no item.
    pub bare: Vec<Range<u32>>,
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
    /// The function of a trait that it stands for. Who calls that one may mean it, so they are among its callers and tests.
    pub declared: Vec<Listed>,
    /// Whether its code alone is asked for, so that nothing here tells who calls it.
    pub is_alone: bool,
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

impl Place {
    /// Whether `name` is that of the script in its file, whose top level is an item of the index.
    pub fn is_script_of(&self, name: &str) -> bool {
        is_script(&self.file) && self.file.split('/').eq(name.split("::"))
    }
}

impl Item {
    fn listed(&self, number: u32) -> Listed {
        Listed {
            number,
            name: self.name.clone(),
            at: self.at.clone(),
            what: self.what,
        }
    }

    /// Whether it has a line, which only an index laid on a folder takes away.
    fn is_there(&self) -> bool {
        self.at.line > 0
    }

    /// Whether the index knows its lines too widely or not at all: a script as a whole, whose lines are those of its file, and a
    /// constant there, whose line is that of its name alone. What holds a line there the text tells.
    fn is_loose(&self) -> bool {
        self.at.is_script_of(&self.name)
            || self.what == What::Value && is_script(&self.at.file)
    }

    /// Whether it has a line, in one of `files` where these are some.
    fn is_within(&self, files: Option<&BTreeSet<String>>) -> bool {
        self.is_there() && files.is_none_or(|files| files.contains(&self.at.file))
    }

    /// The innermost of `items` of one file on its `line`.
    fn innermost<'i>(items: &[(u32, &'i Item)], line: u32) -> Option<(u32, &'i Item)> {
        let holds = items.iter().copied();
        let holds = holds.filter(|(_, item)| (item.first..=item.last).contains(&line));
        // Of several on one line the one is meant whose name stands there.
        holds.max_by_key(|(_, item)| {
            (item.first, Reverse(item.last), item.at.line == line)
        })
    }

    /// Its name without what it takes, which stands there where a contract has several of one name.
    fn bare(&self) -> &str {
        let bare = self
            .name
            .strip_suffix(')')
            .and_then(|name| name.split_once('('));
        bare.map_or(&*self.name, |(bare, _)| bare)
    }

    /// Its name, and that without what it takes.
    fn names(&self) -> [&str; 2] {
        [&self.name, self.bare()]
    }

    /// Whether `name` is its whole name or the last parts of it.
    fn is_named(&self, name: &str) -> bool {
        let mut before = self
            .names()
            .into_iter()
            .filter_map(|own| own.strip_suffix(name));
        before.any(|before| before.is_empty() || before.ends_with("::"))
    }

    /// Whether `path` is its name as code writes it, which may begin with `crate` or the package.
    fn is_typed(&self, path: &str) -> bool {
        self.is_named(path)
            || path.split_once("::").is_some_and(|(of, below)| {
                (of == "crate" || self.is_of_package(of)) && self.is_named(below)
            })
    }

    /// Whether code writes the package that it stands in as `name`, by the package's folder.
    fn is_of_package(&self, name: &str) -> bool {
        let folders = self.at.file.split('/');
        let mut pairs = folders.clone().zip(folders.skip(1));
        pairs.any(|(folder, part)| {
            PARTS.contains(&part) && folder.replace('-', "_") == name.replace('-', "_")
        })
    }
}

impl Index {
    /// What `word` means in `files`, or in all where these are none: a file by its path or the end of that, a line of one as
    /// `<file>:<line>`, or a name by its last parts, which may begin with `crate` or with the folder of its package.
    pub fn meant(&self, word: &str, files: Option<&BTreeSet<String>>) -> Meant {
        let word = word.trim_start_matches("./");
        if word.is_empty() {
            return Meant::Nothing;
        }
        if let Some((file, line)) = word.rsplit_once(':')
            && let Ok(line) = line.parse()
        {
            return self.at_line((file, line), files);
        }
        let mut called = self.files_called(word, files);
        match (called.pop(), called.is_empty()) {
            (Some(file), true) => return Meant::File(file.to_owned(), self.held_by(file)),
            (Some(last), false) => {
                called.push(last);
                return Meant::Files(called.into_iter().map(str::to_owned).collect());
            }
            (None, _) => {}
        }
        let written = self.read_as(word, files);
        let word = written.map_or(word, |written| written.name);
        let is_meant = |item: &Item| {
            item.is_within(files) && written.is_none_or(|written| written.may_be(item))
        };
        let as_part = written.map_or(AsPart::Any, |written| written.as_part);
        if as_part == AsPart::Field {
            let fields = self.parts_called((word, as_part), files);
            if !fields.is_empty() {
                return Meant::Parts(fields);
            }
        }
        let named = self.named(word, is_meant);
        // A name in the index begins below its package.
        let below = word.split_once("::").filter(|_| named.is_empty());
        let (bare, named) = match below {
            Some((of, below)) => {
                let is_there = |item: &Item| {
                    is_meant(item) && (of == "crate" || item.is_of_package(of))
                };
                (below, self.named(below, is_there))
            }
            None => (word, named),
        };
        if named.is_empty() {
            let parts = self.parts_called((word, as_part), files);
            if !parts.is_empty() {
                return Meant::Parts(parts);
            }
        }
        let word = bare;
        let named = named.into_iter();
        let mut named: Vec<(usize, Listed)> = named
            .map(|(number, item)| {
                // A test's helper, or a program of the tests, may have the name of what it tests.
                let serves_tests = item.test || item.at.file.is_test();
                let rank = match (serves_tests, item.names().contains(&word)) {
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

    /// The variants and fields called `name` that are meant `as_part`, by that alone or behind their type's, in `files` where these
    /// are some.
    fn parts_called(
        &self,
        (name, as_part): (&str, AsPart),
        files: Option<&BTreeSet<String>>,
    ) -> Vec<(Listed, TypePart)> {
        let mut found = Vec::new();
        let items = (0..).zip(&self.items);
        for (number, item) in items.filter(|(_, item)| item.is_within(files)) {
            for part in item.parts.iter().flatten() {
                if part.line == 0 || !as_part.takes(part.kind) {
                    continue;
                }
                let is_meant = match name.strip_suffix(&*part.name) {
                    Some(of) => of
                        .strip_suffix("::")
                        .map_or(of.is_empty(), |of| item.is_typed(of)),
                    // By its last name alone.
                    None => {
                        let last = part.name.rsplit_once("::");
                        last.is_some_and(|(_, last)| last == name)
                    }
                };
                if is_meant {
                    found.push((item.listed(number), part.clone()));
                }
            }
        }
        found.sort_by(|(one, a), (other, b)| (&one.at, a.line).cmp(&(&other.at, b.line)));
        found
    }

    /// Whether it tells each variant and field of `item`, as its commit has them.
    pub fn tells_parts(&self, item: &Listed) -> bool {
        let own = self.items.get(item.number as usize);
        own.is_some_and(|own| own.parts.is_some())
    }

    /// `around` of a type, where those alone are told as its users whose code names its `part`: one for each line that does.
    pub fn around_part(&self, mut around: Around, part: &TypePart) -> Around {
        let users = part.users.iter().filter_map(|(number, line)| {
            let by = self.items.get(*number as usize)?;
            Some(Namer {
                step: Step {
                    name: by.name.clone(),
                    at: Place {
                        file: by.at.file.clone(),
                        line: *line,
                    },
                    body: by.first..by.last + 1,
                    unsure: false,
                },
                uses: vec![part.name.clone()],
                calls: vec![(*line, part.name.clone())],
            })
        });
        let mut users: Vec<Namer> = users.collect();
        users.sort_by(|one, other| one.step.at.cmp(&other.step.at));
        around.reaches.users = users;
        around
    }

    /// `word` as code around one name, where it is that in `files` and no name by itself: a function of a contract has what it
    /// takes in its name, which looks like a call.
    pub fn read_as<'w>(
        &self,
        word: &'w str,
        files: Option<&BTreeSet<String>>,
    ) -> Option<Written<'w>> {
        let is_whole = |item: &Item| item.name == word && item.is_within(files);
        let is_whole = word.contains('(') && self.items.iter().any(is_whole);
        Written::of(word).filter(|_| !is_whole)
    }

    /// What stands nearest to the path `word` in `files`; none for a name alone, and for the path of a module or of another
    /// repository.
    pub fn nearest(
        &self,
        word: &str,
        files: Option<&BTreeSet<String>>,
    ) -> Option<Nearest> {
        let path = Written::of(word).map_or(word, |written| written.name);
        // A sentence may begin with a path.
        Written::name_in(path).filter(|(_, behind)| behind.is_empty())?;
        let (of, name) = path.rsplit_once("::")?;
        let owner = self.meant(&format!("{of}::"), files);
        if !owner.is_item() {
            return None;
        }
        // A type of the name is mostly what a variant of that name holds.
        let is_code = |item: &Item| {
            item.is_there() && item.is_within(files) && item.what != What::Type
        };
        let named = match self.named(name, is_code).is_empty() {
            true => Meant::Nothing,
            false => self.meant(name, files),
        };
        Some(Nearest { owner, named })
    }

    /// The lines on which the compiler told it of each name.
    pub fn compiled_lines(&self) -> CompiledLines<'_> {
        let mut off: BTreeMap<&str, Vec<RangeInclusive<u32>>> = BTreeMap::new();
        for item in self.items.iter().filter(|item| item.off) {
            off.entry(&item.at.file)
                .or_default()
                .push(item.first..=item.last);
        }
        CompiledLines {
            files: self.files.as_ref(),
            off,
        }
    }

    /// The items called `name` of which `is_meant` holds, each with its number.
    fn named(&self, name: &str, is_meant: impl Fn(&Item) -> bool) -> Vec<(u32, &Item)> {
        let items = (0..).zip(&self.items);
        items
            .filter(|(_, item)| !name.is_empty() && item.is_named(name) && is_meant(item))
            .collect()
    }

    /// The files with code, those `within` where these are some, whose paths are `word` or end with it.
    fn files_called(&self, word: &str, within: Option<&BTreeSet<String>>) -> Vec<&str> {
        if !word.contains(['.', '/']) {
            return Vec::new();
        }
        let items = self.items.iter().filter(|item| item.is_within(within));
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

    /// The innermost item on the `line` of the file that `word` names; nothing for a line that stands in a script alone.
    fn at_line(
        &self,
        (word, line): (&str, u32),
        within: Option<&BTreeSet<String>>,
    ) -> Meant {
        let files = self.files_called(word, within);
        let [file] = files[..] else {
            return match files.is_empty() {
                true => Meant::Nothing,
                false => Meant::Files(files.into_iter().map(str::to_owned).collect()),
            };
        };
        let innermost = Item::innermost(&self.items_in(file), line);
        let innermost = innermost.filter(|(_, item)| !item.at.is_script_of(&item.name));
        innermost.map_or(Meant::Nothing, |(number, item)| {
            Meant::One(item.listed(number), Vec::new())
        })
    }

    /// The items of `file`, each with its number.
    fn items_in(&self, file: &str) -> Vec<(u32, &Item)> {
        let items = (0..).zip(&self.items);
        items
            .filter(|(_, item)| item.is_there() && item.at.file == file)
            .collect()
    }

    /// What stands on `lines` of `file`. A line of a script that is in no function and no type is in no item.
    pub fn on(&self, file: &str, lines: impl IntoIterator<Item = u32>) -> OnLines {
        let held = self.items_in(file);
        let mut items: BTreeMap<u32, &Item> = BTreeMap::new();
        let mut bare: Vec<Range<u32>> = Vec::new();
        for line in lines {
            let innermost = Item::innermost(&held, line);
            let innermost = innermost.filter(|(_, item)| !item.is_loose());
            match (innermost, bare.last_mut()) {
                (Some((number, item)), _) => {
                    items.insert(number, item);
                }
                (None, Some(last)) if last.end == line => last.end += 1,
                (None, _) => bare.push(line..line + 1),
            }
        }
        let outer = items.iter().filter(|(number, item)| {
            let mut others = items.iter().filter(|(other, _)| other != number);
            !others.any(|(_, other)| other.first <= item.first && item.last <= other.last)
        });
        let mut items: Vec<Listed> =
            outer.map(|(number, item)| item.listed(*number)).collect();
        items.sort_by_key(|item| item.at.line);
        OnLines { items, bare }
    }

    /// The lines around `line` of `file` that lie between the item before it and the one behind it, so that new code stands
    /// there whole; the end of those behind the last item is no line. None where the file has no item.
    pub fn between(&self, file: &str, line: u32) -> Option<Range<u32>> {
        let held = self.items_in(file);
        let before = held.iter().map(|(_, item)| item.last);
        let before = before.filter(|last| *last < line).max();
        let behind = held.iter().map(|(_, item)| item.first);
        let behind = behind.filter(|first| *first > line).min();
        (!held.is_empty())
            .then(|| before.map_or(1, |last| last + 1)..behind.unwrap_or(u32::MAX))
    }

    /// The ends of the names of the files whose code it holds, such as `rs`.
    pub fn languages(&self) -> BTreeSet<&str> {
        let files = self.items.iter().map(|item| Path::new(&item.at.file));
        files
            .filter_map(|file| file.extension()?.to_str())
            .collect()
    }

    /// The code of `item` with nothing around it.
    pub fn alone(&self, item: &Listed) -> Around {
        let own = self.items.get(item.number as usize);
        let body = own.map_or(0..0, |own| own.first..own.last + 1);
        self.only(item.name.clone(), item.at.clone(), body)
    }

    /// The `lines` of `file`, which are no item, with nothing around them.
    pub fn lines_alone(&self, file: &str, lines: Range<u32>) -> Around {
        let at = Place {
            file: file.to_owned(),
            line: lines.start,
        };
        let last = lines.end.saturating_sub(1);
        let name = match lines.len() {
            1 => format!("line {last}"),
            _ => format!("lines {} to {last}", lines.start),
        };
        self.only(name, at, lines)
    }

    fn only(&self, name: String, at: Place, body: Range<u32>) -> Around {
        let own = Changed {
            name,
            new: false,
            off: false,
            at,
            body,
            callers: Vec::new(),
            above: 0,
            ways: Vec::new(),
        };
        Around {
            reaches: Reaches {
                index: self.commit.clone(),
                source: self.source,
                changed: vec![own],
                named: Vec::new(),
                steps: Vec::new(),
                users: Vec::new(),
                by_type: Vec::new(),
                heads: Vec::new(),
                outline: Vec::new(),
                gaps: Vec::new(),
            },
            tests: NearTests::default(),
            implemented: Vec::new(),
            declared: Vec::new(),
            is_alone: true,
        }
    }

    /// What stands around `item` of this index.
    pub fn around(&self, item: &Listed) -> Around {
        // A trait's declaration calls each function that stands for it, by its own name.
        let last = item.name.rsplit("::").next().unwrap_or_default();
        let own = self.items.get(item.number as usize);
        let calls = own.map_or(&[][..], |own| &own.callers).iter();
        let by_traits = calls
            .filter(|call| call.how == How::Trait)
            .map(|call| call.by);
        let declared: BTreeMap<u32, Listed> = by_traits
            .filter_map(|by| Some((by, self.items.get(by as usize)?)))
            .filter(|(_, one)| one.is_named(last))
            .map(|(by, one)| (by, one.listed(by)))
            .collect();
        let none = Change::default();
        let starts: BTreeSet<u32> =
            declared.keys().copied().chain([item.number]).collect();
        let graph = Graph::from(self, &none, starts.clone());
        let by_trait = |call: &Call| call.how == How::Trait && call.by == item.number;
        let items = (0..).zip(&self.items);
        let implemented = items.filter(|(_, one)| {
            one.is_there() && one.is_named(last) && one.callers.iter().any(by_trait)
        });
        let mut reaches = self.walk(&graph);
        reaches.gaps.clear();
        reaches
            .changed
            .retain(|one| one.name == item.name && one.at == item.at);
        // A type that is gone from the folder has no line there.
        reaches.named.retain(|one| one.at.line > 0);
        Around {
            reaches,
            tests: graph.tests(&starts),
            declared: declared.into_values().collect(),
            is_alone: false,
            implemented: implemented
                .map(|(number, one)| one.listed(number))
                .collect(),
        }
    }

    /// The same index with the lines that its code has at the commit `to`, or in a folder now where that is none, and the files
    /// that differ there, by what `git` answers of them. What stands there no more is named by nobody and has no line.
    pub fn laid_on(
        mut self,
        to: Option<&Sha>,
        git: impl FnOnce(&[&str]) -> Result<Done, RunError>,
    ) -> Result<(Index, Vec<String>), RunError> {
        let diff = git(&Asked::words_to(&self.commit, to))?.checked()?;
        let diff = String::from_utf8_lossy(&diff.stdout).into_owned();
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
                    false => hunks.line_of(item).unwrap_or_default(),
                };
                for part in item.parts.iter_mut().flatten() {
                    let line = hunks.line_with(&part.name, part.line);
                    part.line = line.unwrap_or_default();
                }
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
            for part in item.parts.iter_mut().flatten() {
                part.move_users(&stands, &hunks);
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

impl TypePart {
    /// Keeps the users that still `stand`, each on the line where the `hunks` of its file have it now.
    fn move_users(&mut self, stand: &[bool], hunks: &[Option<&Hunks<'_>>]) {
        self.users
            .retain(|(by, _)| stand.get(*by as usize) == Some(&true));
        for (by, line) in &mut self.users {
            if let Some(Some(hunks)) = hunks.get(*by as usize) {
                *line = hunks.line(*line);
            }
        }
    }
}

impl Hunks<'_> {
    /// The line with the name of `item` after the change; none where other lines came in its place, which name something else.
    fn line_of(&self, item: &Item) -> Option<u32> {
        self.line_with(item.bare(), item.at.line)
    }

    /// The same of the `line` on which the last part of `name` stood.
    fn line_with(&self, name: &str, line: u32) -> Option<u32> {
        let Some(hunk) = self.parts.iter().find(|hunk| hunk.old.contains(&line)) else {
            return Some(self.line(line));
        };
        let last = name.rsplit("::").next().unwrap_or_default();
        let is_sign = |c: char| c.is_alphanumeric() || c == '_';
        let mut came = hunk.new.clone().zip(&hunk.added);
        let named = came
            .find(|(_, text)| text.split(|c: char| !is_sign(c)).any(|word| word == last));
        named.map(|(line, _)| line)
    }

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
    /// counts for `starts` alone.
    fn namers(
        &self,
        items: &[u32],
        starts: &BTreeSet<u32>,
        met: &HashSet<u32>,
    ) -> BTreeMap<u32, Namer> {
        let mut over: BTreeMap<u32, Namer> = BTreeMap::new();
        let all = items.iter().flat_map(|item| {
            let callers = self.all_callers(*item);
            callers.map(move |names| (*item, names))
        });
        let counts = |(item, names): &(u32, Names)| {
            (names.how != How::Type || starts.contains(item)) && !met.contains(&names.by)
        };
        for (item, names) in all.filter(counts) {
            let step = self.step(item, &names);
            let one = over.entry(names.by).or_insert_with(|| Namer {
                step: step.clone(),
                uses: Vec::new(),
                calls: Vec::new(),
            });
            let name = self.name(item);
            one.calls.push((names.line, name.to_owned()));
            let is_new = !one.uses.iter().any(|known| known == name);
            one.joins(step, is_new.then(|| name.to_owned()));
        }
        over
    }

    /// The tests that are nearest to one of `starts`.
    fn tests(&self, starts: &BTreeSet<u32>) -> NearTests {
        let mut tests = NearTests::default();
        let mut met: HashSet<u32> = starts.iter().copied().collect();
        let mut below: Vec<u32> = starts.iter().copied().collect();
        let mut steps = 0;
        while !below.is_empty() {
            steps += 1;
            let mut over = self.namers(&below, starts, &met);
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
