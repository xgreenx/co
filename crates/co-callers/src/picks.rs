//! Which tests a change can affect, by the list of a commit before it and what git holds of its files: it is not compiled.

use crate::{
    links::{
        Links,
        Piece,
        Reads,
    },
    manifests::{
        Cargos as _,
        LOCK,
        MANIFEST,
        Manifests,
    },
    parts::{
        ALL,
        Differs,
        Import,
        Key,
        Kind,
        Now,
        Parts,
    },
    ran::Record,
    tests::{
        Affected,
        EXAMPLES,
        Picked,
        SCRIPT,
        Test,
        Tests,
        Ways,
    },
    texts::{
        Files,
        Ids,
        Texts,
    },
};
use co_core::{
    CommandRunner,
    RunError,
    Sha,
};
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
    ops::RangeInclusive,
    path::Path,
};
use toml::Value;

/// The files and the folder at the top by which everything is built or run.
const FOR_ALL: [&str; 4] = [
    MANIFEST,
    "rust-toolchain",
    "rust-toolchain.toml",
    ".config/nextest.toml",
];
const CARGO_S: &str = ".cargo/";

/// The files of a change on both its sides.
struct Sides {
    /// The manifests before the change of the packages whose code it changes, by their folders.
    of_homes: BTreeMap<String, Value>,
    was: Texts,
    now: Texts,
    /// The manifests of all packages; none where none of them differs, or one does not read.
    manifests: Option<Manifests>,
}

/// A change in the reading.
struct Change<'c> {
    links: &'c Links,
    scripts: &'c BTreeMap<String, BTreeSet<Reads>>,
    /// The pieces of each file.
    pieces: BTreeMap<&'c str, Vec<(u32, &'c Piece)>>,
    ids: &'c Ids,
    sides: &'c Sides,
    found: Found,
}

/// What a change does.
#[derive(Default)]
struct Found {
    /// Why every test runs, where the change as a whole says so.
    all: Option<String>,
    /// The pieces that it changes or takes away.
    changed: BTreeSet<u32>,
    /// The tests that it takes away.
    gone: BTreeSet<u32>,
    /// What it adds for others: a test runs it that reaches a piece of each of these sets.
    added: Vec<Vec<BTreeSet<u32>>>,
    /// The tests that it adds.
    new: BTreeSet<Test>,
    /// The tests that were not compiled where the index was made, by their packages.
    left_out: BTreeMap<String, BTreeSet<Test>>,
    /// The packages all of whose tests run, each with why.
    whole: BTreeMap<String, String>,
    /// The files that it changes and that are neither built nor named by any code.
    unread: Vec<String>,
}

impl Tests {
    /// The tests that the change from its commit to the files of `tree` in `clone` can affect, by
    /// `record`, what each of them ran there, where there is one.
    pub(crate) fn picked(
        &self,
        clone: &Path,
        tree: &Sha,
        record: Option<&Record>,
        runner: &dyn CommandRunner,
    ) -> Result<Affected, RunError> {
        let links = &self.links;
        let [files, now] = [&self.commit, tree].map(|commit| Files {
            clone,
            commit,
            runner,
        });
        let (was_ids, now_ids) = (files.ids()?, now.ids()?);
        let named = was_ids.0.keys().chain(now_ids.0.keys());
        let differing: BTreeSet<&str> = named
            .filter(|file| was_ids.0.get(*file) != now_ids.0.get(*file))
            .map(String::as_str)
            .collect();
        let is_read = |file: &&str| {
            file.ends_with(".rs") || *file == LOCK || file.last_name() == MANIFEST
        };
        let mut read: BTreeSet<&str> =
            differing.iter().copied().filter(is_read).collect();
        let changes_code = read.iter().filter(|file| file.ends_with(".rs"));
        let homes: BTreeSet<&str> = changes_code
            .filter_map(|file| Some(links.home_of(file)?.0))
            .collect();
        let of_homes = Sides::of_homes(homes, &files)?;
        let manifests = Manifests::files(links);
        let builds = manifests.iter().any(|file| read.contains(file.as_str()));
        if builds {
            read.extend(manifests.iter().map(String::as_str));
        }
        let (was, now_texts) = (files.texts(read.iter().copied())?, now.texts(read)?);
        let manifests = builds.then(|| Manifests::of(links, &was, &now_texts));
        let sides = Sides {
            of_homes,
            manifests: manifests.flatten(),
            was,
            now: now_texts,
        };
        let mut affected = Affected {
            since: self.commit.clone(),
            head: tree.clone(),
            picked: Picked::All(String::new()),
            known: links
                .numbered()
                .filter_map(|(_, piece)| piece.as_test())
                .collect(),
            recorded: record.is_some(),
            left_out: self
                .left_out
                .iter()
                .map(|one| (one.clone(), None))
                .collect(),
            unread: Vec::new(),
        };
        let why = match self.lacks.first() {
            Some(lacks) => Some(format!("the index is not whole: {lacks}")),
            None => sides.for_all(links, &differing),
        };
        if let Some(why) = why {
            affected.picked = Picked::All(why);
            return Ok(affected);
        }
        let mut change = Change {
            links,
            scripts: &self.scripts,
            pieces: BTreeMap::new(),
            ids: &now_ids,
            sides: &sides,
            found: Found::default(),
        };
        for (number, piece) in links.numbered() {
            let own = change.pieces.entry(&piece.file).or_default();
            own.push((number, piece));
        }
        change.take(&differing);
        let files: BTreeSet<&str> = self
            .left_out
            .iter()
            .map(|(file, _)| file.as_str())
            .collect();
        let left_out = change.left_out(&self.left_out, &now.texts(files)?);
        for (place, test) in &left_out {
            let home = links.home_of(&place.0);
            let of = home.map(|(_, package)| package.to_owned());
            let own = change.found.left_out.entry(of.unwrap_or_default());
            own.or_default().insert(test.clone());
        }
        affected.unread = mem::take(&mut change.found.unread);
        for number in &change.found.gone {
            if let Some(test) = links.piece(*number).and_then(Piece::as_test) {
                affected.known.remove(&test);
            }
        }
        affected.known.extend(change.found.new.iter().cloned());
        affected.picked = change.found.picked(links, record);
        if let Picked::Some { tests, .. } = &affected.picked {
            for (place, test) in left_out {
                if tests.contains(&test) {
                    affected.left_out.remove(place);
                    affected.known.insert(test);
                } else {
                    affected.left_out.insert(place.clone(), Some(test));
                }
            }
        }
        Ok(affected)
    }
}

/// A path.
trait LastName {
    /// The name of the file.
    fn last_name(&self) -> &str;
}

impl LastName for str {
    fn last_name(&self) -> &str {
        self.rsplit('/').next().unwrap_or(self)
    }
}

impl Sides {
    /// The manifests in `files` of the packages in the folders `homes`, each by its folder.
    fn of_homes(
        homes: BTreeSet<&str>,
        files: &Files<'_>,
    ) -> Result<BTreeMap<String, Value>, RunError> {
        let manifests: BTreeMap<String, &str> = homes
            .into_iter()
            .filter_map(|home| Some((Ids::led(home, MANIFEST)?, home)))
            .collect();
        let texts = files.texts(manifests.keys().map(String::as_str))?;
        let read = manifests.into_iter().filter_map(|(file, home)| {
            let manifest = texts.get(&file)?.parse().ok()?;
            Some((home.to_owned(), Value::Table(manifest)))
        });
        Ok(read.collect())
    }

    /// Why all tests run, where one of the files `differing` decides how everything is built or run.
    fn for_all(&self, links: &Links, differing: &BTreeSet<&str>) -> Option<String> {
        let everything =
            |file: &str| format!("`{file}` differs, by which everything is built or run");
        for file in differing {
            let is_same = *file == MANIFEST && self.build_alike(file);
            if FOR_ALL.contains(file) && !is_same || file.starts_with(CARGO_S) {
                return Some(everything(file));
            }
            if *file == LOCK && self.reads_as(file, Value::others_packages) {
                return Some(format!("`{LOCK}` differs in what others wrote"));
            }
            let folder = file
                .strip_suffix(MANIFEST)
                .map(|one| one.trim_end_matches('/'));
            // Below a package stand those that its tests read.
            let is_new = folder.is_some() && !self.was.contains_key(*file);
            let home = links.home_of(file).map(|(folder, _)| folder);
            if is_new && home.is_none_or(str::is_empty) {
                return Some(format!("`{file}` is new, and no list has its tests"));
            }
            let manifest = home.and_then(|home| self.of_homes.get(home));
            if file.ends_with(".rs") && manifest.is_some_and(Value::is_macro) {
                return Some(format!(
                    "`{file}` differs, code of a macro that runs as other code is compiled"
                ));
            }
            let is_ours = folder.is_some_and(|one| links.packages.contains_key(one));
            if is_ours && !self.build_alike(file) && self.reads_as(file, Value::features)
            {
                return Some(format!(
                    "`{file}` differs in the features of a dependency, which every package shares"
                ));
            }
        }
        None
    }

    /// Whether cargo builds the same by the manifest `file` on both sides.
    fn build_alike(&self, file: &str) -> bool {
        let manifests = self.manifests.as_ref();
        manifests.is_some_and(|manifests| manifests.build_alike(file))
    }

    /// Whether `file` has another `part` on each side; so where one does not read.
    fn reads_as<T: PartialEq>(&self, file: &str, part: fn(&Value) -> T) -> bool {
        let [was, now] = [&self.was, &self.now].map(|side| {
            let text = side.get(file)?;
            text.parse::<toml::Table>()
                .ok()
                .map(|table| part(&Value::Table(table)))
        });
        was.is_none() || was != now
    }
}

impl<'c> Change<'c> {
    fn take(&mut self, differing: &BTreeSet<&str>) {
        let sides = self.sides;
        let empty = Parts::default();
        let read = |side: &Texts, file: &str| match side.get(file) {
            Some(text) => Parts::of(text),
            None => Some(Parts::default()),
        };
        let mut both = BTreeMap::new();
        for file in differing {
            self.take_file(file);
            if !file.ends_with(".rs") || self.is_example(file) {
                continue;
            }
            match (read(&sides.was, file), read(&sides.now, file)) {
                (Some(was), Some(now)) => _ = both.insert(*file, (was, now)),
                // What does not read is no code, unless it was.
                (was, _) if self.pieces.contains_key(file) => {
                    self.whole(file, &format!("`{file}` does not read"));
                    both.insert(*file, (was.unwrap_or_default(), Parts::default()));
                }
                _ => {}
            }
        }
        let mut differs: Vec<(&str, Vec<Differs<'_>>)> = Vec::new();
        for (file, (was, now)) in &both {
            differs.push((file, was.against(now)));
        }
        let mut new: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (file, differs) in &differs {
            let items = differs.iter().filter(|one| one.key.kind == Kind::Item);
            for one in items.filter(|one| one.was.is_empty()) {
                new.entry(&one.key.name).or_default().insert(file);
            }
        }
        for (file, differs) in differs {
            for one in differs {
                self.take_part(file, &one, &new);
            }
            let (was, now) = both
                .get(file)
                .map_or((&empty, &empty), |(was, now)| (was, now));
            self.take_imports(file, was, now);
        }
    }

    fn of_file(&self, file: &str) -> &[(u32, &'c Piece)] {
        self.pieces.get(file).map_or(&[], Vec::as_slice)
    }

    /// Whether a package that was read holds `file`, and none that was not read lies between them.
    fn is_read(&self, file: &str) -> bool {
        let Some((home, _)) = self.links.home_of(file) else {
            return false;
        };
        let mut nearer = Path::new(file)
            .ancestors()
            .skip(1)
            .take_while(|folder| *folder != Path::new(home));
        !nearer.any(|folder| {
            let manifest = folder.join(MANIFEST);
            manifest
                .to_str()
                .is_some_and(|manifest| self.ids.0.contains_key(manifest))
        })
    }

    /// Whether `file` is code of an example that no test is compiled with: a run of the tests starts none by itself.
    fn is_example(&self, file: &str) -> bool {
        let Some((home, _)) = self.links.home_of(file) else {
            return false;
        };
        let below = file.strip_prefix(home).unwrap_or(file);
        let mut below = below.split('/').filter(|part| !part.is_empty());
        let manifest = self.sides.of_homes.get(home);
        below.next() == Some(EXAMPLES)
            && !self.pieces.contains_key(file)
            && manifest.is_some_and(|manifest| !manifest.tests_examples())
    }

    /// Runs all tests of the package that holds `file`.
    fn whole(&mut self, file: &str, what: &str) {
        if let Some((_, package)) = self.links.home_of(file) {
            let why = format!(
                "All tests of {package} and of the packages that use it: {what}."
            );
            self.found.whole.entry(package.to_owned()).or_insert(why);
        }
    }

    /// Takes in a file for those who read it, whatever it is.
    fn take_file(&mut self, file: &str) {
        let is_code = file.ends_with(".rs") && self.is_read(file);
        let mut is_known = is_code && !self.is_example(file)
            || Manifests::files(self.links).contains(file);
        for (number, piece) in self.links.numbered() {
            if piece.reads.iter().any(|reads| reads.covers(file)) {
                self.found.changed.insert(number);
                is_known = true;
            }
        }
        let scripts = self.scripts;
        for (package, reads) in scripts {
            if !reads.iter().any(|reads| reads.covers(file)) {
                continue;
            }
            let why = format!(
                "All tests of {package} and of the packages that use it: `{file}` differs, for which its build script runs again."
            );
            self.found.whole.entry(package.clone()).or_insert(why);
            is_known = true;
        }
        let home = self.links.home_of(file).map(|(folder, _)| folder);
        let below = home.and_then(|folder| file.strip_prefix(folder));
        let builds = match below.map(|below| below.trim_start_matches('/')) {
            Some(SCRIPT) => true,
            Some(MANIFEST) => !self.sides.build_alike(file),
            _ => false,
        };
        if builds {
            self.whole(file, &format!("`{file}` differs"));
        } else if !is_known {
            self.found.unread.push(file.to_owned());
        }
    }

    /// The pieces of `file` on `lines`: those that end there, else the innermost one around them.
    fn on(&self, file: &str, lines: &RangeInclusive<u32>) -> Vec<u32> {
        let pieces = self.of_file(file);
        let within: Vec<u32> = pieces
            .iter()
            .filter(|(_, piece)| lines.contains(&piece.last))
            .map(|(number, _)| *number)
            .collect();
        if !within.is_empty() {
            return within;
        }
        let around = pieces.iter().filter(|(_, piece)| {
            piece.first <= *lines.start() && *lines.end() <= piece.last
        });
        let innermost = around.max_by_key(|(_, piece)| piece.first);
        innermost.map(|(number, _)| *number).into_iter().collect()
    }

    /// The pieces of `file` that write `name`.
    fn writing(&self, file: &str, name: &str) -> BTreeSet<u32> {
        let Some(text) = self.sides.was.get(file) else {
            return BTreeSet::new();
        };
        let writes = |line: &&str| {
            line.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
                .any(|word| word == name)
        };
        let own = text.own_lines(self.of_file(file)).into_iter();
        own.filter(|(_, lines)| lines.iter().any(writes))
            .map(|(number, _)| number)
            .collect()
    }

    /// The pieces that `is` holds for: those of `file` where there are any, else those of its package, else all.
    fn nearest(&self, file: &str, is: impl Fn(&Piece) -> bool) -> BTreeSet<u32> {
        let package = self.links.home_of(file).map(|(_, package)| package);
        let numbers = |pieces: &mut dyn Iterator<Item = (u32, &Piece)>| -> BTreeSet<u32> {
            pieces
                .filter(|(_, piece)| is(piece))
                .map(|(number, _)| number)
                .collect()
        };
        let beside = numbers(&mut self.of_file(file).iter().copied());
        if !beside.is_empty() {
            return beside;
        }
        let all = self.links.numbered();
        let own = numbers(
            &mut all.filter(|(_, piece)| Some(piece.package.as_str()) == package),
        );
        match own.is_empty() {
            true => numbers(&mut self.links.numbered()),
            false => own,
        }
    }

    /// Takes in a part of `file` that differs; `new` holds the names of the items that the change adds, each with its files.
    fn take_part(
        &mut self,
        file: &str,
        part: &Differs<'_>,
        new: &BTreeMap<&str, BTreeSet<&str>>,
    ) {
        let key = part.key;
        let on: BTreeSet<u32> = part
            .was
            .iter()
            .flat_map(|lines| self.on(file, lines))
            .collect();
        let mut tests = on.iter().filter(|number| {
            let piece = self.links.piece(**number);
            piece.is_some_and(|piece| piece.test.is_some())
        });
        match part.now {
            Now::Gone => self.found.gone.extend(tests),
            // It is new, or the compiler left it out where the index was made.
            Now::Test if tests.next().is_none() => {
                let test = self.test(file, key);
                self.found.new.extend(test);
            }
            Now::Test | Now::There => {}
        }
        let is_known = !on.is_empty();
        self.found.changed.extend(on);
        match &key.kind {
            Kind::Module if part.was.is_empty() || part.now == Now::Gone => {}
            Kind::Rest => {
                self.whole(file, &format!("`{}` in `{file}` differs", key.name));
            }
            _ if is_known => {}
            Kind::Module => {
                self.whole(file, &format!("`mod {}` in `{file}` differs", key.name));
            }
            Kind::Call => {
                self.whole(
                    file,
                    &format!(
                        "`{}!` in `{file}` differs, and nothing tells what it makes",
                        key.name
                    ),
                );
            }
            // No code calls a test: one that is not compiled where the index is made runs itself alone.
            _ if part.was_test && part.now != Now::There => {}
            // Such as code for another system: a machine that compiles it may run it in any test.
            _ if !part.was.is_empty() => {
                self.whole(
                    file,
                    &format!(
                        "`{}` in `{file}` differs, which is not compiled where the index is made",
                        key.name
                    ),
                );
            }
            Kind::Item => {
                let writing = self.writing(file, &key.name);
                self.found.changed.extend(writing);
            }
            Kind::Own(types) => self.take_own(file, key, types),
            Kind::Stands { of, types } => {
                // Code that stood there calls nothing by a trait that is new, and has no value of a new type.
                let is_new = |name: &String| {
                    let known = || self.links.pieces.iter().any(|one| one.last() == name);
                    let files = new.get(name.as_str());
                    files.is_some_and(|files| files.contains(file) || !known())
                };
                if types.iter().chain([of]).any(is_new) {
                    return;
                }
                let mut needs = self.types(file, types);
                if needs.is_empty() {
                    let of_trait =
                        self.nearest(file, |piece| piece.is_type() && piece.last() == of);
                    let named: Vec<&str> = of_trait
                        .iter()
                        .filter_map(|number| {
                            Some(self.links.piece(*number)?.name.as_str())
                        })
                        .collect();
                    let items = self.links.numbered().filter(|(_, piece)| {
                        named.iter().any(|name| piece.name.starts_with(name))
                    });
                    needs.push(items.map(|(number, _)| number).collect());
                }
                self.found.added.push(needs);
            }
        }
    }

    /// The pieces of each of the types `named` in `file` that the repository has.
    fn types(&self, file: &str, named: &BTreeSet<String>) -> Vec<BTreeSet<u32>> {
        let each = named.iter().map(|name| {
            self.nearest(file, |piece| piece.is_type() && piece.last() == name)
        });
        each.filter(|those| !those.is_empty()).collect()
    }

    /// Takes in a new method of `types`: it goes before that of a trait with the same name.
    fn take_own(&mut self, file: &str, key: &Key, types: &BTreeSet<String>) {
        let types: BTreeSet<u32> =
            self.types(file, types).into_iter().flatten().collect();
        let hidden = self.links.numbered().filter(|(_, piece)| {
            let needs = piece.stands_for.as_ref().map(|one| &one.needs);
            needs.is_some_and(|needs| !needs.is_disjoint(&types))
                && piece.last() == key.name
        });
        self.found.changed.extend(hidden.map(|(number, _)| number));
    }

    /// Takes in the names that `file` brings in otherwise: the pieces that write one mean something else by it.
    fn take_imports(&mut self, file: &str, was: &Parts, now: &Parts) {
        let differing = was.imports.symmetric_difference(&now.imports);
        let names: BTreeSet<&str> = differing.map(|one| one.name.as_str()).collect();
        for name in names {
            let of = |parts: &Parts| -> BTreeSet<Import> {
                let own = parts.imports.iter().filter(|one| one.name == name);
                own.cloned().collect()
            };
            let (was, now) = (of(was), of(now));
            let turned = !was.is_empty() && !now.is_empty();
            let writing = self.writing(file, name);
            if name == ALL || writing.is_empty() && turned {
                let all: Vec<u32> = self
                    .of_file(file)
                    .iter()
                    .map(|(number, _)| *number)
                    .collect();
                self.found.changed.extend(all);
            }
            self.found.changed.extend(writing);
            // Whoever takes a name of ours from here reaches the piece itself, which moved.
            let is_ours = |one: &Import| {
                let last = one.path.last_segment();
                self.links.pieces.iter().any(|piece| piece.last() == last)
            };
            if turned && was.iter().any(|one| one.public && !is_ours(one)) {
                // Who uses it reaches a piece of others, and none of this package.
                let why = format!("`{name}` in `{file}` comes from elsewhere");
                self.found.all.get_or_insert(why);
            }
        }
    }

    /// Those of the tests `left_out`, each by its file and name, that stand in `texts`.
    fn left_out<'l>(
        &self,
        left_out: &'l BTreeSet<(String, String)>,
        texts: &Texts,
    ) -> Vec<(&'l (String, String), Test)> {
        let parts = texts
            .iter()
            .filter_map(|(file, text)| Some((file, Parts::of(text)?)));
        let parts: BTreeMap<&String, Parts> = parts.collect();
        let mut found = Vec::new();
        for place @ (file, name) in left_out {
            let tests = parts.get(file).into_iter().flat_map(Parts::tests);
            let named = tests.filter(|key| key.name == *name);
            found.extend(named.filter_map(|key| Some((place, self.test(file, key)?))));
        }
        found
    }

    /// The test `key` of `file`, as nextest names it.
    fn test(&self, file: &str, key: &Key) -> Option<Test> {
        let (folder, package) = self.links.home_of(file)?;
        let below = file.strip_prefix(folder)?.trim_start_matches('/');
        let below = below.strip_suffix(".rs")?;
        let mut path = below.split('/');
        let (program, mut modules): (String, Vec<&str>) = match path.next()? {
            "tests" => (format!("{package}::{}", path.next()?), path.collect()),
            EXAMPLES => (
                format!("{package}::example/{}", path.next()?),
                path.collect(),
            ),
            "src" => {
                let mut rest: Vec<&str> = path.collect();
                let library = Ids::led(folder, "src/lib.rs")?;
                let has_library = self.ids.0.contains_key(&library);
                let program = match rest.as_slice() {
                    ["bin", name, ..] => {
                        let program = format!("{package}::bin/{name}");
                        rest.drain(..2);
                        program
                    }
                    ["main"] => format!("{package}::bin/{package}"),
                    _ if !has_library => format!("{package}::bin/{package}"),
                    _ => package.to_owned(),
                };
                (program, rest)
            }
            _ => return None,
        };
        if matches!(modules.last(), Some(&("main" | "lib" | "mod"))) {
            modules.pop();
        }
        let known = self
            .of_file(file)
            .iter()
            .find_map(|(_, piece)| piece.test.clone());
        let name = modules
            .into_iter()
            .chain(key.module.split("::").filter(|one| !one.is_empty()))
            .chain([key.name.as_str()]);
        Some(Test {
            program: known.unwrap_or(program),
            name: name.collect::<Vec<_>>().join("::"),
        })
    }
}

/// A path of the code.
trait Segments {
    fn last_segment(&self) -> &str;
}

impl Segments for str {
    fn last_segment(&self) -> &str {
        self.rsplit("::").next().unwrap_or(self)
    }
}

impl Found {
    fn picked(self, links: &Links, record: Option<&Record>) -> Picked {
        if let Some(why) = self.all {
            return Picked::All(why);
        }
        let [used, used_by_tests] = links.used_packages();
        let using = |of: &BTreeMap<&str, BTreeSet<&str>>, package: &str| -> Vec<String> {
            let using = of.iter().filter(|(_, used)| used.contains(package));
            using.map(|(name, _)| (*name).to_owned()).collect()
        };
        let mut above = BTreeSet::new();
        let mut open: Vec<String> = self.whole.keys().cloned().collect();
        while let Some(package) = open.pop() {
            if above.insert(package.clone()) {
                open.extend(using(&used, &package));
            }
        }
        // Nobody uses a test, so what stands above a package stands above no other by it.
        let by_tests: Vec<String> = above
            .iter()
            .flat_map(|package| using(&used_by_tests, package))
            .collect();
        above.extend(by_tests);
        let added = self.added.iter().flatten().flatten();
        let ways = Ways::of(links, self.changed.iter().chain(added).copied());
        let ran = record.map(|record| record.among(links));
        let mut seen = vec![0; links.pieces.len()];
        let mut tests = self.new;
        let left_out = self.left_out.into_iter();
        let left_out = left_out.filter(|(package, _)| above.contains(package));
        tests.extend(left_out.flat_map(|(_, own)| own));
        for (number, piece) in links.numbered() {
            let Some(test) = piece.as_test() else {
                continue;
            };
            if self.gone.contains(&number) {
                continue;
            }
            let runs = above.contains(&piece.package) || {
                let ran = ran.as_ref();
                let ran = ran.and_then(|ran| Some((ran.by(&test)?, ran)));
                let mark = ways.walk(number, ran, &self.changed, &mut seen);
                let meets = |of: &BTreeSet<u32>| {
                    of.iter().any(|one| seen.get(*one as usize) == Some(&mark))
                };
                meets(&self.changed)
                    || self.added.iter().any(|needs| needs.iter().all(meets))
            };
            if runs {
                tests.insert(test);
            }
        }
        Picked::Some {
            tests: tests.into_iter().collect(),
            whole: self.whole.into_values().collect(),
        }
    }
}

/// The first line of the innermost pieces that a line belongs to and their last one, with their numbers.
type Innermost = (Option<(u32, Reverse<u32>)>, Vec<u32>);

/// The text of a file.
trait Lined {
    /// The lines of each of `pieces`, which it holds, by their numbers: those of a piece inside another are that one's.
    fn own_lines(&self, pieces: &[(u32, &Piece)]) -> BTreeMap<u32, Vec<&str>>;
}

impl Lined for str {
    fn own_lines(&self, pieces: &[(u32, &Piece)]) -> BTreeMap<u32, Vec<&str>> {
        let lines: Vec<&str> = self.lines().collect();
        let mut innermost: Vec<Innermost> = vec![(None, Vec::new()); lines.len()];
        for (number, piece) in pieces {
            let place = Some((piece.first, Reverse(piece.last)));
            let first = piece.first.saturating_sub(1) as usize;
            let own = innermost.iter_mut().take(piece.last as usize).skip(first);
            for (known, owners) in own {
                if place > *known {
                    *known = place;
                    owners.clear();
                }
                if place == *known {
                    owners.push(*number);
                }
            }
        }
        let mut own: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
        for (line, (_, owners)) in lines.into_iter().zip(innermost) {
            for owner in owners {
                own.entry(owner).or_default().push(line);
            }
        }
        own
    }
}
