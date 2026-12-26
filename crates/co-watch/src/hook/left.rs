//! What is left to do for a pull request whose checks passed: its merge line, or whose reviews are still to come.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    Config,
    Decision,
    Group,
    MANAGER,
    PullRequestRef,
    Sha,
};
use co_store::{
    index::Index,
    roster::Roster,
    task::{
        Carries,
        ChangedPaths,
        MissingError,
        OwnChecks,
        Task,
    },
};

/// What a pull request waits for once its checks passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Left {
    /// The answer to the changes a member asks for.
    Changes,
    /// An approve of each of these review groups; empty where no approve that counts tells which it needs.
    Reviews(Vec<Group>),
    /// Its merge line, to this member.
    Line(String),
}

/// An open pull request in the task that holds its reviews.
pub(crate) struct Reviewed {
    pr: PullRequestRef,
    task: Arc<Task>,
    /// Whether its author may stand for the reviews every pull request needs.
    own: bool,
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
        mut gone: BTreeSet<String>,
        config: &Config,
    ) -> Option<Reviewed> {
        let task = index.task_of(&pr.into()).ok().flatten()?;
        if task.settled.contains_key(pr) {
            return None;
        }
        gone.insert(author.to_owned());
        let links = index.tasks().filter(|task| task.prs.contains_key(pr));
        Some(Reviewed {
            pr: pr.clone(),
            own: OwnChecks::<()>::allowed(&config.approvals.merge, pr, links),
            to: task
                .lead(&gone)
                .map_or(MANAGER, |lead| task.name_of(lead, roster))
                .to_owned(),
            task: index.share(task)?,
        })
    }

    /// What it waits for at `head`.
    pub(crate) fn left<F: ChangedPaths, C: Carries + ?Sized>(
        self,
        head: &Sha,
        config: &Config,
        files: &F,
        carry: &mut C,
    ) -> Result<Left, MissingError<C::Error>> {
        let own = OwnChecks {
            config,
            files,
            allowed: self.own,
        };
        let mut turns = self.task.turns(carry);
        let ballots = turns
            .ballots(&(&self.pr).into(), Some(head), None)
            .map_err(MissingError::Carry)?;
        if ballots
            .values()
            .any(|verdict| verdict.decision != Decision::Approve)
        {
            return Ok(Left::Changes);
        }
        Ok(match turns.missing(&self.pr, head, &own)? {
            Some(missing) if missing.is_empty() => Left::Line(self.to),
            Some(missing) => {
                Left::Reviews(own.asked_first(&self.pr, &self.task, missing)?)
            }
            None => Left::Reviews(Vec::new()),
        })
    }
}
