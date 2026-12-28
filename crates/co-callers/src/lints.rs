//! What our lints find in the code of a commit, and which of that a change brings.

mod asks;
mod copies;
mod packages;
mod places;
mod stored;
mod uncalled;

pub use self::asks::{
    IN_LOOP,
    NOT_KNOWN,
};
use self::{
    asks::Asks,
    copies::Copied,
    stored::Changes as _,
    uncalled::Uncalled,
};
pub(crate) use self::{
    packages::{
        Lock,
        Module,
        Package,
        Packages,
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
        Index,
        Item,
    },
    testcode::TestCode,
};
use co_core::SolidityPath as _;
use co_facts::{
    Find,
    Stored,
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

/// The most letters of what a lint says of a place, which others may have written.
const MOST: usize = 1000;

/// What the lints find in a commit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Lints {
    /// The places that each lint asks about.
    finds: Vec<Find>,
    /// The types that serde writes and reads.
    stored: Vec<Stored>,
    /// The blocks that stand somewhere else too.
    copies: Vec<Copied>,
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
}

impl Index {
    /// What a change to the files `touched` brings, by the lints, where `before` is the index without it; none where one of
    /// the two was made without the lints. What loses its last caller may stand in a file that the change leaves alone.
    pub fn brings(&self, before: &Index, touched: &BTreeSet<&str>) -> Option<Vec<Find>> {
        let (after, lints) = (self.lints.as_ref()?, before.lints.as_ref()?);
        let is_known = |file: &str| {
            let files = before.files.as_ref();
            touched.contains(file)
                || files.is_none_or(|files| files.contains(file))
                || lints.has_read(file)
                || lints.has_parsed(file)
        };
        let mut finds = after.since(lints, touched, &is_known);
        finds.extend(Uncalled::since(&after.uncalled, &self.items, &before.items));
        finds.sort_unstable();
        for find in &mut finds {
            find.file.cut();
            find.key.cut_to(MOST);
            find.says.cut_to(MOST);
        }
        Some(finds)
    }
}

impl Lints {
    /// Those of a repository's `compiled` crates, whose joined `items` tell who calls each and stand in the packages of a
    /// program where `served` says so. What code that was not read names is `named`, and `packages` are the project's own rows
    /// of what asks.
    pub(crate) fn of(
        compiled: &Compiled,
        known: &Crates<'_>,
        (items, served): (&[Item], &[bool]),
        named: &Elsewhere,
        packages: &[Package],
    ) -> Lints {
        let all = || compiled.facts.values().flatten();
        let handed: HashSet<(&str, u32)> = all()
            .flat_map(|facts| &facts.items)
            .filter(|item| item.handed)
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
        let packages = Packages {
            own: packages,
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
        let stored = with_scripts().flat_map(|facts| &facts.stored);
        let stored: BTreeSet<&Stored> =
            stored.filter(|of| !TestCode::is_beside(&of.file)).collect();
        let runs: BTreeSet<_> = with_scripts()
            .flat_map(|facts| &facts.runs)
            .chain(parsed.clone().flat_map(|parsed| &parsed.runs))
            .collect();
        Lints {
            finds,
            stored: stored.into_iter().cloned().collect(),
            copies: Copied::among(&runs.into_iter().collect::<Vec<_>>()),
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

    /// Those of a repository's contracts: the places they found, the files that were only `parsed`, and the `guards`.
    pub(crate) fn of_contracts(
        contracts: Places,
        parsed: BTreeSet<String>,
        guards: Vec<Guard>,
    ) -> Lints {
        Lints {
            contracts: Some(contracts),
            parsed,
            guards,
            ..Lints::default()
        }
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

    /// The checks of the contracts that refuse a call; none where no compiler read the contracts.
    pub(crate) fn guards(&self) -> Option<&[Guard]> {
        let contracts = self.contracts.as_ref()?;
        let any_lost = self.parsed.iter().any(|file| file.is_solidity());
        (contracts.any_read() || !any_lost).then_some(self.guards.as_slice())
    }

    /// Takes in what the lints of another language found in the same commit.
    pub(crate) fn join(&mut self, more: Lints) {
        self.finds.extend(more.finds);
        self.stored.extend(more.stored);
        self.copies.extend(more.copies);
        self.uncalled.extend(more.uncalled);
        self.scripts = self.scripts.take().or(more.scripts);
        self.contracts = self.contracts.take().or(more.contracts);
        self.built.extend(more.built);
        self.parsed.extend(more.parsed);
        self.guards.extend(more.guards);
    }

    /// What a change to the files `touched` brings, where the lints found `before` without it. A block may have stood all along in
    /// a file that nobody read then: a copy of one counts only where the other file `is_known`.
    fn since(
        &self,
        before: &Lints,
        touched: &BTreeSet<&str>,
        is_known: &dyn Fn(&str) -> bool,
    ) -> Vec<Find> {
        let mut new: Vec<Find> = self.new_places(before);
        new.extend(Stored::changed(&before.stored, &self.stored));
        new.extend(Copied::added(&before.copies, &self.copies, is_known));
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

    /// The places that did not stand `before`. One that is gone from another file, or from this one under another number,
    /// was moved.
    fn new_places(&self, before: &Lints) -> Vec<Find> {
        let at = |find: &Find| (find.file.clone(), find.lint.clone(), find.key.clone());
        let stood: BTreeSet<_> = before.finds.iter().map(at).collect();
        let stands: BTreeSet<_> = self.finds.iter().map(at).collect();
        let mut gone: HashMap<(&str, &str), u32> = HashMap::new();
        for find in before
            .finds
            .iter()
            .filter(|find| !stands.contains(&at(find)))
        {
            *gone.entry((&find.lint, &find.says)).or_default() += 1;
        }
        let new = self.finds.iter().filter(|find| !stood.contains(&at(find)));
        let new = new.filter(|find| {
            match gone.get_mut(&(find.lint.as_str(), find.says.as_str())) {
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
