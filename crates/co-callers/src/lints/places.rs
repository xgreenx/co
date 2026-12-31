//! What our lints find in the scripts or the contracts of a commit, and which of it a change brings.

use crate::index::EachText;
use co_facts::Find;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
};

/// The lints whose place may stand in a file that the change leaves alone, where that was read before it too: the last use
/// went from another one, or another one now opens it.
const ANYWHERE: [&str; 3] = ["contract-hole", "open-list-loop", "unused-code"];

/// A place that a lint asks about.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Place {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) lint: String,
    /// The names that it is about, such as the flags that stand for one state.
    pub(crate) of: Vec<String>,
    /// How large it is, such as the branches of a chain; none where its names say it all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) size: Option<u32>,
    pub(crate) says: String,
}

/// What the lints find in the scripts or in the contracts of a commit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Places {
    /// The files that were read.
    read: BTreeSet<String>,
    places: Vec<Place>,
}

impl Place {
    /// Whether it is no worse than `stood`, a place of the same lint: all its names were there, and it did not grow.
    fn is_within(&self, stood: &Place) -> bool {
        self.lint == stood.lint
            && self.size <= stood.size
            && self.of.iter().all(|name| stood.of.contains(name))
    }

    /// What it is known by in its file, the `times`th of its kind there.
    fn key(&self, times: u32) -> String {
        let mut key = self.of.join(" ");
        if let Some(size) = self.size {
            key.push_str(&format!(":{size}"));
        }
        if times > 1 {
            key.push_str(&format!(" {times}"));
        }
        key
    }
}

impl EachText for Places {
    fn each_text(&mut self, mend: &mut impl FnMut(&mut String)) {
        for place in &mut self.places {
            place.of.iter_mut().for_each(&mut *mend);
            mend(&mut place.says);
        }
    }
}

impl Places {
    /// The `places` that they found in the files that were `read`.
    pub(crate) fn of(mut places: Vec<Place>, read: BTreeSet<String>) -> Places {
        places.sort_unstable();
        Places { read, places }
    }

    /// Each file that they name.
    pub(crate) fn files(&self) -> impl Iterator<Item = &str> {
        let places = self.places.iter().map(|place| place.file.as_str());
        self.read.iter().map(String::as_str).chain(places)
    }

    /// The name of the lint of each place.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.places.iter().map(|place| place.lint.as_str())
    }

    /// Whether it read any file.
    pub(crate) fn any_read(&self) -> bool {
        !self.read.is_empty()
    }

    /// Whether the compiler read `file`.
    pub(crate) fn has_read(&self, file: &str) -> bool {
        self.read.contains(file)
    }

    /// What a change to the files `touched` brings, where the lints found `before` without it. A place that lost a branch or a
    /// flag, or that moved to another file, is none.
    pub(crate) fn since(&self, before: &Places, touched: &BTreeSet<&str>) -> Vec<Find> {
        let mut met: BTreeMap<(&str, &str, String), u32> = BTreeMap::new();
        let mut new: Vec<(&Place, String)> = Vec::new();
        for place in &self.places {
            let own = (place.file.as_str(), place.lint.as_str(), place.key(1));
            let times = met.entry(own).or_default();
            *times += 1;
            new.push((place, place.key(*times)));
        }
        // The largest first: a small new one must not take the place of a large one that stood.
        new.sort_by_key(|(place, _)| Reverse(place.size));
        let mut stood: Vec<&Place> = before.places.iter().collect();
        for in_its_file in [true, false] {
            new.retain(|(place, _)| {
                let same = stood.iter().position(|stood| {
                    (!in_its_file || place.file == stood.file) && place.is_within(stood)
                });
                same.map(|at| stood.swap_remove(at)).is_none()
            });
        }
        let new = new.into_iter().filter(|(place, _)| {
            touched.contains(place.file.as_str())
                || (ANYWHERE.contains(&place.lint.as_str())
                    && before.has_read(&place.file))
        });
        let mut finds: Vec<Find> = new
            .map(|(place, key)| Find {
                file: place.file.clone(),
                line: place.line,
                lint: place.lint.clone(),
                key,
                says: place.says.clone(),
            })
            .collect();
        finds.sort_unstable();
        finds
    }
}
