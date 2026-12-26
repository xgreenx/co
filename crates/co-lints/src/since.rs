//! The finds of a Rust file that a change brings.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use syn::File;

use crate::{
    change::Edited,
    find::Find,
    free::NotRust,
};

impl Edited<'_> {
    /// What `named` finds in the file after the change and not in the one before, told apart by the keys. Where the file
    /// before does not read, nothing is called new.
    pub(crate) fn new_finds(
        &self,
        named: impl Fn(&File) -> Vec<Find>,
    ) -> Result<Vec<Find>, String> {
        let Some(after) = self.after else {
            return Ok(Vec::new());
        };
        let mut finds = named(&Self::rust(after)?).with_own_keys();
        let Ok(before) = self.before.map(Self::rust).transpose() else {
            return Ok(Vec::new());
        };
        let before = before.map(|file| named(&file)).unwrap_or_default();
        let stood = before.with_own_keys().into_iter().map(|find| find.key);
        let stood: BTreeSet<String> = stood.collect();
        finds.retain(|find| !stood.contains(&find.key));
        Ok(finds)
    }

    /// The file that `text` holds, or why it does not read.
    pub(crate) fn rust(text: &str) -> Result<File, String> {
        syn::parse_file(text).map_err(|why| NotRust::from(why).to_string())
    }

    /// Whether the file serves tests alone, by its folder.
    pub(crate) fn is_test(&self) -> bool {
        self.path
            .split('/')
            .any(|folder| ["tests", "benches", "examples"].contains(&folder))
    }
}

/// The finds of one file.
trait Finds {
    /// Each with a key of its own: the second of one key gets a 2 behind it.
    fn with_own_keys(self) -> Self;
}

impl Finds for Vec<Find> {
    fn with_own_keys(mut self) -> Vec<Find> {
        self.sort_by_key(|find| find.line);
        let mut met: BTreeMap<String, usize> = BTreeMap::new();
        for find in &mut self {
            let times = met.entry(find.key.clone()).or_default();
            *times += 1;
            if *times > 1 {
                find.key = format!("{} {times}", find.key);
            }
        }
        self
    }
}
