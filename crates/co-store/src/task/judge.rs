//! Whose merge a pull request is, judged one way for its merge and for all that tell of it.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

use co_core::{
    Changed, Critical, Decision, Group, HeldBy, MergeTable, PullRequestRef, Repo, Ruling, Sha, Verdict, Whole as _,
};
use co_github::{Commit, CommitError, FileDiff, GitHub, GitHubError};
use indexmap::IndexMap;
use jiff::Timestamp;

use super::pins::PinMove;
use super::{Carries, Task, Turns};

/// What the tasks that link a pull request say of its merge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// Each check that an approve counted at its head says, by its reviewer's role.
    checks: Vec<(String, String)>,
    /// The task that asks the owner about each of its merges.
    asking: Option<String>,
}

impl Said {
    /// Whether an approve of `role` says `check`.
    pub fn holds(&self, role: &str, check: &str) -> bool {
        self.checks.iter().any(|(by, said)| by == role && said == check)
    }

    /// Whose merge one is that the table leaves to the company: the owner's while a task asks them.
    fn company(&self) -> Ruling {
        match &self.asking {
            Some(task) => Ruling::Owner(Critical::Task(task.clone())),
            None => Ruling::Company,
        }
    }
}

impl<C: Carries + ?Sized> Turns<'_, '_, C> {
    /// What counts at `sha` of `pr`: the checks each role's last verdict there says, where it approves, and the
    /// first of `tasks`, open or closed, that links it and asks the owner about its merges.
    pub fn said<'a>(
        &mut self,
        pr: &PullRequestRef,
        sha: Option<&Sha>,
        tasks: impl IntoIterator<Item = &'a Task>,
    ) -> Result<Said, C::Error> {
        let last: IndexMap<&str, &Verdict> = self
            .ballots(&pr.into(), sha, None)?
            .into_iter()
            .map(|((_, role), verdict)| (role, verdict))
            .collect();
        let approves = last.into_iter().filter(|(_, last)| last.decision == Decision::Approve);
        let checks =
            approves.flat_map(|(role, last)| last.checks.iter().map(move |check| (role.to_owned(), check.clone())));
        Ok(Said {
            checks: checks.collect(),
            asking: tasks
                .into_iter()
                .find(|task| task.asks_owner(pr))
                .map(|task| task.id.clone()),
        })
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
        self.over(pr, said, self.github.whole_files(pr)?.as_deref())
    }

    /// Whose merge a change of `files` is, when `said` holds the checks that count; the owner's where the list may be cut
    /// short. A pinned line that moves to a proven commit waits for no check of a reviewer.
    pub fn over(&self, pr: &PullRequestRef, said: &Said, files: Option<&[FileDiff]>) -> Result<Ruling, GitHubError> {
        let Some(files) = files else {
            return Ok(Ruling::Owner(Critical::Unlisted));
        };
        let changed: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        let ruling = self
            .table
            .ruling(&pr.repo, &changed, |role, check| said.holds(role, check));
        let asked = matches!(
            ruling,
            Ruling::Owner(Critical::Path {
                why: HeldBy::Asked { .. },
                ..
            })
        );
        Ok(match ruling {
            Ruling::Company => said.company(),
            _ if asked && self.pinned(&pr.repo, files)?.is_some() => said.company(),
            ruling => ruling,
        })
    }

    /// The review groups that a change of `files` in `repo` needs in place of all others, where it moves one pinned
    /// line alone, to a later commit that GitHub proves. None for any other change.
    pub fn pinned(&self, repo: &Repo, files: &[FileDiff]) -> Result<Option<Vec<Group>>, GitHubError> {
        let [file] = files else {
            return Ok(None);
        };
        let Some(PinMove { line, from, to }) = PinMove::made(self.table, repo, file) else {
            return Ok(None);
        };
        if !self.github.contains(&line.of, &from, to.as_str())? {
            tracing::info!(of = %line.of, %from, %to, "the pinned commit does not follow");
            return Ok(None);
        }
        let commit = Commit {
            repo: line.of.clone(),
            rev: to,
        };
        match commit.prove(self.github) {
            // `requires = []` asks for no review: an empty group would wait for an approve nobody can give.
            Ok(_) => Ok(Some(
                Some(line.requires.clone()).filter(|group| !group.is_empty()).into_iter().collect(),
            )),
            Err(CommitError::Unread { error, .. }) => Err(*error),
            Err(why) => {
                tracing::info!(%why, "the pinned commit is not proven");
                Ok(None)
            }
        }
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
    head: Option<Sha>,
    at: Timestamp,
    files: Option<Vec<FileDiff>>,
}

impl KeptFiles {
    /// What `judge` rules on `pr` at `head`, by the files read there within the hour before `now`, else read by it.
    pub fn ruling<G: GitHub + ?Sized>(
        &self,
        judge: &Judge<'_, G>,
        (pr, head): (&PullRequestRef, Option<&Sha>),
        said: &Said,
        now: Timestamp,
    ) -> Result<Ruling, GitHubError> {
        let mut kept = self.0.lock().whole();
        kept.retain(|_, listed| now.duration_since(listed.at).unsigned_abs() < KEPT);
        if let Some(listed) = kept.get(pr).filter(|listed| listed.head.as_ref() == head) {
            return judge.over(pr, said, listed.files.as_deref());
        }
        let files = judge.github.whole_files(pr)?;
        let ruling = judge.over(pr, said, files.as_deref())?;
        let head = head.cloned();
        kept.insert(pr.clone(), Listed { head, at: now, files });
        drop(kept);
        Ok(ruling)
    }
}
