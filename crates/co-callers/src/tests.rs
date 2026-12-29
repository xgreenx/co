//! The tests of a commit and what each can run: by it a change is told which of them it affects.

use crate::{
    compiled::{
        Again,
        Script,
    },
    facts::Made,
    index::Cut,
    links::{
        Links,
        Reads,
        Spoken,
        StandsFor,
    },
    manifests::Manifests,
    ran::Ran,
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
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    fmt,
    iter,
    mem,
    path::Path,
};

/// The variable by which code finds the files of its package.
const HOME: &str = "CARGO_MANIFEST_DIR";
/// The same as the macros write it that take in a file.
const HOME_IN_A_PATH: &str = "$CARGO_MANIFEST_DIR/";
/// The type by which code reads the manifests of the whole workspace, and by them each package.
const WORKSPACE: &str = "MetadataCommand";
/// The command by which a test has cargo read the manifests of the whole workspace, and what names cargo beside it.
const METADATA: &str = "metadata";
const CARGO: &str = "cargo";
/// The words by which a command starts an example, or all of them.
const STARTS_ONE: [&str; 2] = ["--example", "--examples"];
/// The folder of a package's examples.
pub(crate) const EXAMPLES: &str = "examples";
/// How many files a list may name, each counted for each piece and each build script that reads it.
const MOST_READS: usize = 1_000_000;
/// The usual file of a package's build script.
pub(crate) const SCRIPT: &str = "build.rs";

/// The tests of a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Tests {
    /// The commit.
    pub(crate) commit: Sha,
    /// Its code, tests included, with who uses what.
    pub(crate) links: Links,
    /// The files that the compiler read.
    pub(crate) files: BTreeSet<String>,
    /// The files that the build script of each package reads, by the package.
    pub(crate) scripts: BTreeMap<String, BTreeSet<Reads>>,
    /// The tests that the compiler left out, as code for another system, by file and name.
    pub(crate) left_out: BTreeSet<(String, String)>,
    /// Why some of the tests or of what they run is not here, a sentence each.
    pub(crate) lacks: Vec<String>,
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

/// The tests that a change can affect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Affected {
    /// The commit that the change is held against.
    pub since: Sha,
    /// The change's last commit.
    pub head: Sha,
    /// They.
    pub picked: Picked,
    /// The tests that there are, by that list and by the change.
    pub known: BTreeSet<Test>,
    /// Whether a record of what each test ran there is among what tells them.
    pub recorded: bool,
    /// The tests that the compiler left out where the index was made, by file and name, each as nextest names it, where the
    /// text of its file tells: whether one is affected is not known.
    pub left_out: BTreeMap<(String, String), Option<Test>>,
    /// The files that it changes and that are neither built nor named by any code: a test that puts the path of one together
    /// as it runs is not known.
    pub unread: Vec<String>,
    /// The tests that start their own program where nothing tells what that runs, of the programs of those that it can
    /// affect: whether one is affected is not known.
    pub untold: BTreeSet<Test>,
    /// The folder of the workspace of each package, by the package.
    pub workspaces: BTreeMap<String, String>,
}

impl Affected {
    /// Leaves out of the tests that are not known those that run all the same, that are gone, and that lie in a program none
    /// of whose tests the change can affect.
    pub(crate) fn settle_untold(&mut self) {
        let Picked::Some { tests, .. } = &self.picked else {
            // Every test runs, or it is not known of any.
            self.untold.clear();
            return;
        };
        let picked: BTreeSet<&Test> = tests.iter().collect();
        let programs: BTreeSet<&str> =
            tests.iter().map(|test| test.program.as_str()).collect();
        self.untold.retain(|test| {
            programs.contains(test.program.as_str())
                && !picked.contains(test)
                && self.known.contains(test)
        });
    }

    /// Leaves out the tests that cargo does not run in `folder`, those of other workspaces than the one that it lies in; how
    /// many of those the change can affect, by the folders of their workspaces.
    pub fn keep_to(&mut self, folder: &Path) -> BTreeMap<String, usize> {
        let around = self.workspaces.values();
        let around = around.filter(|root| folder.starts_with(root));
        let mut others = BTreeMap::new();
        let Some(own) = around.max_by_key(|root| root.len()).cloned() else {
            return others;
        };
        let elsewhere = |test: &Test| {
            let package = test.program.split("::").next()?;
            self.workspaces.get(package).filter(|root| **root != own)
        };
        self.known.retain(|test| elsewhere(test).is_none());
        self.untold.retain(|test| elsewhere(test).is_none());
        self.left_out
            .retain(|_, test| test.as_ref().and_then(elsewhere).is_none());
        if let Picked::Some { tests, .. } = &mut self.picked {
            tests.retain(|test| match elsewhere(test) {
                Some(root) => {
                    *others.entry(root.clone()).or_default() += 1;
                    false
                }
                None => true,
            });
        }
        others
    }
}

/// A change whose tests only the list of its files tells, where they have none that is whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoList {
    /// Which change asks for it, in one clause.
    pub what: String,
    /// What their list lacks, in one sentence; none where they have no list.
    pub lacks: Option<String>,
}

impl fmt::Display for NoList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let NoList { what, lacks } = self;
        write!(
            f,
            "{what}, and only the compiler's list of these files tells which tests that affects: "
        )?;
        match lacks {
            Some(lacks) => write!(f, "it is not whole: {}", lacks.trim_end_matches('.')),
            None => f.write_str("it is not made yet"),
        }
    }
}

/// Which tests a change can affect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picked {
    /// Every one: why, in one sentence.
    All(String),
    /// Only the list of the changed files tells, and there is no whole one.
    Unlisted(NoList),
    /// These, with why all tests of some packages are among them, a sentence each.
    Some {
        /// They.
        tests: Vec<Test>,
        /// Why.
        whole: Vec<String>,
    },
}

impl Picked {
    /// Whether fewer tests run by these than by `other`. Where neither tells which, the one that says so is the narrower.
    pub(crate) fn is_narrower(&self, other: &Picked) -> bool {
        let width = |picked: &Picked| match picked {
            Picked::Some { tests, .. } => (0, tests.len()),
            Picked::Unlisted(_) => (1, 0),
            Picked::All(_) => (2, 0),
        };
        width(self) < width(other)
    }

    /// Those that are among these or among `other`.
    pub(crate) fn or(self, other: Picked) -> Picked {
        match (self, other) {
            (Picked::All(why), _) | (_, Picked::All(why)) => Picked::All(why),
            (Picked::Unlisted(what), _) | (_, Picked::Unlisted(what)) => {
                Picked::Unlisted(what)
            }
            (
                Picked::Some { tests, whole },
                Picked::Some {
                    tests: more,
                    whole: also,
                },
            ) => {
                let joined = |one: Vec<_>, two| -> BTreeSet<_> {
                    one.into_iter().chain(two).collect()
                };
                let whole: BTreeSet<String> = whole.into_iter().chain(also).collect();
                Picked::Some {
                    tests: joined(tests, more).into_iter().collect(),
                    whole: whole.into_iter().collect(),
                }
            }
        }
    }

    /// Those that are among these and among `other`, with why these are. One that `other` could not pick stays, since it is not
    /// among the tests `known` there.
    pub(crate) fn and(self, other: Picked, known: &BTreeSet<Test>) -> Picked {
        match (self, other) {
            (Picked::All(_), some) | (some, Picked::All(_) | Picked::Unlisted(_)) => some,
            // Those that `other` does not know may be among them.
            (unlisted @ Picked::Unlisted(_), Picked::Some { .. }) => unlisted,
            (Picked::Some { mut tests, whole }, Picked::Some { tests: also, .. }) => {
                let also: BTreeSet<Test> = also.into_iter().collect();
                tests.retain(|test| also.contains(test) || !known.contains(test));
                Picked::Some { tests, whole }
            }
        }
    }
}

impl Tests {
    /// The list where other people wrote the code. A test is picked by its whole name and its whole file, so a list
    /// with a text that would be cut picks every test.
    pub(crate) fn cut(mut self) -> Tests {
        let is_whole = |text: &str| {
            let mut cut = text.to_owned();
            cut.cut();
            cut == text
        };
        if !self.texts().all(is_whole) {
            let why = "a name in it is too long, or holds a sign that no name has";
            return Tests::lacking(&self.commit, why.to_owned());
        }
        self.lacks.iter_mut().for_each(Cut::cut);
        self
    }

    /// The names and the paths in it.
    fn texts(&self) -> impl Iterator<Item = &str> {
        let pieces = self.links.pieces.iter().flat_map(|piece| {
            let reads = piece.reads.iter().map(|reads| &reads.path);
            [&piece.package, &piece.name, &piece.file]
                .into_iter()
                .chain(&piece.test)
                .chain(reads)
        });
        let packages = self.links.packages.iter();
        let scripts = self.scripts.iter().flat_map(|(package, reads)| {
            iter::once(package).chain(reads.iter().map(|reads| &reads.path))
        });
        let left_out = self.left_out.iter();
        pieces
            .chain(packages.flat_map(|(folder, home)| {
                [folder, &home.name, &home.workspace]
                    .into_iter()
                    .chain(home.targets.keys())
                    .chain(home.targets.values().filter_map(Made::name))
            }))
            .chain(scripts)
            .chain(left_out.flat_map(|(file, name)| [file, name]))
            .chain(&self.files)
            .map(String::as_str)
    }

    /// Those of `links`, the code of the commit of `files`, each piece of which is `spoken`, with the build `scripts` of its
    /// packages by their folders. The compiler read `code`.
    pub(crate) fn of(
        mut links: Links,
        spoken: &[Spoken],
        scripts: &BTreeMap<String, Script>,
        code: BTreeSet<String>,
        files: &Files<'_>,
    ) -> Result<Tests, RunError> {
        let ids = files.ids()?;
        let paths = Paths::of(&links, &ids);
        let too_many = || {
            let why = format!("its code names files more than {MOST_READS} times");
            Ok(Tests::lacking(files.commit, why))
        };
        let mut read_by_scripts = BTreeMap::new();
        let mut count = code.len();
        for (folder, script) in scripts {
            let found = paths.read_by_script(script, folder);
            count += found.len();
            if count > MOST_READS {
                return too_many();
            }
            read_by_scripts.insert(script.package.clone(), found);
        }
        let mut read = Vec::new();
        for (piece, spoken) in links.pieces.iter().zip(spoken) {
            let home = paths.links.home_of(&piece.file);
            let home = home.map_or("", |(folder, _)| folder);
            let beside = piece.file.rsplit_once('/').map_or("", |(folder, _)| folder);
            let found = paths.read(spoken, home, &[home, beside], piece.for_tests);
            count += found.len();
            if count > MOST_READS {
                return too_many();
            }
            read.push(found);
        }
        let untold = scripts.values().filter(|one| one.again == Again::Untold);
        let untold = untold.map(|script| {
            format!(
                "What `{}` is built again for is not known: cargo left nothing of what it printed.",
                script.file
            )
        });
        let several = links.names_of_several().into_iter().map(|name| {
            format!(
                "Several packages are named `{name}`, and their tests are not told apart."
            )
        });
        let lacks = untold.chain(several);
        let lacks = lacks.collect();
        for (piece, reads) in links.pieces.iter_mut().zip(read) {
            piece.reads = reads;
        }
        Ok(Tests {
            commit: files.commit.clone(),
            links,
            files: code,
            scripts: read_by_scripts,
            left_out: BTreeSet::new(),
            lacks,
        })
    }

    /// No list of `commit`, for `why`: a change of it picks every test.
    fn lacking(commit: &Sha, why: String) -> Tests {
        Tests {
            commit: commit.clone(),
            links: Links::default(),
            files: BTreeSet::new(),
            scripts: BTreeMap::new(),
            left_out: BTreeSet::new(),
            lacks: vec![why],
        }
    }

    pub(crate) fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    pub(crate) fn read(bytes: &[u8]) -> serde_json::Result<Tests> {
        serde_json::from_slice(bytes)
    }
}

/// A text of the code as a path.
trait Leads {
    /// Whether it leads out of its folder to something that it names: `..` alone is what code looks for in other paths.
    fn leads(&self) -> bool;

    /// Whether it names anything, but for the folders that it leads through.
    fn is_named(&self) -> bool;

    /// What stands behind a folder that the code puts in at its start, as in `{}/../texts`, where it leads up further on.
    fn behind_home(&self) -> Option<&str>;
}

impl Leads for str {
    fn leads(&self) -> bool {
        self.contains("../") && self.is_named()
    }

    fn is_named(&self) -> bool {
        self.split('/').any(|part| !["", ".", ".."].contains(&part))
    }

    fn behind_home(&self) -> Option<&str> {
        let (_, behind) = self.strip_prefix('{')?.split_once("}/")?;
        behind.contains("..").then_some(behind)
    }
}

/// The files to which the texts of the code lead.
struct Paths<'l> {
    links: &'l Links,
    ids: &'l Ids,
    /// The files that are no code, by their last name.
    named: HashMap<&'l str, Vec<&'l str>>,
}

impl<'l> Paths<'l> {
    fn of(links: &'l Links, ids: &'l Ids) -> Paths<'l> {
        let mut named: HashMap<&str, Vec<&str>> = HashMap::new();
        for file in ids.0.keys().filter(|file| !file.ends_with(".rs")) {
            let last = file.rsplit('/').next().unwrap_or(file);
            named.entry(last).or_default().push(file);
        }
        Paths { links, ids, named }
    }

    /// What the build script of the package at `home` reads: cargo builds it again for its own file and for what it printed,
    /// else for all of its package. It finds the folders above by code, so what it names may stand in each of them.
    fn read_by_script(&self, script: &Script, home: &str) -> BTreeSet<Reads> {
        let whole = |path: &String| Reads {
            path: path.clone(),
            code: true,
        };
        let mut read = BTreeSet::from([whole(&script.file)]);
        match &script.again {
            Again::For(paths) => read.extend(paths.iter().map(whole)),
            Again::Untold => {}
            Again::ForItsPackage => {
                let folders = iter::successors(Some(home), |folder| {
                    match folder.rsplit_once('/') {
                        Some((above, _)) => Some(above),
                        None => (!folder.is_empty()).then_some(""),
                    }
                });
                let folders: Vec<&str> = folders.collect();
                read.extend(self.read(&script.spoken, home, &folders, true));
                // A script that reads code names it: else each change of code would run every test of the package.
                read.insert(Reads {
                    path: home.to_owned(),
                    code: false,
                });
            }
        }
        read
    }

    /// What code may read that is so `spoken`, of the package at `home` and finding files from each of the `folders`. A word
    /// alone is a path in code that serves the tests or a build: elsewhere it is mostly none.
    fn read<'s>(
        &self,
        spoken: &'s Spoken,
        home: &str,
        folders: &[&str],
        for_tests: bool,
    ) -> BTreeSet<Reads> {
        let mut read = BTreeSet::new();
        if spoken.names.contains(WORKSPACE) {
            read.extend(self.links.packages.keys().map(|folder| Reads {
                path: folder.clone(),
                code: true,
            }));
        }
        let words = || {
            let texts = spoken.texts.iter();
            texts.flat_map(|text| text.split_whitespace())
        };
        let is_cargo = |word: &str| word.eq_ignore_ascii_case(CARGO);
        if for_tests
            && words().any(|word| word == METADATA)
            && words()
                .chain(spoken.names.iter().map(String::as_str))
                .any(is_cargo)
        {
            let all = Manifests::files(self.links).into_iter();
            read.extend(all.map(|path| Reads { path, code: false }));
        }
        let starts_one =
            |word: &str| STARTS_ONE.contains(&word.split('=').next().unwrap_or(word));
        if words().any(starts_one) {
            let packages = self.links.packages.keys();
            let all = packages.filter_map(|folder| Ids::led(folder, EXAMPLES));
            read.extend(all.map(|path| Reads { path, code: true }));
        }
        let below_home = |text: &'s str| text.strip_prefix(HOME_IN_A_PATH);
        let finds_home = spoken
            .texts
            .iter()
            .any(|text| text == HOME || below_home(text).is_some());
        // A path is one line.
        let texts = spoken.texts.iter().filter(|text| !text.contains('\n'));
        let texts = texts.map(|text| below_home(text).unwrap_or(text));
        let behind_home = |text| Leads::behind_home(text).filter(|_| finds_home);
        let texts = texts
            .flat_map(|text| [Some(text), behind_home(text)])
            .flatten();
        let mut stays = true;
        for text in texts {
            let is_path = text.contains(['/', '.']);
            let text = match text.split_once('{') {
                // It leads up from what the code puts in, so nobody knows where to.
                Some((_, rest)) if rest.contains("..") => text,
                Some((before, _)) if before.contains('/') => {
                    // The code puts the rest in as it runs: any file below the folder may be meant.
                    before.rsplit_once('/').map_or(before, |(folder, _)| folder)
                }
                Some(_) => {
                    let (_, behind) = text.rsplit_once('}').unwrap_or_default();
                    behind.strip_prefix('/').unwrap_or(text)
                }
                None => text,
            };
            let out = text.leads() || finds_home && text.contains("..");
            stays &= !out;
            if !out && !(text.is_named() && (for_tests || is_path)) {
                continue;
            }
            let led = folders.iter().filter_map(|from| Ids::led(from, text));
            let found: BTreeSet<String> = led.filter(|to| self.stands(to)).collect();
            match found.is_empty() {
                false => {
                    read.extend(found.into_iter().map(|path| Reads { path, code: out }));
                }
                // The rest of its path comes from elsewhere.
                true if out && finds_home => read.extend(self.nearest(home, text)),
                true => read.extend(self.ending(home, text)),
            }
        }
        if finds_home && stays {
            read.insert(Reads {
                path: home.to_owned(),
                code: false,
            });
        }
        read
    }

    /// Whether a file or a folder stands at `path`.
    fn stands(&self, path: &str) -> bool {
        self.ids.below(path).next().is_some()
    }

    /// The first folder above the place to which `text` leads from `home` that holds something.
    fn nearest(&self, home: &str, text: &str) -> Option<Reads> {
        let mut path = Ids::led(home, text)?;
        while !path.is_empty() && !self.stands(&path) {
            path = path
                .rsplit_once('/')
                .map_or(String::new(), |(above, _)| above.to_owned());
        }
        Some(Reads { path, code: true })
    }

    /// The files of the package at `home` whose paths end with `text`: a macro knows their folder.
    fn ending(&self, home: &str, text: &str) -> impl Iterator<Item = Reads> {
        let last = text.rsplit('/').next().unwrap_or(text);
        let files = self.named.get(last).into_iter().flatten();
        let ends = files.filter(move |file| {
            let below = file.strip_prefix(home);
            below.is_some_and(|below| below.ends_with(&format!("/{text}")))
        });
        ends.map(|file| Reads {
            path: (*file).to_owned(),
            code: false,
        })
    }
}

/// What a test may run.
pub(crate) struct Ways<'l> {
    links: &'l Links,
    /// What each piece uses, by a trait too: a tree of each would make the way of every test several times as long.
    uses: Vec<Vec<u32>>,
    /// What stands for each item of a trait.
    stand: HashMap<u32, Vec<u32>>,
    /// What stands for the items of other repositories' traits, by a type that each needs: they call it, as a `drop`.
    outside: HashMap<u32, Vec<u32>>,
    /// Whether each piece may lead to one that is looked for: a way takes no other.
    leads: Vec<bool>,
}

/// The way of one test.
struct Way<'s> {
    /// The functions that it ran, and what the record knows of the others; none where nothing recorded it.
    ran: Option<(&'s HashSet<u32>, &'s Ran<'s>)>,
    /// Whether each piece may lead to one that is looked for.
    leads: &'s [bool],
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
    /// Meets `number`, unless it did, it leads nowhere, or its record says that the test does not run it.
    fn meet(&mut self, number: u32) {
        if self.leads.get(number as usize) != Some(&true) {
            return;
        }
        if let Some((own, ran)) = self.ran
            && ran.knows(number)
            && !own.contains(&number)
        {
            return;
        }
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
    /// Those that lead to one of the pieces `to`.
    pub(crate) fn of(links: &'l Links, to: impl Iterator<Item = u32>) -> Ways<'l> {
        let uses = links.pieces.iter().map(|piece| {
            let all = piece.uses.iter().chain(&piece.by_trait);
            all.copied().collect()
        });
        let mut ways = Ways {
            links,
            uses: uses.collect(),
            stand: HashMap::new(),
            outside: HashMap::new(),
            leads: vec![false; links.pieces.len()],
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
        ways.lead(to);
        ways
    }

    /// Marks what may lead to one of `to`: what uses it, and for what stands for a trait's item also who calls that item and
    /// each type that it needs.
    fn lead(&mut self, to: impl Iterator<Item = u32>) {
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.links.pieces.len()];
        let mut callers: HashMap<u32, Vec<u32>> = HashMap::new();
        for ((number, piece), uses) in self.links.numbered().zip(&self.uses) {
            for used in uses {
                if let Some(users) = users.get_mut(*used as usize) {
                    users.push(number);
                }
            }
            for item in &piece.by_trait {
                callers.entry(*item).or_default().push(number);
            }
        }
        let mut open: Vec<u32> = to.collect();
        while let Some(number) = open.pop() {
            let Some(leads) = self.leads.get_mut(number as usize) else {
                continue;
            };
            if mem::replace(leads, true) {
                continue;
            }
            open.extend(users.get(number as usize).into_iter().flatten());
            let piece = self.links.piece(number);
            if let Some(stands_for) = piece.and_then(|piece| piece.stands_for.as_ref()) {
                open.extend(&stands_for.needs);
                let item = stands_for.of.as_ref();
                let calls = item.and_then(|item| callers.get(item));
                open.extend(calls.into_iter().flatten());
            }
        }
    }

    /// Marks in `seen` with the mark that it gives all that `test` may run and that leads to what is looked for. What stands
    /// for a trait's item counts where the test calls the item by the trait and also reaches the types that it needs. `seen`
    /// holds the mark of the last test that met each piece. By what a record says that the test ran, that is all it runs of
    /// the functions which any test ran: from them on it follows what no record tells of, a constant, a type or a trait. It
    /// ends at the first of `ends` that it meets.
    pub(crate) fn walk(
        &self,
        test: u32,
        ran: Option<(&HashSet<u32>, &Ran<'_>)>,
        ends: &BTreeSet<u32>,
        seen: &mut [u32],
    ) -> u32 {
        let mut way = Way {
            ran,
            leads: &self.leads,
            // No piece is met yet by a test of the number 0.
            mark: test + 1,
            seen,
            open: Vec::new(),
            waits: HashMap::new(),
        };
        way.meet(test);
        for number in ran.into_iter().flat_map(|(own, _)| own) {
            way.meet(*number);
        }
        while let Some(number) = way.open.pop() {
            if ends.contains(&number) {
                break;
            }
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
        way.mark
    }
}
