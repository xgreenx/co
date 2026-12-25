//! What is left to do for a pull request whose checks passed: the one command its author runs next, or whose reviews
//! are still to come.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use co_core::{Config, Decision, Group, MANAGER, PullRequestRef, Sha};
use co_store::index::Index;
use co_store::roster::Roster;
use co_store::task::{Carries, ChangedPaths, MissingError, OwnChecks, Task, Turn};

/// What a pull request waits for once its checks passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Left {
    /// Its author, who made it a draft.
    Ready,
    /// The answer to the changes these members ask for, by name.
    Changes(Vec<String>),
    /// An approve of each of these review groups; none where no approve that counts tells which it needs.
    Reviews(Option<Vec<Group>>),
    /// Its merge line, to this member.
    Line(String),
}

impl Left {
    /// How the words on a merge line begin.
    pub(crate) const COMPLETE: &'static str = "Every review is in.";

    /// The notice's words on it for `pr` at `head`, a command written with `co`.
    pub(crate) fn text(&self, pr: &PullRequestRef, head: &Sha, co: &Path) -> String {
        match self {
            Left::Ready => format!("It is a draft: `gh pr ready {pr}` when it is done."),
            Left::Changes(by) => format!("Left: the changes that {} asked for.", by.join(", ")),
            Left::Reviews(Some(groups)) => format!("Left: an approve of {}.", Turn::positions(groups)),
            Left::Reviews(None) => "Left: its reviews; no approve counts at this head.".to_owned(),
            Left::Line(to) => format!(
                "{} Left: `{} msg send {to} --merge {pr} --sha {head} --body-file -`.",
                Left::COMPLETE,
                co.display()
            ),
        }
    }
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
        let against = ballots
            .iter()
            .filter(|(_, verdict)| verdict.decision != Decision::Approve);
        let against: BTreeSet<&str> = against
            .map(|((member, _), verdict)| self.task.reviewer(member, verdict))
            .collect();
        if !against.is_empty() {
            return Ok(Left::Changes(against.into_iter().map(str::to_owned).collect()));
        }
        Ok(match turns.missing(&self.pr, head, &own)? {
            Some(missing) if missing.is_empty() => Left::Line(self.to),
            Some(missing) => Left::Reviews(Some(own.asked_first(&self.pr, &self.task, missing)?)),
            None => Left::Reviews(None),
        })
    }
}
