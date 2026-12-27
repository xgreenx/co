//! The functions and constants that nothing outside tests names.

use crate::{
    Place,
    index::{
        How,
        Item,
    },
    lines::crate_folder,
};
use co_facts::Find;
use serde::{
    Deserialize,
    Serialize,
};
use std::collections::{
    HashMap,
    HashSet,
};

/// The lint's name.
const LINT: &str = "no-caller";

/// A function or constant that nothing outside tests names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Uncalled {
    at: Place,
    name: String,
}

impl Uncalled {
    /// Those among `items` that somebody has to name for them to run: none is a type, an entry point or a test's, and none
    /// stands at one of the places `handed`, which others call. None is told of a crate that no program calls, itself
    /// or through others: tests use it, or other projects.
    pub(crate) fn among(items: &[Item], handed: &HashSet<(&str, u32)>) -> Vec<Uncalled> {
        let item = |number: u32| items.get(number as usize);
        let mut calls: HashMap<&str, HashSet<&str>> = HashMap::new();
        for own in items {
            let folder = crate_folder(&own.at.file);
            let named = own.callers.iter().filter(|call| call.how == How::Named);
            for by in named.filter_map(|call| item(call.by)).filter(|by| !by.test) {
                let by = crate_folder(&by.at.file);
                calls.entry(by).or_default().insert(folder);
            }
        }
        let programs = items.iter().filter(|own| own.name == "main" && !own.test);
        let mut next: Vec<&str> =
            programs.map(|own| crate_folder(&own.at.file)).collect();
        let mut serving: HashSet<&str> = HashSet::new();
        while let Some(folder) = next.pop() {
            if serving.insert(folder) {
                next.extend(calls.get(folder).into_iter().flatten());
            }
        }
        let uncalled = (0..).zip(items).filter(|(number, own)| {
            let name = own.name.rsplit("::").next().unwrap_or_default();
            !own.is_type
                && !own.test
                && !own.off
                && own.entry.is_none()
                && !["main", "_"].contains(&name)
                && !own.is_called(*number, items)
                && !handed.contains(&(own.at.file.as_str(), own.at.line))
                && serving.contains(crate_folder(&own.at.file))
        });
        let mut uncalled: Vec<Uncalled> = uncalled
            .map(|(_, own)| Uncalled {
                at: own.at.clone(),
                name: own.name.clone(),
            })
            .collect();
        uncalled.sort_unstable();
        uncalled
    }

    /// Of `after` those that a change brings, where `stands` are the items with it and `stood` those without: the new ones,
    /// and the ones whose last caller it takes out. An item that nobody called before either is no news, also where it
    /// stood in another file.
    pub(crate) fn since(
        after: &[Uncalled],
        stands: &[Item],
        stood: &[Item],
    ) -> Vec<Find> {
        let mut called: HashMap<(&str, &str), bool> = HashMap::new();
        for (number, item) in (0..).zip(stood).filter(|(_, item)| !item.off) {
            *called.entry(item.file_and_name()).or_default() |=
                item.is_called(number, stood);
        }
        let stands: HashSet<(&str, &str)> =
            stands.iter().map(Item::file_and_name).collect();
        let moved: HashSet<&str> = called
            .iter()
            .filter(|(place, called)| !**called && !stands.contains(*place))
            .map(|((_, name), _)| *name)
            .collect();
        let finds = after.iter().filter_map(|Uncalled { at, name }| {
            let says = match called.get(&(at.file.as_str(), name.as_str())) {
                Some(false) => return None,
                Some(true) => {
                    format!("the change takes the last caller of `{name}` outside tests")
                }
                None if moved.contains(name.as_str()) => return None,
                None => format!("nothing outside tests calls the new `{name}`"),
            };
            Some(Find {
                file: at.file.clone(),
                line: at.line,
                lint: LINT.to_owned(),
                key: name.clone(),
                says,
            })
        });
        finds.collect()
    }
}

impl Item {
    /// Its file and its name, which stay where its line moves.
    fn file_and_name(&self) -> (&str, &str) {
        (&self.at.file, &self.name)
    }

    /// Whether one of `items` outside tests names it, the item `number` of them.
    fn is_called(&self, number: u32, items: &[Item]) -> bool {
        self.callers.iter().any(|call| {
            let by = items.get(call.by as usize);
            call.by != number && by.is_some_and(|by| !by.test)
        })
    }
}
