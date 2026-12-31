//! Which files the code reaches from some entry points, by the calls whose function the compiler knows.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::{
    Index,
    Kind,
    index::How,
};

/// Where a walk down the calls begins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Starts {
    /// Commands, by their words below the program.
    #[serde(default)]
    pub commands: BTreeSet<String>,
    /// Duties, by their names.
    #[serde(default)]
    pub duties: BTreeSet<String>,
    /// Routes, by their names.
    #[serde(default)]
    pub routes: BTreeSet<String>,
    /// Files of which each function is one, by their paths in the repository.
    #[serde(default)]
    pub files: BTreeSet<String>,
}

/// Why nobody can tell what is reached.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoDescent {
    /// The index does not know some of the starts.
    #[error("its index does not know {}", .0.join(", "))]
    Unknown(Vec<String>),
    /// None of the starts calls anything.
    #[error("its index has no call from any of the starts")]
    NoCall,
}

impl Starts {
    /// Each start as a person names it.
    fn named(&self) -> BTreeSet<String> {
        let kinds = [
            (Kind::Command, &self.commands),
            (Kind::Duty, &self.duties),
            (Kind::Route, &self.routes),
        ];
        let entries = kinds.iter().flat_map(|(kind, names)| {
            names.iter().map(move |name| format!("the {kind} `{name}`"))
        });
        entries
            .chain(self.files.iter().map(|file| format!("the file `{file}`")))
            .collect()
    }

    /// The files of all that `index` reaches from here, the starts included and code for tests left out. A call by a trait
    /// alone, on a type that only the running program knows, leads nowhere.
    pub fn reaches(&self, index: &Index) -> Result<BTreeSet<String>, NoDescent> {
        let named = self.named();
        let mut missing = named.clone();
        let mut open = Vec::new();
        for (number, item) in (0_u32..).zip(&index.items) {
            let entry = item.entry.as_ref();
            let entry = entry.map(|(kind, name)| format!("the {kind} `{name}`"));
            let file = &item.at.file;
            let is_in = self.files.contains(file);
            if is_in {
                missing.remove(&format!("the file `{file}`"));
            }
            let is_named = entry.is_some_and(|entry| {
                missing.remove(&entry);
                named.contains(&entry)
            });
            if (is_in && !item.test) || is_named {
                open.push(number);
            }
        }
        if !missing.is_empty() {
            return Err(NoDescent::Unknown(missing.into_iter().collect()));
        }
        let mut below = vec![Vec::new(); index.items.len()];
        for (number, item) in (0_u32..).zip(&index.items) {
            for call in item.callers.iter().filter(|call| call.how == How::Named) {
                if let Some(calls) = below.get_mut(call.by as usize) {
                    calls.push(number);
                }
            }
        }
        let starts: BTreeSet<u32> = open.iter().copied().collect();
        let mut reached = starts.clone();
        while let Some(number) = open.pop() {
            for called in below.get(number as usize).into_iter().flatten() {
                let item = index.items.get(*called as usize);
                if item.is_some_and(|item| !item.test) && reached.insert(*called) {
                    open.push(*called);
                }
            }
        }
        if reached == starts {
            return Err(NoDescent::NoCall);
        }
        let items = reached
            .iter()
            .filter_map(|number| index.items.get(*number as usize));
        Ok(items.map(|item| item.at.file.clone()).collect())
    }
}
