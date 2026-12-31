//! Which languages a commit is read in, and what a machine lacks for it.

use std::{
    collections::BTreeSet,
    path::Path,
};

use crate::{
    Build,
    Files,
    NoPart,
    contracts::Contracts,
    missing::Language,
    typescript::TypeScript,
};

impl Files<'_> {
    /// Each language that the commit holds a project of.
    pub fn languages(&self) -> Result<Vec<Language>, NoPart> {
        let paths = self.paths()?;
        let each = [
            (Language::Rust, Build::is_among(&paths)),
            (Language::Scripts, TypeScript::is_among(&paths)),
            (Language::Solidity, Contracts::is_among(&paths)),
        ];
        let held = each.into_iter().filter(|(_, is_held)| *is_held);
        Ok(held.map(|(language, _)| language).collect())
    }

    /// What is missing below the folder `home` to read its contracts, a sentence each without its full stop.
    pub fn contracts_lack(&self, home: &Path) -> Result<BTreeSet<String>, NoPart> {
        Contracts::lacks(self, home)
    }
}
