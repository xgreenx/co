//! Every shape of a credential in `approvals.toml`, a message's and a note's.

use std::sync::Arc;

use co_core::{
    Build,
    ConfigError,
    CredentialShapes,
};
use regex::Regex;
use serde::Deserialize;

/// The part of `approvals.toml` that lists them.
#[derive(Deserialize)]
struct Listed {
    threads: CredentialShapes,
    notes: CredentialShapes,
}

/// Their patterns.
#[derive(Debug)]
pub(crate) struct Credentials([Arc<[Regex]>; 2]);

impl Credentials {
    /// Those of `build`.
    pub(crate) fn of(build: &Build) -> Result<Credentials, ConfigError> {
        let Listed { threads, notes } = build.read("approvals.toml")?;
        Ok(Credentials([
            threads.patterns("threads")?,
            notes.patterns("notes")?,
        ]))
    }

    /// Where each credential starts in `text`.
    pub(crate) fn places(&self, text: &str) -> impl Iterator<Item = usize> {
        let kinds = self.0.iter().flat_map(|kinds| kinds.iter());
        kinds
            .flat_map(move |kind| CredentialShapes::each(kind, text))
            .map(|found| found.start())
    }
}
