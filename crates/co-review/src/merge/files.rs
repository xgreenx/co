//! What the files a request's merge makes must pass before it merges, where the company checks its own repository's
//! settings.

use co_core::{
    PullRequestRef,
    Refusal,
    Repo,
    daemon::Route,
};

use crate::merge::MergeRequest;

/// The check of the files a request's merge makes, before it merges.
pub trait HeadFiles {
    /// Whether it checks the merges into `repo`.
    fn checks(&self, repo: &Repo) -> bool;

    /// What the check finds in the files `request`'s merge makes; refused where it cannot check them.
    fn lets(&self, request: &MergeRequest) -> Result<Files, Refusal>;
}

/// What the check found in the files of a merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Files {
    /// Nothing found at the merge, and the line that tells so.
    Clean(String),
    /// What stops no merge, in words: faults that main has already, or members the settings name that the staff lacks.
    Pass(String),
    /// Nothing was checked: the request goes into a repository whose files the check does not know.
    Elsewhere,
    /// Faults that stop it but for the owner's yes, in words.
    Faulty(String),
    /// There is no such merge: the head conflicts with main, in words that name both commits. A move of either alone ends it.
    Conflicts(String),
}

/// `pr.settings`: what the check finds at the merge of an open request with main, in words; none for a request that
/// changes no file the check reads.
pub struct FilesRoute;

impl Route for FilesRoute {
    const NAME: &'static str = "pr.settings";
    type Ask = PullRequestRef;
    type Answer = Option<String>;
    const WRITES: bool = false;
}
