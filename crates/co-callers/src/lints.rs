//! What our lints find in the Rust code of a commit, and which of that a change brings.

mod asks;
mod copies;
mod stored;

use self::{
    asks::Asks,
    copies::Copied,
    stored::Changes as _,
};
use crate::{
    facts::{
        Crates,
        Target,
    },
    index::Index,
    testcode::TestCode,
};
use co_facts::{
    Facts,
    Find,
    Stored,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
    HashMap,
};

/// What the lints find in a commit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Lints {
    /// The places that each lint asks about.
    finds: Vec<Find>,
    /// The types that serde writes and reads.
    stored: Vec<Stored>,
    /// The blocks that stand somewhere else too.
    copies: Vec<Copied>,
}

impl Index {
    /// What a change to the files `touched` brings, by the lints, where `before` is the index without it; none where one of
    /// the two was not made by our clippy.
    pub fn brings(&self, before: &Index, touched: &BTreeSet<&str>) -> Option<Vec<Find>> {
        let (after, before) = (self.lints.as_ref()?, before.lints.as_ref()?);
        Some(after.since(before, touched))
    }
}

impl Lints {
    /// Those of a repository's crates.
    pub(crate) fn of(crates: &BTreeMap<Target, Vec<Facts>>, known: &Crates<'_>) -> Lints {
        let all = || crates.values().flatten();
        // A crate is compiled once more with its own tests.
        let finds: BTreeSet<&Find> = all().flat_map(|facts| &facts.finds).collect();
        let mut finds: Vec<Find> = finds.into_iter().cloned().collect();
        finds.extend(Asks::of(crates, known).in_loops());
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
        let stored = all().flat_map(|facts| &facts.stored);
        let stored: BTreeSet<&Stored> =
            stored.filter(|of| !TestCode::is_beside(&of.file)).collect();
        let runs: BTreeSet<_> = all().flat_map(|facts| &facts.runs).collect();
        Lints {
            finds,
            stored: stored.into_iter().cloned().collect(),
            copies: Copied::among(&runs.into_iter().collect::<Vec<_>>()),
        }
    }

    /// What a change to the files `touched` brings, where the lints found `before` without it.
    fn since(&self, before: &Lints, touched: &BTreeSet<&str>) -> Vec<Find> {
        let mut new: Vec<Find> = self.new_places(before);
        new.extend(Stored::changed(&before.stored, &self.stored));
        new.extend(Copied::added(&before.copies, &self.copies));
        new.retain(|find| touched.contains(find.file.as_str()));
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
