//! What is left to do for a pull request whose checks passed: its merge line, or whose reviews are still to come.

use std::{
    error::Error,
    sync::Arc,
};

use co_core::{
    Config,
    Decision,
    Group,
    MANAGER,
    PullRequestRef,
    Refusal,
    Sha,
};
use co_github::{
    FileDiff,
    GitHubError,
};
use co_store::{
    index::Index,
    roster::{
        Absent,
        Roster,
    },
    task::{
        Carries,
        ChangedPaths,
        MissingError,
        OwnChecks,
        Task,
    },
};

use crate::unsaid::{
    Unsaid,
    Words,
};

/// What a pull request waits for once its checks passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Left {
    /// The answer to the changes a member asks for.
    Changes,
    /// An approve of each of these review groups; empty where no approve that counts tells which it needs.
    Reviews(Vec<Group>),
    /// The word of others on the decision by which it is to merge.
    Word(Unsaid),
    /// Its merge line, to this member.
    Line(String),
}

/// Why what a pull request waits for was not read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LeftError<E: Error + 'static> {
    /// Its reviews were not.
    #[error(transparent)]
    Reviews(#[from] MissingError<E>),
    /// The decision that it names, or whose merge it is, was not.
    #[error("{0}")]
    Word(Refusal),
}

/// An open pull request in the task that holds its reviews.
pub(crate) struct Reviewed {
    pr: PullRequestRef,
    task: Arc<Task>,
    /// Whether its author may stand for the reviews every pull request needs.
    own: bool,
    /// The tasks that link it and ask the owner about each merge.
    asking: Vec<Arc<Task>>,
    /// Who takes its merge line, by name.
    to: String,
}

impl Reviewed {
    /// `pr` as `index` holds it; none where no task links it, or where it merged or closed. Its merge line goes to who
    /// runs the task and is not `author`, those `gone` aside.
    pub(crate) fn of(
        pr: &PullRequestRef,
        author: &str,
        (index, roster): (&Index, &Roster),
        gone: &Absent,
        config: &Config,
    ) -> Option<Reviewed> {
        let task = index.task_of(&pr.into()).ok().flatten()?;
        if task.settled.contains_key(pr) {
            return None;
        }
        let links = index.tasks().filter(|task| task.prs.contains_key(pr));
        Some(Reviewed {
            pr: pr.clone(),
            own: OwnChecks::<()>::allowed(&config.approvals.merge, pr, links),
            asking: index
                .tasks()
                .filter(|task| task.asks_owner(pr))
                .filter_map(|task| index.share(task))
                .collect(),
            to: task
                .lead_beside(author, gone)
                .map_or(MANAGER, |lead| task.name_of(lead, roster))
                .to_owned(),
            task: index.share(task)?,
        })
    }

    /// What it waits for at `head`, by the paths it changes as `files` tells them and by all of its files as `diffs` does,
    /// which is asked where it names a decision alone.
    pub(crate) fn left<D: AsRef<[FileDiff]>, C: Carries + ?Sized>(
        self,
        (head, words): (&Sha, &Words<'_>),
        files: &impl ChangedPaths,
        diffs: impl FnOnce() -> Result<Option<D>, GitHubError>,
        carry: &mut C,
    ) -> Result<Left, LeftError<C::Error>> {
        let own = OwnChecks {
            config: words.config,
            files,
            allowed: self.own,
            is_merged: false,
        };
        let mut turns = self.task.turns(carry);
        let ballots = turns
            .ballots(&(&self.pr).into(), Some(head), None)
            .map_err(MissingError::Carry)?;
        if ballots
            .everyones()
            .any(|(_, verdict)| verdict.decision != Decision::Approve)
        {
            return Ok(Left::Changes);
        }
        Ok(match turns.missing(&self.pr, head, &own)? {
            Some(missing) if missing.is_empty() => {
                let asking = self.asking.iter().map(Arc::as_ref);
                let said = turns
                    .said(&self.pr, Some(head), asking)
                    .map_err(MissingError::Carry)?;
                let unsaid = words.unsaid(&self.task, (&self.pr, head), &said, diffs);
                match unsaid.map_err(LeftError::Word)? {
                    Some(unsaid) => Left::Word(unsaid),
                    None => Left::Line(self.to),
                }
            }
            Some(missing) => {
                let first = own.asked_first(&self.pr, &self.task, missing);
                Left::Reviews(first.map_err(MissingError::from)?)
            }
            None => Left::Reviews(Vec::new()),
        })
    }
}
