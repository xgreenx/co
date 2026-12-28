//! The tests of a commit, each with a digest of all that it can run: of two commits it tells which tests are affected.

use crate::{
    dependencies::{
        Dependencies,
        Features,
    },
    links::{
        Links,
        Piece,
        StandsFor,
    },
    loose::{
        Import,
        Loose,
        Page,
    },
    texts::{
        Files,
        Ids,
    },
};
use co_core::{
    RunError,
    Sha,
};
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
    HashMap,
    HashSet,
};

/// The versions of all packages.
const LOCK: &str = "Cargo.lock";
/// The variable by which code finds the files of its package.
const HOME: &str = "CARGO_MANIFEST_DIR";
/// How the macros begin that take in a file as the code is compiled.
const INCLUDES: &str = "include_";
/// The type by which code reads the manifests of the whole workspace, and by them each package.
const WORKSPACE: &str = "MetadataCommand";
/// The file of a package's build script.
const SCRIPT: &str = "build.rs";
/// What stands beside the packages and is read by people alone, or by git.
const TEXTS: [&str; 3] = ["README.md", "CHANGELOG.md", ".gitignore"];
/// The folder of the same.
const CHANGES: &str = "changes/";

/// The tests of a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Tests {
    /// The commit.
    commit: Sha,
    /// They, by their programs and names: each with the digest of all code that it can run.
    tests: BTreeMap<Test, Digest>,
    /// The packages, by their names.
    packages: BTreeMap<String, Package>,
    /// The files by which everything is built or run, or whose readers nothing tells, each with what it holds.
    for_all: BTreeMap<String, String>,
    /// The tests that the compiler left out, as code for another system, by file and name.
    pub(crate) left_out: BTreeSet<(String, String)>,
    /// Why some of the tests or of what they run is not here, a sentence each.
    pub(crate) lacks: Vec<String>,
}

/// A package of the repository.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Package {
    /// The packages that its code uses.
    uses: BTreeSet<String>,
    /// The packages that its tests use.
    tests_use: BTreeSet<String>,
    /// What it holds beside its pieces of code, by a name that a reader knows, each with a digest or an id.
    beside: BTreeMap<String, String>,
}

/// A test.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", from = "String")]
pub struct Test {
    /// Its program, as nextest names it.
    pub program: String,
    /// Its name there.
    pub name: String,
}

impl From<Test> for String {
    fn from(test: Test) -> String {
        format!("{} {}", test.program, test.name)
    }
}

impl From<String> for Test {
    fn from(text: String) -> Test {
        let (program, name) = text.split_once(' ').unwrap_or((&text, ""));
        Test {
            program: program.to_owned(),
            name: name.to_owned(),
        }
    }
}

/// What stands for code: two that differ have another one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "String", from = "String")]
struct Digest(u128);

impl From<Digest> for String {
    fn from(Digest(number): Digest) -> String {
        format!("{number:032x}")
    }
}

impl From<String> for Digest {
    /// A text that is no digest gives that of nothing, which no test has.
    fn from(text: String) -> Digest {
        Digest(u128::from_str_radix(&text, 16).unwrap_or_default())
    }
}

impl Digest {
    fn of<T: AsRef<str>>(parts: impl IntoIterator<Item = T>) -> Digest {
        let mut hash = Sha256::new();
        for part in parts {
            let part = part.as_ref();
            hash.update(part.len().to_le_bytes());
            hash.update(part);
        }
        let hash = hash.finalize();
        let half = hash.first_chunk().copied().map_or(0, u128::from_be_bytes);
        Digest(half)
    }

    /// That of both, in whatever order they come.
    fn with(self, Digest(other): Digest) -> Digest {
        Digest(self.0.wrapping_add(other))
    }
}

/// The tests that a change can affect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Affected {
    /// The commit that the change is held against.
    pub since: Sha,
    /// The change's last commit.
    pub head: Sha,
    /// They.
    pub picked: Picked,
    /// How many tests there are.
    pub all: usize,
    /// The tests that the compiler left out where the index was made, by file and name: whether one is affected is not
    /// known.
    pub left_out: Vec<(String, String)>,
}

/// Which tests a change can affect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picked {
    /// Every one: why, in one sentence.
    All(String),
    /// These, with why all tests of some packages are among them, a sentence each.
    Some {
        /// They.
        tests: Vec<Test>,
        /// Why.
        whole: Vec<String>,
    },
}

/// What differs between the two.
trait Differs {
    /// A name under which they do not hold the same.
    fn differs(&self, other: &Self) -> Option<String>;
}

impl Differs for BTreeMap<String, String> {
    fn differs(&self, other: &Self) -> Option<String> {
        let mut names = self.keys().chain(other.keys());
        names
            .find(|name| self.get(*name) != other.get(*name))
            .cloned()
    }
}

impl Tests {
    /// Those of `links`, the code of the commit of `files`, of which the compiler read `code`.
    pub(crate) fn of<'f>(
        links: &Links,
        files: &Files<'_>,
        code: impl Iterator<Item = &'f String>,
        features: &Features,
    ) -> Result<Tests, RunError> {
        let code: BTreeSet<&str> = code.map(String::as_str).collect();
        let ids = files.ids()?;
        let is_named = |file: &str, name: &str| file.rsplit('/').next() == Some(name);
        let said = ids
            .0
            .keys()
            .map(String::as_str)
            .filter(|file| *file == LOCK || is_named(file, SCRIPT));
        let texts = files.texts(code.iter().copied().chain(said))?;
        let mut pieces: BTreeMap<&str, Vec<(u32, &Piece)>> = BTreeMap::new();
        for (number, piece) in links.numbered() {
            pieces.entry(&piece.file).or_default().push((number, piece));
        }
        let mut made = Making {
            links,
            names: Names::of(links),
            ids,
            included: BTreeSet::new(),
            read: HashMap::new(),
            texts: vec![Vec::new(); links.pieces.len()],
            beside: BTreeMap::new(),
        };
        let mut pages = Vec::new();
        for (file, text) in texts
            .iter()
            .filter(|(file, _)| code.contains(file.as_str()))
        {
            let own = pieces.remove(file.as_str()).unwrap_or_default();
            let page = Page::of(text, &own);
            made.take(file, &page);
            pages.push((file, page));
        }
        for (file, page) in &pages {
            made.find_included(file, page);
        }
        for (file, text) in texts.iter().filter(|(file, _)| is_named(file, SCRIPT)) {
            made.take_script(file, text);
        }
        let lacks = made.take_dependencies(texts.get(LOCK), features);
        let mut for_all = BTreeMap::new();
        for (file, id) in &made.ids.0 {
            let is_text = TEXTS.contains(&file.as_str()) || file.starts_with(CHANGES);
            // No test calls a build script, though all of its package runs with what it made.
            let is_script = is_named(file, SCRIPT);
            if is_text || file == LOCK || code.contains(file.as_str()) && !is_script {
                continue;
            }
            // A package in the root folder shares its manifest with the workspace.
            match links.home_of(file) {
                Some((folder, _))
                    if !folder.is_empty() && made.included.contains(file) => {}
                Some((folder, package)) if !folder.is_empty() => {
                    let beside = made.beside.entry(package).or_default();
                    beside.insert(format!("`{file}`"), id.clone());
                }
                _ => {
                    for_all.insert(file.clone(), id.clone());
                }
            }
        }
        let tests = made.tests();
        let [used, tests_use] = links.used_packages();
        let named = |of: Option<&BTreeSet<&str>>| {
            let of = of.into_iter().flatten();
            of.map(|package| (*package).to_owned()).collect()
        };
        let packages = links.packages.values().map(|package| {
            let name = package.as_str();
            let beside = made.beside.remove(name).unwrap_or_default();
            let package = Package {
                uses: named(used.get(name)),
                tests_use: named(tests_use.get(name)),
                beside,
            };
            (name.to_owned(), package)
        });
        Ok(Tests {
            commit: files.commit.clone(),
            tests,
            packages: packages.collect(),
            for_all,
            left_out: BTreeSet::new(),
            lacks: lacks.into_iter().collect(),
        })
    }

    /// The tests that a change can affect which began at the commit of `before`.
    pub(crate) fn affected(&self, before: Option<&Tests>, since: &Sha) -> Affected {
        Affected {
            since: before.map_or(since, |before| &before.commit).clone(),
            head: self.commit.clone(),
            picked: self.picked(before),
            all: self.tests.len(),
            left_out: self.left_out.iter().cloned().collect(),
        }
    }

    fn picked(&self, before: Option<&Tests>) -> Picked {
        let Some(before) = before else {
            return Picked::All(
                "no commit before it has a list of its tests to hold it against"
                    .to_owned(),
            );
        };
        if let Some(lacks) = self.lacks.iter().chain(&before.lacks).next() {
            return Picked::All(format!("the index is not whole: {lacks}"));
        }
        if let Some(file) = self.for_all.differs(&before.for_all) {
            return Picked::All(format!(
                "`{file}` differs, by which everything is built or run or whose readers are not known"
            ));
        }
        let nothing = Package::default();
        let mut whole = Vec::new();
        let mut open = Vec::new();
        for (name, package) in &self.packages {
            let was = before.packages.get(name).unwrap_or(&nothing);
            if let Some(what) = package.beside.differs(&was.beside) {
                whole.push(format!(
                    "All tests of {name} and of the packages that use it: {what} differs, and nothing tells who reads it."
                ));
                open.push(name.as_str());
            }
        }
        let using = |used: &str, by: fn(&Package) -> &BTreeSet<String>| -> Vec<&str> {
            let all = self.packages.iter();
            let using = all.filter(|(_, package)| by(package).contains(used));
            using.map(|(name, _)| name.as_str()).collect()
        };
        let mut above = BTreeSet::new();
        while let Some(package) = open.pop() {
            if above.insert(package) {
                open.extend(using(package, |package| &package.uses));
            }
        }
        // Nobody uses a test, so what stands above a package stands above no other by it.
        let by_tests: Vec<&str> = above
            .iter()
            .flat_map(|package| using(package, |package| &package.tests_use))
            .collect();
        above.extend(by_tests);
        let tests = self.tests.iter().filter(|(test, digest)| {
            let package = test.program.split("::").next().unwrap_or_default();
            above.contains(package) || before.tests.get(*test) != Some(*digest)
        });
        Picked::Some {
            tests: tests.map(|(test, _)| test.clone()).collect(),
            whole,
        }
    }

    pub(crate) fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    pub(crate) fn read(bytes: &[u8]) -> serde_json::Result<Tests> {
        serde_json::from_slice(bytes)
    }
}

/// The tests in the making.
struct Making<'l> {
    links: &'l Links,
    names: Names<'l>,
    ids: Ids,
    /// The files that code takes in as it is compiled: a change of one is that code's.
    included: BTreeSet<String>,
    /// The digest of the files at each path that code names.
    read: HashMap<String, Digest>,
    /// What each piece is by its text: its lines, and what stands outside of it and holds for it.
    texts: Vec<Vec<String>>,
    /// What each package holds beside its pieces.
    beside: BTreeMap<&'l str, BTreeMap<String, String>>,
}

/// The names of the pieces: whom the code means by one of them, the compiler tells.
struct Names<'l> {
    /// Those of crates and modules.
    around: HashSet<&'l str>,
    /// The last ones.
    own: HashSet<&'l str>,
}

impl<'l> Names<'l> {
    fn of(links: &'l Links) -> Names<'l> {
        let mut names = Names {
            around: ["crate", "self", "super"].into(),
            own: HashSet::new(),
        };
        for piece in &links.pieces {
            let own = piece.name.trim_end_matches(['(', ')', '.', '#', '!']);
            names.own.extend(own.rsplit(['/', ' ', '#']).next());
            names
                .around
                .extend(piece.name.split([' ', '/']).rev().skip(1));
        }
        names
    }

    /// Whether `path` leads to a piece.
    fn know(&self, path: &str) -> bool {
        // The attributes stand before it.
        let path = path.rsplit(']').next().unwrap_or(path).trim();
        let first = path.split("::").next().unwrap_or(path);
        let last = path.rsplit("::").next().unwrap_or(path);
        self.around.contains(first) && self.own.contains(last)
    }
}

/// A text of the code as a path.
trait Leads {
    /// Whether it leads out of its folder to something that it names: `..` alone is what code looks for in other paths.
    fn leads(&self) -> bool;

    /// Whether it names anything, but for the folders that it leads through.
    fn is_named(&self) -> bool;
}

impl Leads for str {
    fn leads(&self) -> bool {
        self.contains("../") && self.is_named()
    }

    fn is_named(&self) -> bool {
        self.split('/').any(|part| !["", ".", ".."].contains(&part))
    }
}

/// Code by its words.
trait Words {
    fn words(&self) -> impl Iterator<Item = &str>;

    fn has(&self, name: &str) -> bool {
        self.words().any(|word| word == name)
    }
}

impl Words for str {
    fn words(&self) -> impl Iterator<Item = &str> {
        self.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
    }
}

impl<'l> Making<'l> {
    fn add(&mut self, piece: u32, text: String) {
        if let Some(own) = self.texts.get_mut(piece as usize) {
            own.push(text);
        }
    }

    /// Takes in what `page`, the text of `file`, says of each piece, and what it says of none.
    fn take(&mut self, file: &str, page: &Page<'_>) {
        let home = self.links.home_of(file);
        let package = home.map(|(_, package)| package);
        let beside = file.rsplit_once('/').map_or("", |(folder, _)| folder);
        for (number, lines) in &page.own {
            lines
                .iter()
                .for_each(|line| self.add(*number, (*line).to_owned()));
            let has = |word: &str| lines.iter().any(|line| line.contains(word));
            let (finds_home, includes) = (has(HOME), has(INCLUDES));
            let folder = home.map_or("", |(folder, _)| folder);
            let is_script = file.rsplit('/').next() == Some(SCRIPT);
            if has(WORKSPACE)
                && let Some(all) = self.read("", false)
            {
                self.add(*number, all.into());
            }
            // Between two quotes stands a text.
            let texts = lines
                .iter()
                .flat_map(|line| line.split('"').skip(1).step_by(2));
            let (out, within): (Vec<&str>, Vec<&str>) =
                texts.partition(|text| text.leads() || finds_home && text.contains(".."));
            if finds_home && out.is_empty() {
                let own = self
                    .ids
                    .below(folder)
                    .filter(|(file, _)| !file.ends_with(".rs"));
                let own = Digest::of(own.flat_map(|(file, id)| [file, id]));
                self.add(*number, own.into());
            }
            let led = out.iter().flat_map(|path| {
                [(folder, finds_home), (beside, false)]
                    .map(|(from, nearest)| (Ids::led(from, path), nearest))
            });
            for (to, nearest) in led {
                if let Some(read) = to.and_then(|to| self.read(&to, nearest)) {
                    self.add(*number, read.into());
                }
            }
            for path in out.iter().chain(&within).filter(|_| includes && !is_script) {
                let file = Ids::led(beside, path);
                let file = file.and_then(|file| self.ids.0.get_key_value(&file));
                if let Some((file, id)) =
                    file.map(|(file, id)| (file.clone(), id.clone()))
                {
                    self.add(*number, id);
                    self.included.insert(file);
                }
            }
        }
        let words: BTreeMap<u32, HashSet<&str>> = page
            .own
            .iter()
            .map(|(number, own)| {
                (*number, own.iter().flat_map(|line| line.words()).collect())
            })
            .collect();
        for loose in &page.loose {
            let text = match loose {
                Loose::Import(import) if self.names.know(&import.path) => continue,
                Loose::Import(import) if !import.public => {
                    self.import(&words, import);
                    continue;
                }
                Loose::Import(import) => &import.path,
                Loose::Head(head) => {
                    let links = self.links;
                    let of = links.numbered().filter(|(_, piece)| {
                        Some(piece.package.as_str()) == package && piece.is_type_in(head)
                    });
                    let of: Vec<u32> = of.map(|(number, _)| number).collect();
                    if !of.is_empty() {
                        of.into_iter().for_each(|of| self.add(of, head.clone()));
                        continue;
                    }
                    head
                }
                Loose::Other(text) => text,
            };
            if let Some(package) = package {
                let beside = self.beside.entry(package).or_default();
                let digest = String::from(Digest::of([text]));
                beside.insert(format!("`{text}` in `{file}`"), digest);
            }
        }
    }

    /// Adds to each piece of `page`, the text of `file`, the files taken in by other code to which a text of it leads from
    /// the folder of its package, where its tests run: they may read one there too.
    fn find_included(&mut self, file: &str, page: &Page<'_>) {
        let folder = self.links.home_of(file).map_or("", |(folder, _)| folder);
        let mut found = Vec::new();
        for (number, lines) in &page.own {
            let texts = lines
                .iter()
                .flat_map(|line| line.split('"').skip(1).step_by(2));
            for path in texts.filter(|text| text.is_named()) {
                let Some(to) = Ids::led(folder, path) else {
                    continue;
                };
                let below = self.ids.below(&to);
                let below = below.filter(|(file, _)| self.included.contains(*file));
                found.extend(below.map(|(_, id)| (*number, id.clone())));
            }
        }
        for (number, id) in found {
            self.add(number, id);
        }
    }

    /// Takes in what `script`, the text of the build script `file`, reads by its texts: nothing tells what it makes of that,
    /// so all of its package runs with it. Its package's own Rust files are left to the
    /// index: one that wrote code from them, and no name or digest of them alone, would be missed.
    fn take_script(&mut self, file: &str, script: &str) {
        let Some((folder, package)) = self.links.home_of(file) else {
            return;
        };
        for path in script.split('"').skip(1).step_by(2) {
            let to = path.is_named().then(|| Ids::led(folder, path)).flatten();
            let Some(to) = to else {
                continue;
            };
            let below = self.ids.below(&to).filter(|(file, _)| {
                !file.ends_with(".rs") || !file.starts_with(&format!("{folder}/"))
            });
            let mut below = below.peekable();
            if below.peek().is_some() {
                let read = Digest::of(below.flat_map(|(file, id)| [file, id]));
                let beside = self.beside.entry(package).or_default();
                beside.insert(format!("`{to}`, which `{file}` reads,"), read.into());
            }
        }
    }

    /// Takes in what each package is built with, by the text of the lock file and the features of the build; why, where that does
    /// not tell.
    fn take_dependencies(
        &mut self,
        lock: Option<&String>,
        features: &Features,
    ) -> Option<String> {
        let Some(lock) = lock else {
            return Some(format!("there is no `{LOCK}`"));
        };
        let dependencies = match Dependencies::read(lock, features) {
            Ok(dependencies) => dependencies,
            Err(error) => {
                return Some(format!("`{LOCK}` does not read: {}", error.message()));
            }
        };
        let links = self.links;
        for (package, parts) in dependencies.of_ours() {
            let known = links.packages.values().find(|name| *name == package);
            if let Some(package) = known {
                let beside = self.beside.entry(package).or_default();
                let what = "what cargo builds it with".to_owned();
                beside.insert(what, Digest::of(parts).into());
            }
        }
        None
    }

    /// Adds `import`, a name of another package's, to the pieces there that write it; to all where none does, as the methods
    /// of a trait are called without its name.
    fn import(&mut self, words: &BTreeMap<u32, HashSet<&str>>, import: &Import) {
        let naming = words
            .iter()
            .filter(|(_, words)| words.contains(import.name.as_str()));
        let mut naming: Vec<u32> = naming.map(|(number, _)| *number).collect();
        if naming.is_empty() {
            naming.extend(words.keys());
        }
        for number in naming {
            self.add(number, format!("{} {}", import.name, import.path));
        }
    }

    /// The digest of the files at `path`, a file or a folder; where nothing stands there, none, or by `nearest` that of the
    /// first folder above that holds something.
    fn read(&mut self, path: &str, nearest: bool) -> Option<Digest> {
        let mut path = path;
        loop {
            if let Some(read) = self.read.get(path) {
                return Some(*read);
            }
            let mut below = self.ids.below(path).peekable();
            if below.peek().is_some() {
                let below = below.filter(|(file, _)| !file.starts_with(CHANGES));
                let read = Digest::of(below.flat_map(|(file, id)| [file, id]));
                self.read.insert(path.to_owned(), read);
                return Some(read);
            }
            if !nearest || path.is_empty() {
                return None;
            }
            path = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        }
    }

    /// The tests, each with the digest of all that it can run.
    fn tests(&mut self) -> BTreeMap<Test, Digest> {
        let links = self.links;
        let named = |number: &u32| {
            let piece = links.piece(*number);
            piece.map_or("", |piece| piece.name.as_str())
        };
        let mut digests = Vec::with_capacity(links.pieces.len());
        for ((_, piece), text) in links.numbered().zip(&self.texts) {
            // Whom it uses says what a name in its text means.
            let mut uses: Vec<&str> = piece.uses.iter().map(named).collect();
            let mut by_trait: Vec<&str> = piece.by_trait.iter().map(named).collect();
            uses.sort_unstable();
            by_trait.sort_unstable();
            let parts = [piece.package.as_str(), piece.name.as_str(), ""].into_iter();
            let parts = parts.chain(text.iter().map(String::as_str)).chain([""]);
            let parts = parts.chain(uses).chain([""]).chain(by_trait);
            digests.push(Digest::of(parts));
            if let Some(StandsFor { of: None, needs }) = &piece.stands_for
                && needs.is_empty()
            {
                let beside = self.beside.entry(&piece.package).or_default();
                let what = format!(
                    "`{}` for a type that has no name here, in `{}`,",
                    piece.called(),
                    piece.file
                );
                let digest = Digest::of(text);
                let known = beside.entry(what).or_default();
                known.push_str(&String::from(digest));
            }
        }
        let ways = Ways::of(links);
        let mut seen = vec![0; links.pieces.len()];
        let tests = links.numbered().filter_map(|(number, piece)| {
            let test = Test {
                program: piece.test.clone()?,
                name: piece.called(),
            };
            Some((test, ways.below(number, &digests, &mut seen)))
        });
        tests.collect()
    }
}

impl Piece {
    /// Whether it is a type or a trait that `head`, the first lines of an `impl`, names.
    fn is_type_in(&self, head: &str) -> bool {
        let name = self.name.strip_suffix('#');
        let name = name.and_then(|name| name.rsplit(['/', ' ']).next());
        name.is_some_and(|name| head.has(name))
    }
}

/// What a test may run.
struct Ways<'l> {
    links: &'l Links,
    /// What each piece uses, by a trait too: a tree of each would make the way of every test several times as long.
    uses: Vec<Vec<u32>>,
    /// What stands for each item of a trait.
    stand: HashMap<u32, Vec<u32>>,
    /// What stands for the items of other repositories' traits, by a type that each needs: they call it, as a `drop`.
    outside: HashMap<u32, Vec<u32>>,
}

/// The way of one test.
struct Way<'s> {
    /// The mark of the test.
    mark: u32,
    /// The last test that met each piece.
    seen: &'s mut [u32],
    /// What is met and not looked at, each piece once.
    open: Vec<u32>,
    /// What waits for a type.
    waits: HashMap<u32, Vec<u32>>,
}

impl Way<'_> {
    /// Meets `number`, unless it did.
    fn meet(&mut self, number: u32) {
        if let Some(seen) = self.seen.get_mut(number as usize)
            && *seen != self.mark
        {
            *seen = self.mark;
            self.open.push(number);
        }
    }

    /// Meets `stands`, code for a trait's item, where all types that it needs are met; else it waits for one of them.
    fn offer(&mut self, stands: u32, links: &Links) {
        let needs = links
            .piece(stands)
            .and_then(|piece| piece.stands_for.as_ref());
        let mut needs = needs.into_iter().flat_map(|stands_for| &stands_for.needs);
        match needs.find(|on| self.seen.get(**on as usize) != Some(&self.mark)) {
            Some(on) => self.waits.entry(*on).or_default().push(stands),
            None => self.meet(stands),
        }
    }
}

impl<'l> Ways<'l> {
    fn of(links: &'l Links) -> Ways<'l> {
        let uses = links.pieces.iter().map(|piece| {
            let all = piece.uses.iter().chain(&piece.by_trait);
            all.copied().collect()
        });
        let mut ways = Ways {
            links,
            uses: uses.collect(),
            stand: HashMap::new(),
            outside: HashMap::new(),
        };
        for (number, piece) in links.numbered() {
            match &piece.stands_for {
                Some(StandsFor { of: Some(of), .. }) => {
                    ways.stand.entry(*of).or_default().push(number);
                }
                Some(StandsFor { of: None, needs }) => {
                    if let Some(on) = needs.first() {
                        ways.outside.entry(*on).or_default().push(number);
                    }
                }
                None => {}
            }
        }
        ways
    }

    /// The digest of `test` with all that it may run, by `digests`, that of each piece. What stands for a trait's item
    /// counts where the test calls the item by the trait and also reaches the types that it needs. `seen` holds the last
    /// test that met each piece.
    fn below(&self, test: u32, digests: &[Digest], seen: &mut [u32]) -> Digest {
        let mut way = Way {
            // No piece is met yet by a test of the number 0.
            mark: test + 1,
            seen,
            open: Vec::new(),
            waits: HashMap::new(),
        };
        way.meet(test);
        let mut all = Digest::default();
        while let Some(number) = way.open.pop() {
            let own = digests.get(number as usize).copied();
            all = all.with(own.unwrap_or_default());
            let waited = way.waits.remove(&number).into_iter().flatten();
            let outside = self.outside.get(&number).into_iter().flatten().copied();
            for stands in waited.chain(outside) {
                way.offer(stands, self.links);
            }
            let Some(piece) = self.links.piece(number) else {
                continue;
            };
            for used in self.uses.get(number as usize).into_iter().flatten() {
                way.meet(*used);
            }
            let standing = piece.by_trait.iter().filter_map(|of| self.stand.get(of));
            for stands in standing.flatten() {
                way.offer(*stands, self.links);
            }
        }
        all
    }
}
