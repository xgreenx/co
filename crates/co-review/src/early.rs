//! The words of a review that came while its request was a draft, kept until its reviewer gives a verdict on it.

use std::fmt;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use co_core::{At, Decision, PullRequestRef, Refuses, Replace as _, Sha};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The folder of the kept words, in the store's own.
const FOLDER: &str = "early";

/// What a reviewer wrote on a draft.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Early {
    /// When.
    pub at: At,
    /// The commit it judged.
    pub sha: Option<Sha>,
    /// What it decided; none where its findings hold that.
    pub decision: Option<Decision>,
    /// Its note.
    pub note: String,
    /// Its message for the thread.
    pub text: Option<String>,
    /// Its typed fields, as the file held them.
    pub findings: Option<String>,
}

impl Early {
    /// Whether it says anything that is not written in a moment.
    pub fn speaks(&self) -> bool {
        !self.note.is_empty() || self.text.is_some() || self.findings.is_some()
    }
}

/// The words, under what they were given with.
impl fmt::Display for Early {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "You wrote this at {}", self.at)?;
        if let Some(sha) = &self.sha {
            write!(f, " on {sha}")?;
        }
        writeln!(f, ", while it was a draft, and it is recorded nowhere:")?;
        if let Some(decision) = self.decision {
            writeln!(f, "{decision}")?;
        }
        let said = [Some(&self.note).filter(|note| !note.is_empty()), self.text.as_ref()];
        for text in said.into_iter().flatten() {
            writeln!(f, "{}", text.trim_end())?;
        }
        if let Some(findings) = &self.findings {
            writeln!(f, "its --findings file:\n{}", findings.trim_end())?;
        }
        writeln!(
            f,
            "Read it against the commit of today, then give your verdict with what still holds."
        )
    }
}

/// Why the kept words are not read or not written.
#[derive(Debug, Error)]
#[error("{}: {source}", .path.display())]
pub struct EarlyError {
    /// The file.
    path: PathBuf,
    /// Why.
    source: io::Error,
}

impl Refuses for EarlyError {}

/// The file of what one reviewer wrote on one request.
#[derive(Clone, Debug)]
pub struct EarlyFile(PathBuf);

impl EarlyFile {
    /// The file in the store's own `folder` for `reviewer` on `pr`.
    pub fn of(folder: &Path, reviewer: &str, pr: &PullRequestRef) -> EarlyFile {
        let name = format!("{reviewer}-{}-{}.json", pr.repo, pr.number).replace(['/', ':'], "-");
        EarlyFile(folder.join(FOLDER).join(name))
    }

    /// Keeps `early` in place of what it holds.
    pub fn keep(&self, early: &Early) -> Result<(), EarlyError> {
        let write = || {
            if let Some(folder) = self.0.parent() {
                fs::create_dir_all(folder)?;
            }
            self.0.replace_with(&serde_json::to_vec(early)?)
        };
        write().map_err(|source| self.failed(source))
    }

    /// What it holds; none where nothing is kept.
    pub fn read(&self) -> Result<Option<Early>, EarlyError> {
        match fs::read(&self.0) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            read => read
                .and_then(|text| Ok(Some(serde_json::from_slice(&text)?)))
                .map_err(|source| self.failed(source)),
        }
    }

    /// Lets the words go, as a verdict stands in their place.
    pub fn done(&self) -> Result<(), EarlyError> {
        match fs::remove_file(&self.0) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            removed => removed.map_err(|source| self.failed(source)),
        }
    }

    fn failed(&self, source: io::Error) -> EarlyError {
        EarlyError {
            path: self.0.clone(),
            source,
        }
    }
}
