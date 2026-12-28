//! The search for the company's names in what a run takes to another machine.

use std::path::Path;

use co_command::names::Names;
use co_core::Sha;
use co_run::{
    Readers,
    Search,
};

/// The names, ids and credentials that stop a run's changes.
#[derive(Debug)]
pub struct NameSearch(pub Names);

impl Search for NameSearch {
    fn finds(
        &self,
        clone: &Path,
        base: &Sha,
        commit: &Sha,
        readers: Readers,
    ) -> Result<Option<String>, String> {
        let NameSearch(names) = self;
        // A remote of no clone, so that only `base` counts as sent.
        let push = format!("refs/heads/changes {commit} refs/heads/changes {base}\n");
        let finds = names
            .push(clone, "away", &push)
            .and_then(|finds| match readers {
                Readers::Anybody => Ok(finds),
                Readers::Machine => names.news(clone, base.as_str(), finds),
            })
            .map_err(|error| error.to_string())?;
        Ok((!finds.is_empty()).then(|| finds.to_string()))
    }
}
