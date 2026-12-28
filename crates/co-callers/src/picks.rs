//! Which tests a change can affect: by the list of a commit before it and its own, where it is compiled, else by the first and
//! what git holds of its files.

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
        Differs,
        Key,
        Kind,
        Now,
        Parts,
    },
    ran::{
        Ran,
        Record,
    },
    testcode::TestFiles,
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
        HashSet,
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
    /// The manifests before the change of all packages, by their folders, where it changes code.
    of_packages: BTreeMap<String, Value>,
    /// The files of those whose code runs as others are compiled.
    host: BTreeSet<String>,
    was: Texts,
    now: Texts,
    /// The manifests of all packages; none where none of them differs, or one does not read.
    manifests: Option<Manifests>,
}

/// The pieces of each file.
struct Pieces<'c>(BTreeMap<&'c str, Vec<(u32, &'c Piece)>>);

/// A change in the reading.
struct Change<'c> {
    links: &'c Links,
    scripts: &'c BTreeMap<String, BTreeSet<Reads>>,
    pieces: Pieces<'c>,
    /// The code after the change with its pieces, where it is compiled.
    after: Option<(&'c Links, Pieces<'c>)>,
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
    /// The tests that it adds.
    new: BTreeSet<Test>,
    /// The tests that were not compiled where the index was made, by their packages.
    left_out: BTreeMap<String, BTreeSet<Test>>,
    /// The packages all of whose tests run, each with why.
    whole: BTreeMap<String, String>,
    /// The test programs of which the same holds.
    programs: BTreeMap<String, String>,
    /// The files that it changes and that are neither built nor named by any code.
    unread: Vec<String>,
}

impl Tests {
    /// The tests that the change from its commit to the files of `tree` in `clone` can affect, by `record`, what each of them
    /// ran there, where there is one, and by `after`, the list of `tree`. Without that one nobody knows what the names of the
    /// code mean after the change, and the tests of each crate that it changes run with those of all that use it.
    pub(crate) fn picked(
        &self,
        clone: &Path,
        tree: &Sha,
        (record, after): (Option<&Record>, Option<&Tests>),
        runner: &dyn CommandRunner,
    ) -> Result<Affected, RunError> {
        let links = &self.links;
        // What a list lacks would be taken for what is gone.
        let after = after.filter(|after| after.lacks.is_empty());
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
        let changes_code = read.iter().any(|file| file.ends_with(".rs"));
        let manifests = Manifests::files(links);
        let before = manifests
            .iter()
            .filter(|file| changes_code && *file != LOCK);
        let before = files.texts(before.map(String::as_str))?;
        let builds = manifests.iter().any(|file| read.contains(file.as_str()));
        if builds {
            read.extend(manifests.iter().map(String::as_str));
        }
        let (was, now_texts) = (files.texts(read.iter().copied())?, now.texts(read)?);
        let manifests = builds.then(|| Manifests::of(links, &was, &now_texts));
        let sides = Sides {
            of_packages: Sides::of_packages(links, &before),
            host: Manifests::for_the_host(links, &before),
            manifests: manifests.flatten(),
            was,
            now: now_texts,
        };
        let left_out = after.map_or(&self.left_out, |after| &after.left_out);
        let mut affected = Affected {
            since: self.commit.clone(),
            head: tree.clone(),
            picked: Picked::All(String::new()),
            known: after.map_or(links, |after| &after.links).tests(),
            recorded: record.is_some(),
            left_out: left_out.iter().map(|one| (one.clone(), None)).collect(),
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
            pieces: Pieces::of(links),
            after: after.map(|after| (&after.links, Pieces::of(&after.links))),
            ids: &now_ids,
            sides: &sides,
            found: Found::default(),
        };
        change.take(&differing);
        change.compare();
        let files: BTreeSet<&str> =
            left_out.iter().map(|(file, _)| file.as_str()).collect();
        let left_out = change.left_out(left_out, &now.texts(files)?);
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
        affected.picked =
            change
                .found
                .picked(links, record, after.map(|after| &after.links));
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

impl<'c> Pieces<'c> {
    fn of(links: &'c Links) -> Pieces<'c> {
        let mut pieces: BTreeMap<&str, Vec<(u32, &Piece)>> = BTreeMap::new();
        for (number, piece) in links.numbered() {
            pieces.entry(&piece.file).or_default().push((number, piece));
        }
        Pieces(pieces)
    }

    fn of_file(&self, file: &str) -> &[(u32, &'c Piece)] {
        self.0.get(file).map_or(&[], Vec::as_slice)
    }

    /// Those of `file` on any of the `lines`: those that end there, else the innermost one around them.
    fn on(&self, file: &str, lines: &[RangeInclusive<u32>]) -> BTreeSet<u32> {
        let pieces = self.of_file(file);
        let on = lines.iter().flat_map(|lines| {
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
        });
        on.collect()
    }
}

/// What the compiler met.
trait Met {
    /// The tests.
    fn tests(&self) -> BTreeSet<Test>;

    /// Whether one of the pieces `numbers` is a test.
    fn has_test(&self, numbers: &BTreeSet<u32>) -> bool;

    /// What the names in each piece mean, by its package and name; several where it is written for several types alike.
    fn meant(&self) -> BTreeMap<(&str, &str), Vec<u64>>;
}

impl Met for Links {
    fn tests(&self) -> BTreeSet<Test> {
        self.pieces.iter().filter_map(Piece::as_test).collect()
    }

    fn has_test(&self, numbers: &BTreeSet<u32>) -> bool {
        let mut pieces = numbers.iter().filter_map(|number| self.piece(*number));
        pieces.any(|piece| piece.test.is_some())
    }

    fn meant(&self) -> BTreeMap<(&str, &str), Vec<u64>> {
        let mut meant: BTreeMap<(&str, &str), Vec<u64>> = BTreeMap::new();
        for piece in &self.pieces {
            let own = meant.entry((&piece.package, &piece.name)).or_default();
            own.push(piece.means);
        }
        for own in meant.values_mut() {
            own.sort_unstable();
        }
        meant
    }
}

impl Sides {
    /// The manifests of the packages of `links` in `texts`, each by its folder.
    fn of_packages(links: &Links, texts: &Texts) -> BTreeMap<String, Value> {
        let read = links.packages.keys().filter_map(|folder| {
            let manifest = texts.get(&Ids::led(folder, MANIFEST)?)?.parse().ok()?;
            Some((folder.clone(), Value::Table(manifest)))
        });
        read.collect()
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
            let home = links.home_of(file);
            if is_new && home.is_none_or(|(folder, _)| folder.is_empty()) {
                return Some(format!("`{file}` is new, and no list has its tests"));
            }
            let own = home.and_then(|(folder, _)| Ids::led(folder, MANIFEST));
            let is_for_host = own.is_some_and(|own| self.host.contains(&own));
            // What a project's settings name beside cargo's own folders counts as code here: more tests run by that.
            let is_test = || TestFiles::default().hold(file);
            if file.ends_with(".rs") && is_for_host && !is_test() {
                return Some(format!(
                    "`{file}` differs, code that runs as other code is compiled"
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
                (was, _) if self.is_met(file) => {
                    self.whole_crate(file, &format!("`{file}` does not read"));
                    both.insert(*file, (was.unwrap_or_default(), Parts::default()));
                }
                _ => {}
            }
        }
        for (file, (was, now)) in &both {
            for one in was.against(now) {
                self.take_part(file, &one);
            }
            // Where the change is compiled, the code says what it means by a name.
            let mut imports = was.imports.symmetric_difference(&now.imports);
            let is_compiled = self.after.is_some();
            if imports.any(|import| !is_compiled || import.is_for_some()) {
                self.whole_crate(file, &format!("a `use` in `{file}` differs"));
            }
        }
    }

    /// Whether the compiler met anything in `file`, on either side.
    fn is_met(&self, file: &str) -> bool {
        let after = self.after.as_ref().map(|(_, pieces)| pieces);
        let mut sides = [Some(&self.pieces), after].into_iter().flatten();
        sides.any(|pieces| !pieces.of_file(file).is_empty())
    }

    /// Takes in the pieces whose names mean something else after the change, or that are gone.
    fn compare(&mut self) {
        let Some((after, _)) = &self.after else {
            return;
        };
        let (was, now) = (self.links.meant(), after.meant());
        let turned = self.links.numbered().filter(|(_, piece)| {
            let name = (piece.package.as_str(), piece.name.as_str());
            was.get(&name) != now.get(&name)
        });
        self.found.changed.extend(turned.map(|(number, _)| number));
        let known = self.links.tests();
        let new = after
            .tests()
            .into_iter()
            .filter(|test| !known.contains(test));
        self.found.new.extend(new);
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
        let manifest = self.sides.of_packages.get(home);
        below.next() == Some(EXAMPLES)
            && !self.is_met(file)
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

    /// Runs all tests that the crate of `file` can affect: those of its program where it is one of tests, which no other code
    /// uses, else those of its package and of all that use it.
    fn whole_crate(&mut self, file: &str, what: &str) {
        match self.program(file) {
            Some(program) => {
                let why = format!("All tests of the program {program}: {what}.");
                self.found.programs.entry(program).or_insert(why);
            }
            None => self.whole(file, what),
        }
    }

    /// The test program that alone holds the code of `file`.
    fn program(&self, file: &str) -> Option<String> {
        let (folder, package) = self.links.home_of(file)?;
        let below = file.strip_prefix(folder)?.trim_start_matches('/');
        let name = below.strip_prefix("tests/")?.split('/').next()?;
        let name = name.strip_suffix(".rs").unwrap_or(name);
        let begins = [format!("tests/{name}.rs"), format!("tests/{name}/main.rs")];
        let is_one = begins.iter().any(|begins| {
            let begins = Ids::led(folder, begins);
            begins.is_some_and(|begins| {
                self.ids.0.contains_key(&begins) || self.is_met(&begins)
            })
        });
        let own = format!("{} ", name.replace('-', "_"));
        let after = self.after.as_ref().map(|(_, pieces)| pieces);
        let mut met = [Some(&self.pieces), after]
            .into_iter()
            .flatten()
            .flat_map(|pieces| pieces.of_file(file));
        let is_own = met.all(|(_, piece)| piece.name.starts_with(&own));
        (is_one && is_own).then(|| format!("{package}::{name}"))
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
        let home = self.links.home_of(file);
        let below = home.and_then(|(folder, _)| file.strip_prefix(folder));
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

    /// Takes in a part of `file` that differs.
    fn take_part(&mut self, file: &str, part: &Differs<'_>) {
        let key = part.key;
        let on = self.pieces.on(file, &part.was);
        let had_test = self.links.has_test(&on);
        let after = self.after.as_ref();
        let after = after.map(|(links, pieces)| (links, pieces.on(file, &part.is)));
        match part.now {
            Now::Gone if after.is_none() => {
                let of_tests = on.iter().filter(|number| {
                    let piece = self.links.piece(**number);
                    piece.is_some_and(|piece| piece.test.is_some())
                });
                self.found.gone.extend(of_tests);
            }
            // It is new, or the compiler left it out where the index was made.
            Now::Test
                if !had_test
                    && !after.as_ref().is_some_and(|(links, on)| links.has_test(on)) =>
            {
                let test = self.test(file, key);
                self.found.new.extend(test);
            }
            Now::Gone | Now::Test | Now::There => {}
        }
        let is_compiled = after.is_some();
        let is_met = !on.is_empty() || after.is_some_and(|(_, on)| !on.is_empty());
        self.found.changed.extend(on);
        let is_told = match &key.kind {
            // Its items are parts of their own.
            Kind::Module => is_compiled && (part.was.is_empty() || part.now == Now::Gone),
            Kind::Rest => false,
            // No code calls a test: one that is compiled on neither side runs itself alone.
            _ if part.was_test && part.now != Now::There && (is_compiled || !is_met) => {
                true
            }
            _ if is_compiled && is_met => true,
            Kind::Item if !is_met => is_compiled && part.now == Now::Test,
            Kind::Empty => is_compiled && self.is_met(file) && !part.is_for_some,
            Kind::Item => part.is_alone,
            Kind::Call => {
                // Nothing tells the names of the tests that it makes.
                if !is_compiled && (had_test || !is_met) {
                    let why = format!(
                        "`{}!` in `{file}` differs, which may make tests, and the change is not compiled",
                        key.name
                    );
                    self.found.all.get_or_insert(why);
                }
                false
            }
        };
        if !is_told {
            let what = match key.kind {
                Kind::Rest | Kind::Item => format!("`{}` in `{file}` differs", key.name),
                Kind::Module => format!("`mod {}` in `{file}` differs", key.name),
                Kind::Call => format!("`{}!` in `{file}` differs", key.name),
                Kind::Empty => format!("an `impl` in `{file}` differs"),
            };
            self.whole_crate(file, &what);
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
        let after = self.after.as_ref().map(|(_, pieces)| pieces);
        let known = [Some(&self.pieces), after]
            .into_iter()
            .flatten()
            .flat_map(|pieces| pieces.of_file(file))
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

/// Whether a test runs what is looked for.
enum Runs<'r> {
    /// It does.
    Sure,
    /// By the code, and by what it ran where that is known.
    By(Option<(&'r HashSet<u32>, &'r Ran<'r>)>),
}

/// Code by its tests.
trait Reached {
    /// The tests that reach one of the pieces `ends`; `told` says what is known of each before.
    fn reaching<'r>(
        &self,
        ends: &BTreeSet<u32>,
        told: impl Fn(&Piece, &Test) -> Runs<'r>,
    ) -> BTreeSet<Test>;
}

impl Reached for Links {
    fn reaching<'r>(
        &self,
        ends: &BTreeSet<u32>,
        told: impl Fn(&Piece, &Test) -> Runs<'r>,
    ) -> BTreeSet<Test> {
        let ways = Ways::of(self, ends.iter().copied());
        let mut seen = vec![0; self.pieces.len()];
        let tests = self.numbered().filter_map(|(number, piece)| {
            let test = piece.as_test()?;
            let runs = match told(piece, &test) {
                Runs::Sure => true,
                Runs::By(ran) => {
                    let mark = ways.walk(number, ran, ends, &mut seen);
                    let mut met = ends.iter().map(|end| seen.get(*end as usize));
                    met.any(|seen| seen == Some(&mark))
                }
            };
            runs.then_some(test)
        });
        tests.collect()
    }
}

impl Found {
    fn picked(
        self,
        links: &Links,
        record: Option<&Record>,
        after: Option<&Links>,
    ) -> Picked {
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
        let ran = record.map(|record| record.among(links));
        let mut tests = self.new;
        let left_out = self.left_out.into_iter();
        for (package, own) in left_out {
            let is_above = above.contains(&package);
            let runs = own.into_iter();
            let runs =
                runs.filter(|test| is_above || self.programs.contains_key(&test.program));
            tests.extend(runs);
        }
        let runs = links.reaching(&self.changed, |piece, test| {
            if above.contains(&piece.package) || self.programs.contains_key(&test.program)
            {
                return Runs::Sure;
            }
            let ran = ran.as_ref();
            Runs::By(ran.and_then(|ran| Some((ran.by(test)?, ran))))
        });
        let gone = self.gone.iter().filter_map(|number| links.piece(*number));
        let gone: BTreeSet<Test> = gone.filter_map(Piece::as_test).collect();
        let there = after.map(Met::tests);
        tests.extend(runs.into_iter().filter(|test| {
            let is_there = there.as_ref().is_none_or(|there| there.contains(test));
            is_there && !gone.contains(test)
        }));
        if let Some(after) = after {
            // Whoever names a new piece means something else by a name, or is new. One that stands for a trait's item is run
            // without a name.
            let known = links.meant();
            let new = after.numbered().filter(|(_, piece)| {
                let name = (piece.package.as_str(), piece.name.as_str());
                piece.stands_for.is_some() && !known.contains_key(&name)
            });
            let new = new.map(|(number, _)| number).collect();
            tests.extend(after.reaching(&new, |_, _| Runs::By(None)));
        }
        Picked::Some {
            tests: tests.into_iter().collect(),
            whole: self
                .whole
                .into_values()
                .chain(self.programs.into_values())
                .collect(),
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
