//! What our lints find in the code of a commit, and which of that a change brings.

pub(crate) mod asks;
mod copies;
mod doubles;
mod free;
mod packages;
mod places;
mod stored;
mod uncalled;

use self::{
    asks::Asks,
    copies::Copies,
    doubles::Doubles,
    free::Values,
    stored::Saved as _,
    uncalled::Uncalled,
};
pub use self::{
    asks::{
        IN_LOOP,
        NOT_KNOWN,
    },
    stored::STORED,
};
pub(crate) use self::{
    free::TypeRow,
    packages::{
        Lock,
        Module,
        Package,
        Packages,
        rows,
    },
    places::{
        Place,
        Places,
    },
    uncalled::Elsewhere,
};
use crate::{
    compiled::Compiled,
    contracts::Guard,
    facts::Crates,
    index::{
        Cut as _,
        EachText,
        Index,
        Item,
    },
    rules::Rules,
    testcode::TestFiles,
};
use co_core::SolidityPath as _;
use co_facts::{
    Block,
    Find,
    Free,
    Shape,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::collections::{
    BTreeSet,
    HashMap,
    HashSet,
};

/// What the lints find in a commit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Lints {
    /// The places that each lint asks about.
    finds: Vec<Find>,
    /// The blocks that stand somewhere else too.
    copies: Copies,
    /// The constants of Rust by which a value is found that stands twice; none in an index that an older version made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    doubles: Option<Doubles>,
    /// What nothing outside tests names.
    uncalled: Vec<Uncalled>,
    /// What they find in JavaScript and TypeScript; none where no compiler read it.
    #[serde(default)]
    scripts: Option<Places>,
    /// The same of contracts; none too in an index that an older version made.
    #[serde(default)]
    contracts: Option<Places>,
    /// The files of the build scripts, which a compiler read for them alone.
    #[serde(default)]
    built: BTreeSet<String>,
    /// The files that a compiler's parser alone read: the lints that need types saw nothing of them. An older index is of
    /// none.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    parsed: BTreeSet<String>,
    /// The checks of the contracts that refuse a call.
    #[serde(default)]
    guards: Vec<Guard>,
    /// The files of the contracts that read the word of their block.
    #[serde(default)]
    read_word: BTreeSet<String>,
}

/// The files that a change touches, as the lints are asked about them.
#[derive(Clone, Copy, Debug)]
pub struct Touched<'t> {
    /// Their paths.
    pub files: &'t BTreeSet<&'t str>,
    /// Those of them that a program writes: nobody keeps two blocks in one alike by hand.
    pub made: Option<&'t BTreeSet<&'t str>>,
    /// How many words a block has at least that is asked about where it stands twice.
    pub words: usize,
}

impl<'t> From<&'t BTreeSet<&'t str>> for Touched<'t> {
    fn from(files: &'t BTreeSet<&'t str>) -> Touched<'t> {
        Touched {
            files,
            made: None,
            words: Block::WORDS,
        }
    }
}

impl Index {
    /// What a change to the files `touched` brings, by the lints, where `before` is the index without it; none where one of
    /// the two was made without the lints. What loses its last caller may stand in a file that the change leaves alone.
    /// What they say is cut; a file has its whole path, by which whoever tells of others' code sees that it is not shown whole.
    pub fn brings<'t>(
        &self,
        before: &Index,
        touched: impl Into<Touched<'t>>,
    ) -> Option<Vec<Find>> {
        let all = touched.into();
        let touched = all.files;
        let (after, lints) = (self.lints.as_ref()?, before.lints.as_ref()?);
        let is_known = |file: &str| {
            let files = before.files.as_ref();
            touched.contains(file)
                || files.is_none_or(|files| files.contains(file))
                || lints.has_read(file)
                || lints.has_parsed(file)
        };
        let mut finds = after.since(lints, all, &is_known);
        if let (Some(stood), Some(stand)) = (&before.shapes, &self.shapes) {
            // Nobody can tell what became of a type in a file that did not compile.
            let is_read = |file: &str| {
                !after.has_parsed(file) && (self.gaps.is_empty() || !self.lacks(file))
            };
            let saved = Shape::changed(stood, stand).into_iter();
            finds.extend(saved.filter(|find| {
                touched.contains(find.file.as_str()) && is_read(&find.file)
            }));
        }
        let uncalled = Uncalled::since(&after.uncalled, &self.items, &before.items);
        // A file that `before` lacks and that stood there may have held the same, which nobody can tell. One that the change
        // leaves alone stood there, and so did one that a parser read.
        finds.extend(uncalled.into_iter().filter(|Find { file, .. }| {
            let is_added = touched.contains(file.as_str()) && !lints.has_parsed(file);
            !before.lacks(file) || is_added
        }));
        finds.sort_unstable();
        for find in &mut finds {
            find.key.cut_says();
            find.says.cut_says();
        }
        Some(finds)
    }
}

impl EachText for Lints {
    /// Those that say what was found: a file and a lint are known by their whole names.
    fn each_text(&mut self, mend: &mut impl FnMut(&mut String)) {
        for find in &mut self.finds {
            mend(&mut find.key);
            mend(&mut find.says);
        }
        let uncalled = self.uncalled.iter_mut().map(Uncalled::name_mut);
        uncalled.for_each(&mut *mend);
        let doubles = self.doubles.iter_mut().flat_map(Doubles::texts_mut);
        doubles.for_each(&mut *mend);
        for places in self.scripts.iter_mut().chain(&mut self.contracts) {
            places.each_text(mend);
        }
    }
}

impl Lints {
    /// Those of a repository's `compiled` crates, whose joined `items` tell who calls each and stand in the packages of a
    /// program where `served` says so. What code that was not read names is `named`, and `rules` are the project's
    /// settings.
    pub(crate) fn of(
        compiled: &Compiled,
        known: &Crates<'_>,
        (items, served): (&[Item], &[bool]),
        named: &Elsewhere<'_>,
        rules: &Rules,
    ) -> Lints {
        let all = || compiled.facts.values().flatten();
        let handed: HashSet<(&str, u32)> = all()
            .flat_map(|facts| &facts.items)
            .filter(|item| {
                let needs = item.needs.as_ref();
                item.handed || needs.is_some_and(|needs| rules.tests.hold(needs))
            })
            .map(|item| (item.file.as_str(), item.line))
            .collect();
        let with_scripts = || all().chain(&compiled.scripts);
        // A crate is compiled once more with its own tests.
        let parsed = compiled.parsed.iter();
        let finds: BTreeSet<&Find> = with_scripts()
            .flat_map(|facts| &facts.finds)
            .chain(parsed.clone().flat_map(|parsed| &parsed.finds))
            .collect();
        let mut finds: Vec<Find> = finds.into_iter().cloned().collect();
        let values = Values(&rules.types);
        let free: BTreeSet<&Free> =
            with_scripts().flat_map(|facts| &facts.free).collect();
        finds.extend(free.into_iter().filter_map(|free| values.finds(free)));
        let packages = Packages {
            own: &rules.package,
            leads: &compiled.leads,
        };
        let asks = Asks::of(&compiled.facts, known, packages);
        finds.extend(asks.in_loops());
        finds.extend(asks.starts());
        finds.sort_unstable();
        // The second of one key in a file gets a 2 behind it.
        let mut met: HashMap<(String, String, String), u32> = HashMap::new();
        for find in &mut finds {
            let own = (find.file.clone(), find.lint.clone(), find.key.clone());
            let times = met.entry(own).or_default();
            *times += 1;
            if *times > 1 {
                find.key = format!("{} {times}", find.key);
            }
        }
        let runs: BTreeSet<_> = with_scripts()
            .flat_map(|facts| &facts.runs)
            .chain(parsed.clone().flat_map(|parsed| &parsed.runs))
            .collect();
        let tests = TestFiles::of(rules);
        let values = with_scripts().flat_map(|facts| &facts.values);
        let values = values
            .chain(parsed.clone().flat_map(|parsed| &parsed.values))
            .filter(|one| !tests.hold(&one.file));
        Lints {
            finds,
            copies: Copies::among(&runs.into_iter().collect::<Vec<_>>()),
            doubles: Some(Doubles::among(values)),
            uncalled: Uncalled::among((items, served), &handed, named),
            built: compiled
                .scripts
                .iter()
                .flat_map(|facts| facts.files.iter().cloned())
                .collect(),
            parsed: parsed.flat_map(|parsed| parsed.files.clone()).collect(),
            ..Lints::default()
        }
    }

    /// Those of a repository's `scripts`.
    pub(crate) fn of_scripts(scripts: Places) -> Lints {
        Lints {
            scripts: Some(scripts),
            ..Lints::default()
        }
    }

    /// Those of a repository's contracts: the places they found, the files that were only `parsed`, the `guards`, and the
    /// files that `read_word`, the one of their block.
    pub(crate) fn of_contracts(
        contracts: Places,
        parsed: BTreeSet<String>,
        guards: Vec<Guard>,
        read_word: BTreeSet<String>,
    ) -> Lints {
        Lints {
            contracts: Some(contracts),
            parsed,
            guards,
            read_word,
            ..Lints::default()
        }
    }

    /// Each file that they name.
    pub(crate) fn files(&self) -> impl Iterator<Item = &str> {
        let finds = self.finds.iter().map(|find| find.file.as_str());
        let uncalled = self.uncalled.iter().map(Uncalled::file);
        let places = self.scripts.iter().chain(&self.contracts);
        let read = self.built.iter().chain(&self.parsed).chain(&self.read_word);
        finds
            .chain(self.copies.files())
            .chain(self.doubles.iter().flat_map(Doubles::files))
            .chain(uncalled)
            .chain(places.flat_map(Places::files))
            .chain(read.map(String::as_str))
            .chain(self.guards.iter().flat_map(Guard::files))
    }

    /// The folders of the projects whose contracts have a check.
    pub(crate) fn folders(&self) -> impl Iterator<Item = &str> {
        self.guards.iter().map(Guard::folder)
    }

    /// The name of the lint of each place.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        let places = self.scripts.iter().chain(&self.contracts);
        let finds = self.finds.iter().map(|find| find.lint.as_str());
        finds.chain(places.flat_map(Places::names))
    }

    /// Whether a compiler read the script, the build script or the contracts in `file` for them.
    pub(crate) fn has_read(&self, file: &str) -> bool {
        let mut all = self.scripts.iter().chain(&self.contracts);
        self.built.contains(file) || all.any(|places| places.has_read(file))
    }

    /// Whether a compiler's parser read `file` and nothing more did.
    pub(crate) fn has_parsed(&self, file: &str) -> bool {
        self.parsed.contains(file)
    }

    /// Whether the contracts in `file` read the word of their block; none where no compiler read them.
    pub(crate) fn reads_word(&self, file: &str) -> Option<bool> {
        self.has_read(file).then(|| self.read_word.contains(file))
    }

    /// The checks of the contracts that refuse a call; none where no compiler read the contracts.
    pub(crate) fn guards(&self) -> Option<&[Guard]> {
        let contracts = self.contracts.as_ref()?;
        let any_lost = self.parsed.iter().any(|file| file.is_solidity());
        (contracts.any_read() || !any_lost).then_some(self.guards.as_slice())
    }

    /// Takes in what the lints of another language found in the same commit.
    pub(crate) fn join(&mut self, more: Lints) {
        self.finds.extend(more.finds);
        self.copies.extend(more.copies);
        self.uncalled.extend(more.uncalled);
        self.doubles = self.doubles.take().or(more.doubles);
        self.scripts = self.scripts.take().or(more.scripts);
        self.contracts = self.contracts.take().or(more.contracts);
        self.built.extend(more.built);
        self.parsed.extend(more.parsed);
        self.guards.extend(more.guards);
        self.read_word.extend(more.read_word);
    }

    /// What a change to the files `touched` brings, where the lints found `before` without it. A block may have stood all along in
    /// a file that nobody read then: a copy of one counts only where the other file `is_known`. Nobody is asked about one in a
    /// file of those `made`.
    fn since(
        &self,
        before: &Lints,
        Touched {
            files: touched,
            made,
            words,
        }: Touched<'_>,
        is_known: &dyn Fn(&str) -> bool,
    ) -> Vec<Find> {
        let mut new: Vec<Find> = self.new_places(before);
        let is_asked = |file: &str| {
            touched.contains(file) && !made.is_some_and(|made| made.contains(file))
        };
        new.extend(
            self.copies
                .added(&before.copies, words, is_known, &is_asked),
        );
        if let (Some(after), Some(before)) = (&self.doubles, &before.doubles) {
            new.extend(after.added(before, is_known, &is_asked));
        }
        new.retain(|find| touched.contains(find.file.as_str()));
        for (after, before) in [
            (&self.scripts, &before.scripts),
            (&self.contracts, &before.contracts),
        ] {
            let Some(after) = after else { continue };
            // Without them it had no file of the language, or none was read.
            let none = Places::default();
            new.extend(after.since(before.as_ref().unwrap_or(&none), touched));
        }
        new.sort_unstable();
        new
    }

    /// The places that did not stand `before`. One that is gone from another file was moved: what it is known by tells, since
    /// its words may count what the move left out.
    fn new_places(&self, before: &Lints) -> Vec<Find> {
        let (stood, stands) = (Stood::of(&before.finds), Stood::of(&self.finds));
        let mut gone: HashMap<(&str, &str), u32> = HashMap::new();
        for find in before.finds.iter().filter(|find| !stands.holds(find)) {
            *gone.entry((&find.lint, stood.first_key(find))).or_default() += 1;
        }
        let new = self.finds.iter().filter(|find| !stood.holds(find));
        let new = new.filter(|find| {
            match gone.get_mut(&(find.lint.as_str(), stands.first_key(find))) {
                Some(left) if *left > 0 => {
                    *left -= 1;
                    false
                }
                _ => true,
            }
        });
        new.cloned().collect()
    }
}

/// The finds of one commit, each by its file, its lint and what it is known by there.
struct Stood<'f>(HashSet<(&'f str, &'f str, &'f str)>);

impl<'f> Stood<'f> {
    fn of(finds: &'f [Find]) -> Stood<'f> {
        let finds = finds.iter();
        Stood(
            finds
                .map(|find| (&*find.file, &*find.lint, &*find.key))
                .collect(),
        )
    }

    fn holds(&self, find: &Find) -> bool {
        self.0.contains(&(&*find.file, &*find.lint, &*find.key))
    }

    /// What `find`, one of these, is known by without the number that a second one of its key has in its file: in another
    /// file it may be the first.
    fn first_key<'a>(&self, find: &'a Find) -> &'a str {
        let numbered = find.key.rsplit_once(' ');
        numbered
            .filter(|(_, number)| number.parse::<u32>().is_ok())
            .map(|(first, _)| first)
            .filter(|first| self.0.contains(&(&*find.file, &*find.lint, *first)))
            .unwrap_or(&find.key)
    }
}
