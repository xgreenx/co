//! What each piece of code uses, as the compiler tells it, tests included: what a test may run.

use crate::{
    facts::{
        Crates,
        Made,
        Role,
        Target,
    },
    lints::asks::STARTS,
    manifests::{
        LOCK,
        MANIFEST,
    },
    tests::Test,
};
use co_facts::{
    Facts,
    How,
    Item,
    Kind,
};
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    ops::Not,
};

/// What cargo and nextest read at the root of a workspace alone.
const OF_A_ROOT: [&str; 3] = [MANIFEST, LOCK, ".config/nextest.toml"];
/// What rustup looks for from the folder where a command runs upwards, and the folder of cargo's settings, of which the same
/// holds.
const OF_ALL_BELOW: [&str; 2] = ["rust-toolchain", "rust-toolchain.toml"];
const CARGO_S: &str = ".cargo/";
/// By this name a test finds a program of its package: cargo sets it as the test is compiled.
const PROGRAM: &str = "CARGO_BIN_EXE_";
/// The function of the standard library that says which program to start: another function may start it.
const NAMES_A_PROGRAM: &str = "std::process::Command::new";
/// The one that names the program that runs.
const OWN_PROGRAM: &str = "std::env::current_exe";

/// The code of a commit by its pieces, each known by its number.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Links {
    /// They.
    pub(crate) pieces: Vec<Piece>,
    /// The package of each folder that holds one.
    pub(crate) packages: BTreeMap<String, Home>,
}

/// A package.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Home {
    /// Its name.
    pub(crate) name: String,
    /// The folder of its workspace.
    pub(crate) workspace: String,
    /// What cargo makes of its code, each by its first file.
    pub(crate) targets: BTreeMap<String, Made>,
}

/// A function, a constant, a type, a trait or a macro.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Piece {
    /// Its package.
    pub(crate) package: String,
    /// Its crate and its place there, the same at each commit that has it.
    pub(crate) name: String,
    /// Its file.
    pub(crate) file: String,
    /// Its first line, its comment's.
    pub(crate) first: u32,
    /// Its last line.
    pub(crate) last: u32,
    /// The test program that starts it, as nextest names that, where it is a test.
    pub(crate) test: Option<String>,
    /// Whether it is compiled for tests alone.
    pub(crate) for_tests: bool,
    /// What it uses.
    pub(crate) uses: BTreeSet<u32>,
    /// A digest of everything that the compiler found by the names in it, the code of others too. A piece that lacks it
    /// differs from each that has one.
    #[serde(default)]
    pub(crate) means: u64,
    /// What it calls by a trait, on a type that only the running program knows.
    pub(crate) by_trait: BTreeSet<u32>,
    /// What it stands for, where an `impl` of a trait holds it.
    pub(crate) stands_for: Option<StandsFor>,
    /// The files that it may read, by the texts in it.
    pub(crate) reads: BTreeSet<Reads>,
    /// Whether it is a test that starts its own program, and no text on its way there names a test of that: it may run each
    /// of them.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub(crate) starts_unnamed: bool,
}

/// A file that code reads, or all below a folder.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Reads {
    /// Its path from the top of the repository; empty for all of that.
    pub(crate) path: String,
    /// Whether the code of the repository counts too.
    pub(crate) code: bool,
}

impl Reads {
    pub(crate) fn covers(&self, file: &str) -> bool {
        let below = file.strip_prefix(self.path.as_str());
        let below = below.is_some_and(|below| {
            self.path.is_empty() || below.is_empty() || below.starts_with('/')
        });
        below && (self.code || !file.ends_with(".rs"))
    }
}

/// A trait's item in an `impl`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StandsFor {
    /// The trait's own one; none where another repository holds the trait.
    pub(crate) of: Option<u32>,
    /// The types of the repository that the head of the `impl` names, `Cup` and `Milk` of `impl From<Milk> for Cup`: it
    /// runs where all of them are. None where it is for every type, or for those of others alone.
    pub(crate) needs: BTreeSet<u32>,
}

/// The pieces in the making.
#[derive(Default)]
struct Making {
    links: Links,
    /// The number of each by its symbol.
    numbers: HashMap<String, u32>,
    /// The programs of the repository, each by its name with the number of its `main`.
    programs: BTreeMap<String, u32>,
    /// What each piece says.
    spoken: Vec<Spoken>,
    /// What each piece means by its names, a digest each.
    means: HashMap<u32, BTreeSet<u64>>,
    /// The pieces that start the program that they run in.
    start_own: BTreeSet<u32>,
}

/// What code says of the files that it reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spoken {
    /// The texts in it.
    pub(crate) texts: BTreeSet<String>,
    /// The names of what it uses that is not the standard library's, those of the modules and types around it too.
    pub(crate) names: BTreeSet<String>,
}

impl Spoken {
    /// Takes in those of `item`, which is one of `facts`.
    pub(crate) fn add(&mut self, facts: &Facts, item: &Item) {
        let texts = item.says.iter().flat_map(|said| &said.texts);
        self.texts.extend(texts.cloned());
        let in_loops = item.loops.iter().flatten().map(|call| &call.calls);
        let uses = item.uses.iter().chain(in_loops);
        let paths = uses.filter_map(|used| facts.path(used.path));
        let names = paths
            .flat_map(|path| path.paths())
            .flat_map(|path| path.split("::"));
        self.names
            .extend(names.filter(|name| !name.is_empty()).map(str::to_owned));
    }
}

/// What a name means, as a number that is the same wherever it is made.
trait Digested {
    fn digested(&self) -> u64;
}

impl Digested for [u8] {
    fn digested(&self) -> u64 {
        let digest = Sha256::digest(self);
        let first = digest.first_chunk().copied();
        u64::from_le_bytes(first.unwrap_or_default())
    }
}

impl Links {
    /// Whether each number in them is that of one of their pieces.
    pub(crate) fn is_closed(&self) -> bool {
        let count = self.pieces.len();
        let mut numbers = self.pieces.iter().flat_map(|piece| {
            let stands_for = piece.stands_for.iter();
            let stands_for = stands_for.flat_map(|one| one.of.iter().chain(&one.needs));
            piece.uses.iter().chain(&piece.by_trait).chain(stands_for)
        });
        numbers.all(|number| usize::try_from(*number).is_ok_and(|at| at < count))
    }

    /// Those of `crates`, and what each piece says, in their order.
    pub(crate) fn of(
        crates: &BTreeMap<Target, Vec<Facts>>,
        known: &Crates<'_>,
    ) -> (Links, Vec<Spoken>) {
        let mut making = Making::default();
        for target in crates.keys() {
            let home = making.links.packages.entry(target.folder.clone());
            let home = home.or_insert_with(|| Home {
                name: target.package.clone(),
                workspace: target.workspace.clone(),
                targets: BTreeMap::new(),
            });
            home.targets
                .insert(target.root.clone(), target.made.clone());
        }
        let all = || {
            let targets = crates.iter().enumerate();
            // No test leads there, and what one uses its package's code does not.
            let targets = targets.filter(|(_, (target, _))| target.role != Role::Beside);
            targets.flat_map(|(number, (target, builds))| {
                builds.iter().map(move |facts| (number, target, facts))
            })
        };
        for (_, target, facts) in all() {
            making.take(target, facts);
        }
        for (number, target, facts) in all() {
            for item in &facts.items {
                making.join((known, number), target, facts, item);
            }
        }
        making.join_started_tests();
        for (number, means) in &making.means {
            let all: Vec<u8> = means.iter().flat_map(|one| one.to_le_bytes()).collect();
            if let Some(piece) = making.links.pieces.get_mut(*number as usize) {
                piece.means = all.digested();
            }
        }
        (making.links, making.spoken)
    }

    /// The folder and the name of the package that holds `file`.
    pub(crate) fn home_of(&self, file: &str) -> Option<(&str, &str)> {
        let holds = self.packages.iter().filter(|(folder, _)| {
            let below = file.strip_prefix(folder.as_str());
            below.is_some_and(|below| folder.is_empty() || below.starts_with('/'))
        });
        holds
            .max_by_key(|(folder, _)| folder.len())
            .map(|(folder, package)| (folder.as_str(), package.name.as_str()))
    }

    /// The workspaces, by their folders, that are built or run otherwise where `file` differs: that at whose root it stands,
    /// or for a file that cargo and rustup look for in each folder above too, those of its folder and below.
    pub(crate) fn governed_by(&self, file: &str) -> BTreeSet<&str> {
        let ends = |name: &str| {
            let folder = file.strip_suffix(name)?;
            (folder.is_empty() || folder.ends_with('/')).then_some(folder)
        };
        let mut found = self.workspaces();
        if let Some(root) = OF_A_ROOT.iter().find_map(|name| ends(name)) {
            found.retain(|folder| *folder == root.trim_end_matches('/'));
            return found;
        }
        let settings = file.match_indices(CARGO_S).map(|(at, _)| &file[..at]);
        let settings = settings
            .filter(|above| above.is_empty() || above.ends_with('/'))
            .last();
        match settings.or_else(|| OF_ALL_BELOW.iter().find_map(|name| ends(name))) {
            Some(above) => found.retain(|folder| {
                format!("{folder}/").starts_with(above) || above.is_empty()
            }),
            None => found.clear(),
        }
        found
    }

    /// The folders of the workspaces.
    pub(crate) fn workspaces(&self) -> BTreeSet<&str> {
        let homes = self.packages.values();
        homes.map(|home| home.workspace.as_str()).collect()
    }

    /// The names that several packages have, which one workspace can't hold.
    pub(crate) fn names_of_several(&self) -> BTreeSet<&str> {
        let mut seen = BTreeSet::new();
        let names = self.packages.values().map(|home| home.name.as_str());
        names.filter(|name| !seen.insert(*name)).collect()
    }

    pub(crate) fn piece(&self, number: u32) -> Option<&Piece> {
        self.pieces.get(number as usize)
    }

    /// The pieces, each with its number.
    pub(crate) fn numbered(&self) -> impl Iterator<Item = (u32, &Piece)> {
        (0..).zip(&self.pieces)
    }

    /// The packages that the code of each uses, and those that its tests use.
    pub(crate) fn used_packages(&self) -> [BTreeMap<&str, BTreeSet<&str>>; 2] {
        let mut used = [BTreeMap::new(), BTreeMap::new()];
        let [code, tests] = &mut used;
        for piece in &self.pieces {
            let by: &mut BTreeSet<&str> = match piece.for_tests {
                true => &mut *tests,
                false => &mut *code,
            }
            .entry(piece.package.as_str())
            .or_default();
            let own = piece.uses.iter().chain(&piece.by_trait);
            let own = own.filter_map(|number| self.piece(*number));
            by.extend(own.map(|used| used.package.as_str()));
        }
        used
    }
}

impl Making {
    /// Takes in the pieces of a crate.
    fn take(&mut self, target: &Target, facts: &Facts) {
        for item in &facts.items {
            let next = u32::try_from(self.links.pieces.len()).unwrap_or(u32::MAX);
            let number = *self.numbers.entry(target.symbol(item)).or_insert(next);
            if number == next {
                self.links.pieces.push(Piece {
                    package: target.package.clone(),
                    name: format!("{} {}", target.name, item.place),
                    file: item.file.clone(),
                    first: item.first,
                    last: item.last,
                    for_tests: true,
                    ..Piece::default()
                });
                self.spoken.push(Spoken::default());
            }
            let for_tests = !target.serves(facts);
            if let Some(piece) = self.links.pieces.get_mut(number as usize) {
                piece.for_tests &= for_tests;
            }
            if let Some(spoken) = self.spoken.get_mut(number as usize) {
                spoken.add(facts, item);
            }
            if !for_tests && item.place == "main()." {
                self.programs.insert(target.name.clone(), number);
            }
        }
    }

    /// Takes in what `item` uses.
    fn join(
        &mut self,
        (known, crate_number): (&Crates<'_>, usize),
        target: &Target,
        facts: &Facts,
        item: &Item,
    ) {
        let number_of = |path: &str, how: How| {
            // A macro that a program of the compiler's writes is a function there.
            [path, path.trim_end_matches('!')].iter().find_map(|path| {
                let symbol = known.symbol(crate_number, path, how)?;
                self.numbers.get(&symbol).copied()
            })
        };
        let Some(own) = self.numbers.get(&target.symbol(item)).copied() else {
            return;
        };
        let (mut uses, mut by_trait) = (BTreeSet::new(), BTreeSet::new());
        let (mut starts, mut names_one, mut is_own) = (false, false, false);
        let mut means = BTreeSet::from([item.standard]);
        let of_trait = item.implements.and_then(|of| facts.path(of));
        means.extend(of_trait.map(|of| format!("for {of}").as_bytes().digested()));
        for used in &item.uses {
            let Some(path) = facts.path(used.path) else {
                continue;
            };
            means.insert(format!("{:?} {path}", used.how).as_bytes().digested());
            starts |= STARTS.contains(&path);
            names_one |= path == NAMES_A_PROGRAM;
            is_own |= path == OWN_PROGRAM;
            match used.how {
                How::Trait => by_trait.extend(number_of(path, used.how)),
                _ => uses.extend(number_of(path, used.how)),
            }
        }
        let stands_for = item.implements.and_then(|of| facts.path(of)).map(|of| {
            let path = facts.path(item.path).unwrap_or_default();
            let of_trait = of.rsplit_once("::").map_or(of, |(of_trait, _)| of_trait);
            let types = path.paths().filter(|path| *path != of_trait);
            StandsFor {
                of: number_of(of, How::Trait),
                needs: types
                    .filter_map(|path| number_of(path, How::Held))
                    .collect(),
            }
        });
        if facts.with_tests {
            uses.extend(self.started(item, starts));
        }
        uses.remove(&own);
        if is_own && (starts || names_one) {
            self.start_own.insert(own);
        }
        self.means.entry(own).or_default().extend(means);
        if let Some(piece) = self.links.pieces.get_mut(own as usize) {
            piece.uses.extend(uses);
            piece.by_trait.extend(by_trait);
            piece.stands_for = piece.stands_for.take().or(stands_for);
            // Its attribute hands it to the test program: a helper has none.
            if piece.for_tests
                && item.handed
                && item.kind == Kind::Function
                && !item.place.contains('#')
            {
                piece.test = Some(target.made.tested_as(&target.package));
            }
        }
    }

    /// Leads each piece of a test program to the tests of that program which its texts name, since it may start the program
    /// with one, and marks the tests that start it with none.
    fn join_started_tests(&mut self) {
        let mut tests: HashMap<_, HashMap<String, u32>> = HashMap::new();
        for (number, piece) in self.links.numbered() {
            if piece.test.is_some() {
                let own = tests.entry(piece.built_in()).or_default();
                own.insert(piece.called(), number);
            }
        }
        let mut named = BTreeMap::new();
        for ((number, piece), spoken) in self.links.numbered().zip(&self.spoken) {
            let Some(own) = tests.get(&piece.built_in()).filter(|_| piece.for_tests)
            else {
                continue;
            };
            let of = spoken.texts.iter().filter_map(|text| own.get(text));
            let of: BTreeSet<u32> = of.copied().collect();
            if !of.is_empty() {
                named.insert(number, of);
            }
        }
        let unnamed: Vec<u32> = tests
            .values()
            .flat_map(HashMap::values)
            .copied()
            .filter(|test| self.starts_unnamed(*test, &named))
            .collect();
        for (number, mut of) in named {
            // One that names itself starts itself again.
            of.remove(&number);
            if let Some(piece) = self.links.pieces.get_mut(number as usize) {
                piece.uses.extend(of);
            }
        }
        for number in unnamed {
            if let Some(piece) = self.links.pieces.get_mut(number as usize) {
                piece.starts_unnamed = true;
            }
        }
    }

    /// Whether `test` starts its own program, by the code of tests or by what that calls, and meets none of those with
    /// `named` tests.
    fn starts_unnamed(&self, test: u32, named: &BTreeMap<u32, BTreeSet<u32>>) -> bool {
        let (mut open, mut seen) = (vec![test], HashSet::from([test]));
        let mut starts = false;
        while let Some(number) = open.pop() {
            if named.contains_key(&number) {
                return false;
            }
            starts |= self.start_own.contains(&number);
            let piece = self.links.piece(number);
            let uses = piece.into_iter().flat_map(|piece| &piece.uses);
            let uses = uses.filter(|used| {
                let of_tests =
                    self.links.piece(**used).is_some_and(|used| used.for_tests);
                of_tests || self.start_own.contains(used)
            });
            open.extend(uses.filter(|used| seen.insert(**used)));
        }
        starts
    }

    /// The programs of the repository that `item` of a test program starts: those that its texts name; all where it
    /// `starts` one and no text of it says which.
    fn started(&self, item: &Item, starts: bool) -> BTreeSet<u32> {
        let mut texts = item.says.iter().flat_map(|said| &said.texts).peekable();
        if texts.peek().is_none() && starts {
            return self.programs.values().copied().collect();
        }
        let mut started = BTreeSet::new();
        for text in texts {
            let program =
                |name: &str| self.programs.get(&name.replace('-', "_")).copied();
            if let Some(name) = text.strip_prefix(PROGRAM) {
                match program(name) {
                    Some(program) => started.extend([program]),
                    None => started.extend(self.programs.values()),
                }
            } else if let Some((_, name)) = text.rsplit_once('/') {
                started.extend(program(name));
            }
        }
        started
    }
}

/// The compiler's name of an item: `<shop::Cup<u8> as lend::Whole>::whole`, or `shop::cups::<impl lend::Whole for
/// shop::Cup<u8>>::whole` where the `impl` stands outside of the type's module.
trait Named {
    /// Every path in it.
    fn paths(&self) -> impl Iterator<Item = &str>;
}

impl Named for str {
    fn paths(&self) -> impl Iterator<Item = &str> {
        self.split(|letter: char| {
            !(letter.is_alphanumeric() || letter == '_' || letter == ':')
        })
    }
}

impl Piece {
    /// Whether it is a function or a method.
    pub(crate) fn is_function(&self) -> bool {
        self.name.ends_with("().")
    }

    /// Whether it may read `file`, by the texts in it.
    pub(crate) fn may_read(&self, file: &str) -> bool {
        self.reads.iter().any(|reads| reads.covers(file))
    }

    /// The package and the crate that it is part of.
    fn built_in(&self) -> (&str, &str) {
        let made = self.name.split_once(' ').map_or("", |(made, _)| made);
        (self.package.as_str(), made)
    }

    /// The name of a test, as its program calls it: `shims::a_link_stands`.
    pub(crate) fn called(&self) -> String {
        let place = self.name.split_once(' ').map_or("", |(_, place)| place);
        place.trim_end_matches("().").replace('/', "::")
    }

    /// The test that it is; none where it is other code.
    pub(crate) fn as_test(&self) -> Option<Test> {
        Some(Test {
            program: self.test.clone()?,
            name: self.called(),
        })
    }
}
