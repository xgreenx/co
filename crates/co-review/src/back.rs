//! The files whose change after an approve brings a pull request back to the reviewer that gave it: the globs its
//! review names as `back`, and those that `co` offers for it.

use std::fmt;

use co_core::{
    ChangeName,
    Config,
    Globs,
    PathRule,
    Repo,
    RoleKey,
};
use co_store::task::{
    BackFiles,
    Task,
    Voice,
};
use indexmap::IndexSet;
use jiff::Timestamp;
use serde::Deserialize;
use thiserror::Error;

use crate::findings::Place;

/// The glob that matches every file.
const EVERY: &str = "**";

/// Why a review's `back` cannot be taken.
#[derive(Debug, Error)]
pub(crate) enum BackError {
    /// It names no file.
    #[error(
        "is empty: name the files whose change brings the request back to you, or \"{EVERY}\" for every file"
    )]
    Empty,
    /// A glob that the thread cannot print on its line.
    #[error("{0:?} is no path: it is blank, or holds a line break or a backtick")]
    Unprinted(String),
    /// One that does not read as a pattern.
    #[error("{0}")]
    Pattern(String),
}

/// The globs of a review's `back`, at least one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<String>")]
pub(crate) struct Back(Vec<String>);

impl TryFrom<Vec<String>> for Back {
    type Error = BackError;

    fn try_from(globs: Vec<String>) -> Result<Back, BackError> {
        if globs.is_empty() {
            return Err(BackError::Empty);
        }
        let unprinted = |glob: &&String| {
            glob.trim().is_empty() || glob.contains(|c: char| c.is_control() || c == '`')
        };
        if let Some(glob) = globs.iter().find(unprinted) {
            return Err(BackError::Unprinted(glob.clone()));
        }
        Globs::new(globs.clone()).map_err(|why| BackError::Pattern(why.to_string()))?;
        Ok(Back(globs))
    }
}

impl Back {
    /// Them, as written.
    pub(crate) fn globs(&self) -> &[String] {
        &self.0
    }
}

/// Whom a `back` is offered to, on a change of `files`.
pub(crate) struct Approver<'a> {
    pub(crate) config: &'a Config,
    pub(crate) task: &'a Task,
    pub(crate) pr: &'a ChangeName,
    /// Its repository.
    pub(crate) repo: &'a Repo,
    pub(crate) voice: Voice<'a>,
    pub(crate) role: &'a RoleKey,
    pub(crate) files: &'a [String],
    pub(crate) now: Timestamp,
}

impl Approver<'_> {
    /// Whether its approve has to name them: `co` calls the request's reviewers, so it calls this one again.
    pub(crate) fn asked(&self) -> bool {
        self.task
            .calls_reviewers(self.pr, &self.config.routing, self.now)
    }

    /// Every file where a tag asks for its role; else what its last approve named, the files that its findings are in and
    /// the globs by which the change's paths ask for its role. It may be none.
    pub(crate) fn offer(&self) -> Offer {
        let role = self.role.as_str();
        let tagged = self.task.tagged_groups(self.pr);
        if tagged.into_iter().flatten().any(|asked| asked == role) {
            return Offer(vec![EVERY.to_owned()]);
        }
        let given = self.task.verdicts_of(self.pr, self.voice, self.role);
        let named = given.iter().rev().find(|verdict| !verdict.back.is_empty());
        let named = named.map_or(&[][..], |verdict| &verdict.back);
        let held = BackFiles::of(named);
        let found =
            given
                .iter()
                .flat_map(|verdict| &verdict.findings)
                .flat_map(|found| {
                    let place = Place(&found.place);
                    self.files
                        .iter()
                        .filter(move |file| place.names(file).is_some())
                });
        let found = found.filter(|file| !held.hold(file));
        let globs: IndexSet<&str> = named
            .iter()
            .chain(found)
            .map(String::as_str)
            .chain(self.routed())
            .collect();
        Offer(globs.into_iter().map(str::to_owned).collect())
    }

    /// The globs of the path rules that ask for its role, each that matches a file of the change.
    fn routed(&self) -> impl Iterator<Item = &str> {
        let routing = &self.config.routing;
        let asks = |rule: &&PathRule| {
            let groups = routing
                .importance
                .get(&rule.importance)
                .into_iter()
                .flatten();
            groups
                .flatten()
                .any(|reviewer| reviewer == self.role.as_str())
        };
        let globs = routing.paths.iter().filter(asks).flat_map(|rule| {
            let globs = rule.globs.globs.iter().map(String::as_str);
            globs.map(move |glob| (rule, glob))
        });
        let matches = |rule: &PathRule, glob: &str| {
            let one = Globs::new(vec![glob.to_owned()]);
            let mut files = self.files.iter();
            files.any(|file| {
                rule.matches(self.repo.as_str(), file)
                    && one.as_ref().is_ok_and(|one| one.holds(file))
            })
        };
        globs
            .filter(move |(rule, glob)| matches(rule, glob))
            .map(|(_, glob)| glob)
    }
}

/// What `co` offers a reviewer as the `back` of its approve, and says of it.
pub(crate) struct Offer(Vec<String>);

impl Offer {
    /// The files, folders and patterns.
    pub(crate) fn globs(&self) -> &[String] {
        &self.0
    }

    /// Whether it holds a file. An approve that names none is refused where it does; else any change brings the request
    /// back to its reviewer.
    pub(crate) fn any(&self) -> bool {
        !self.0.is_empty()
    }
}

impl fmt::Display for Offer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "An approve names the files whose change after it brings the request back to you, as paths, folders \
             (`src/**`) or patterns; \"{EVERY}\" is every file. In the findings file: "
        )?;
        match self.0.as_slice() {
            [] => write!(
                f,
                "\"back\": [\"<file>\"]. co has none to offer: name those you answer for, else any change does."
            ),
            globs => write!(
                f,
                "\"back\": {globs:?}. That is what co offers: take it, add to it or strike from it."
            ),
        }
    }
}
