//! `recalls.jsonl` beside the duties' records: of each push to a request that somebody approved before, whom the files
//! that each approve names would have called, and why. A push may stand there twice, where the daemon started anew.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::PathBuf;

use co_core::{At, PullRequestRef, Sha};
use co_store::task::Look;
use serde::{Deserialize, Serialize};

/// One push.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Push {
    /// When it was looked at.
    pub at: At,
    /// The request.
    pub pr: PullRequestRef,
    /// Its task.
    pub task: String,
    /// The commit pushed.
    pub head: Sha,
    /// The tip of its base then.
    pub base: Sha,
    /// Whether every reviewer was called all the same.
    pub enforced: bool,
    /// Each reviewer whose last verdict was given at an earlier commit.
    pub readers: Vec<Reader>,
}

/// A reviewer of a push.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reader {
    /// Its name.
    pub name: String,
    /// Its position.
    pub role: String,
    /// The commit it judged.
    pub given: Option<Sha>,
    /// The tip of the base it judged that on.
    pub given_base: Option<Sha>,
    /// The files its approve names; none where it was not asked.
    pub back: Vec<String>,
    /// The files that changed since; none where its approve reads the request as it is.
    pub changed: Vec<String>,
    /// The new ones.
    pub new: Vec<String>,
    /// Why it would have been called; none where not.
    pub called: Option<String>,
}

impl Reader {
    /// The reviewer of `look`, by its `name`.
    pub fn of(look: &Look<'_>, name: &str) -> Reader {
        Reader {
            name: name.to_owned(),
            role: look.verdict.role.to_string(),
            given: look.verdict.sha.clone(),
            given_base: look.verdict.base_sha.clone(),
            back: look.verdict.back.clone(),
            changed: look.step.changed.iter().cloned().collect(),
            new: look.step.new.iter().cloned().collect(),
            called: look.recall.as_ref().map(ToString::to_string),
        }
    }
}

/// The file of the pushes.
#[derive(Clone, Debug)]
pub struct Pushes(pub PathBuf);

impl Pushes {
    /// The file's name.
    pub const FILE: &str = "recalls.jsonl";

    /// Writes `push` at its end, in one write.
    pub fn add(&self, push: &Push) -> io::Result<()> {
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut line = serde_json::to_vec(push)?;
        line.push(b'\n');
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.0)?
            .write_all(&line)
    }
}
