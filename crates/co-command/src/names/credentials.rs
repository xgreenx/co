//! Every shape of a credential in `approvals.toml`, a message's and a note's.

use std::{
    ops::RangeInclusive,
    sync::Arc,
};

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

/// How the line that opens a key begins; its end has `END` in place of `BEGIN`.
const OPENS: &str = "-----BEGIN ";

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

    /// The lines of `text` that each credential stands on, counted from 0. What follows the line that opens a key is part of
    /// it, up to the line that closes it, or to the end of the text where none does.
    pub(crate) fn lines(
        &self,
        text: &str,
    ) -> impl Iterator<Item = RangeInclusive<usize>> {
        let line = |at: usize| text[..at].matches('\n').count();
        let kinds = self.0.iter().flat_map(|kinds| kinds.iter());
        kinds
            .flat_map(move |kind| CredentialShapes::each(kind, text))
            .map(move |found| {
                let opening = found.as_str().find(OPENS).map(|at| &found.as_str()[at..]);
                let end = opening.map_or(found.end(), |opening| {
                    let closing = opening.replacen("BEGIN", "END", 1);
                    let closes = text[found.end()..].find(&closing);
                    closes.map_or(text.len(), |at| found.end() + at)
                });
                line(found.start())..=line(end)
            })
    }
}
