//! Whose merge a pull request is, judged one way for its merge and for all that tell of it.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

use co_core::{Changed, Critical, Decision, MergeTable, PullRequestRef, Repo, Ruling, Verdict};
use co_github::{FileDiff, GitHub, GitHubError};
use indexmap::IndexMap;
use jiff::Timestamp;

use super::{Carries, Turns};

/// Each check that an approve counted at a pull request's head says, by its reviewer's role.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said(Vec<(String, String)>);

impl Said {
    /// Whether an approve of `role` says `check`.
    pub fn holds(&self, role: &str, check: &str) -> bool {
        self.0.iter().any(|(by, said)| by == role && said == check)
    }

    /// Whose merge a change of `files` in `repo` is by `table`, where these checks count at its head.
    pub fn ruling(&self, table: &MergeTable, repo: &Repo, files: &[FileDiff]) -> Ruling {
        let changed: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        table.ruling(repo, &changed, |role, check| self.holds(role, check))
    }
}

impl<C: Carries + ?Sized> Turns<'_, '_, C> {
    /// The checks that count at `sha` of the PR `url`: each role's last verdict there says them, where it approves.
    pub fn said(&mut self, url: &str, sha: Option<&str>) -> Result<Said, C::Error> {
        let last: IndexMap<&str, &Verdict> = self
            .ballots(url, sha, None)?
            .into_iter()
            .map(|((_, role), verdict)| (role, verdict))
            .collect();
        let approves = last.into_iter().filter(|(_, last)| last.decision == Decision::Approve);
        let checks =
            approves.flat_map(|(role, last)| last.checks.iter().map(move |check| (role.to_owned(), check.clone())));
        Ok(Said(checks.collect()))
    }
}

/// Who merges: the merge table over the files GitHub lists.
pub struct Judge<'a, G: ?Sized> {
    /// The table.
    pub table: &'a MergeTable,
    /// What lists the files.
    pub github: &'a G,
}

impl<G: ?Sized> fmt::Debug for Judge<'_, G> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Judge")
            .field("table", self.table)
            .finish_non_exhaustive()
    }
}

impl<G: GitHub + ?Sized> Judge<'_, G> {
    /// Whose merge `pr` is, when `said` holds the checks that count at its head. A list of files GitHub may have cut
    /// short leaves it to the owner.
    pub fn ruling(&self, pr: &PullRequestRef, said: &Said) -> Result<Ruling, GitHubError> {
        Ok(self.over(pr, said, self.listed(pr)?.as_deref()))
    }

    /// The files `pr` changes; none where GitHub may have cut their list short.
    fn listed(&self, pr: &PullRequestRef) -> Result<Option<Vec<FileDiff>>, GitHubError> {
        match self.github.pr_files(pr) {
            Err(GitHubError::Capped { .. }) => Ok(None),
            read => read.map(Some),
        }
    }

    /// Whose merge a change of `files` is.
    fn over(&self, pr: &PullRequestRef, said: &Said, files: Option<&[FileDiff]>) -> Ruling {
        files.map_or(Ruling::Owner(Critical::Unlisted), |files| {
            said.ruling(self.table, &pr.repo, files)
        })
    }
}

/// How long a list of files is kept: a new base changes it at the same head.
const KEPT: Duration = Duration::from_secs(60 * 60);

/// The files of each pull request asked about, read from GitHub once for each head and hour, whoever asks.
#[derive(Debug, Default)]
pub struct KeptFiles(Mutex<BTreeMap<PullRequestRef, Listed>>);

/// The files a pull request changes at a head, as GitHub listed them at a moment.
#[derive(Debug)]
struct Listed {
    head: Option<String>,
    at: Timestamp,
    files: Option<Vec<FileDiff>>,
}

impl KeptFiles {
    /// What `judge` rules on `pr` at `head`, by the files read there within the hour before `now`, else read by it.
    pub fn ruling<G: GitHub + ?Sized>(
        &self,
        judge: &Judge<'_, G>,
        (pr, head): (&PullRequestRef, Option<&str>),
        said: &Said,
        now: Timestamp,
    ) -> Result<Ruling, GitHubError> {
        let mut kept = self.0.lock().unwrap_or_else(|p| p.into_inner());
        kept.retain(|_, listed| now.duration_since(listed.at).unsigned_abs() < KEPT);
        if let Some(listed) = kept.get(pr).filter(|listed| listed.head.is_some() == head.is_some()) {
            return Ok(judge.over(pr, said, listed.files.as_deref()));
        }
        let files = judge.listed(pr)?;
        let ruling = judge.over(pr, said, files.as_deref());
        let head = head.map(str::to_owned);
        kept.insert(pr.clone(), Listed { head, at: now, files });
        drop(kept);
        Ok(ruling)
    }
}
