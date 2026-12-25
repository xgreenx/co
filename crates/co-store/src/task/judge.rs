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
            _ if asked && self.pin(&pr.repo, files)?.groups().is_some() => said.company(),
            ruling => ruling,
        })
    }

    /// The four facts on which a change of `files` in `repo` moves a pinned line on that line's reviews alone: it
    /// changes that one line and nothing else, its new commit is on main of the line's repository, only ahead of the
    /// one it named, and every check passed there.
    pub fn pin(&self, repo: &Repo, files: &[FileDiff]) -> Result<Pin, GitHubError> {
        let pinned = |file: &FileDiff| {
            self.table
                .pins
                .iter()
                .find(|pin| pin.repo == *repo && pin.path == file.filename)
        };
        let Some(line) = files.iter().find_map(pinned) else {
            return Ok(Pin::Not);
        };
        let made = match files {
            [file] => PinMove::made(self.table, repo, file),
            _ => None,
        };
        let Some(PinMove { line, from, to }) = made else {
            return Ok(Pin::Unproven(format!(
                "it changes more than the `{}` line of {}",
                line.key, line.path
            )));
        };
        if !self.github.contains(&line.of, &from, to.as_str())? {
            return Ok(Pin::Unproven(format!("{}@{to} is not only ahead of {from}", line.of)));
        }
        let commit = Commit {
            repo: line.of.clone(),
            rev: to,
        };
        match commit.prove(self.github) {
            Ok(_) => Ok(Pin::Proven(Proven {
                path: line.path.clone(),
                key: line.key.clone(),
                from,
                commit,
                // `requires = []` asks for no review: an empty group would wait for an approve nobody can give.
                groups: Some(line.requires.clone())
                    .filter(|group| !group.is_empty())
                    .into_iter()
                    .collect(),
            })),
            Err(CommitError::Unread { error, .. }) => Err(*error),
            Err(why) => Ok(Pin::Unproven(why.to_string())),
        }
    }
}

/// What [`Judge::pin`] found of a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pin {
    /// It changes no pinned line's file.
    Not,
    /// It changes one, and a fact fails: which.
    Unproven(String),
    /// All four facts hold.
    Proven(Proven),
}

impl Pin {
    /// The review groups the change needs in place of all others; none unless all four facts hold.
    pub fn groups(self) -> Option<Vec<Group>> {
        match self {
            Pin::Proven(proven) => Some(proven.groups),
            Pin::Not | Pin::Unproven(_) => None,
        }
    }
}

/// A pinned line's move whose four facts hold, in the words its thread keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proven {
    /// The line's file.
    pub path: String,
    /// The line's key.
    pub key: String,
    /// The commit it named.
    pub from: Sha,
    /// The commit it names now.
    pub commit: Commit,
    /// The review groups the move needs in place of all others.
    pub groups: Vec<Group>,
}

impl fmt::Display for Proven {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Proven {
            path,
            key,
            from,
            commit,
            ..
        } = self;
        writeln!(f, "It moves the `{key}` line of {path} to {commit}, as GitHub says:")?;
        writeln!(f, "- it changes that line and nothing else;")?;
        writeln!(f, "- {} is on main of {};", commit.rev, commit.repo)?;
        writeln!(f, "- it is only ahead of {from}, the commit the line named;")?;
        write!(f, "- every check passed there.")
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
