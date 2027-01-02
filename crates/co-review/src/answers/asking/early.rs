//! What an author answers before a pull request is open to its reviewers.

use std::{
    fmt,
    sync::Arc,
};

use co_core::Repo;
use co_github::{
    GitHub,
    github::pull_request::PullRequest,
};
use co_lints::{
    Kept,
    Linted,
};
use co_store::{
    Row,
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};

use super::{
    AskedAt,
    AskedHead,
    AskedOfAuthor,
    HeadTexts,
    Standing,
};
use crate::{
    answers::{
        Callers,
        bonded::Sides,
    },
    company::{
        Company,
        CompanyError,
    },
};

/// What `co` itself found in the code of a change.
#[derive(Clone, Copy, Debug, Default)]
pub struct CodeChecks<'a> {
    /// By its lints; none where their places are not asked about.
    pub linted: Option<&'a Linted>,
    /// By the checks that the repository keeps; none where it keeps none.
    pub kept: Option<&'a Kept>,
}

/// The task that a member's pull request is for, before it is linked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskedTask {
    /// This one, by its id.
    One(String),
    /// One of several that fit alike.
    OneOf,
}

impl fmt::Display for AskedTask {
    /// Its id, or the place in a command where the member writes it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AskedTask::One(id) => f.write_str(id),
            AskedTask::OneOf => f.write_str("<task>"),
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The open task on which the caller works in `repo`, or in any repository without one: of several the one where it
    /// took an open row there. None where it works on none, or no question is on.
    pub fn asked_in(
        &self,
        repo: Option<&Repo>,
    ) -> Result<Option<AskedTask>, CompanyError> {
        if !self.asks_authors(repo)? {
            return Ok(None);
        }
        let listing = self.store.as_ref().tasks()?;
        let works = |repos: &[Repo]| repo.is_none_or(|repo| repos.contains(repo));
        let open = listing
            .tasks
            .iter()
            .map(Arc::as_ref)
            .filter(|task| task.open());
        let fits: Vec<&Task> = open
            .filter(|task| task.member_of(&self.session).is_some() && works(&task.repos))
            .collect();
        let took: Vec<&Task> = fits
            .iter()
            .copied()
            .filter(|task| self.took_in(task, repo))
            .collect();
        Ok(match (took.as_slice(), fits.as_slice()) {
            (_, []) => None,
            ([task], _) | ([], [task]) => Some(AskedTask::One(task.id.clone())),
            _ => Some(AskedTask::OneOf),
        })
    }

    /// Whether the caller took an open row of `task` that works in `repo`, or any row without one. A plan that does not read
    /// has none.
    fn took_in(&self, task: &Task, repo: Option<&Repo>) -> bool {
        let name = task
            .member_of(&self.session)
            .and_then(|member| task.names.get(member));
        let Ok(plan) = self.store.as_ref().plan(&task.id) else {
            return false;
        };
        let here = |row: &Row| repo.is_none_or(|repo| task.works_in(row).contains(repo));
        let rows = plan.open_rows();
        name.is_some_and(|name| {
            rows.iter()
                .any(|row| row.taker() == Some(name) && here(row))
        })
    }

    /// Why `pr` stays a draft: no open task links it, its author has questions at its head to answer, or nobody can tell
    /// how to see one of its rows live. None once each is answered, and for an author outside the staff; those past the
    /// limit hold nothing back, and of what `checks` found only what an approve waits for. `callers` tells what the change
    /// reaches.
    pub fn stays_draft(
        &self,
        github: &impl GitHub,
        pr: &PullRequest,
        callers: &dyn Callers,
        checks: CodeChecks<'_>,
    ) -> Result<Option<String>, CompanyError> {
        let link = &pr.reference;
        let Some(questions) = self.questions_asked(&link.repo)? else {
            return Ok(None);
        };
        let listing = self.store.as_ref().tasks()?;
        let mut open = listing.tasks.iter().filter(|task| task.open());
        let Some(task) = open.find(|task| task.prs.contains_key(link)) else {
            return Ok(Some(format!(
                "no open task links {link}, so nobody asked its author anything: `co pr link <task> {link} --row <row>` \
                 does"
            )));
        };
        if task.outside.contains_key(link) {
            return Ok(None);
        }
        let at = AskedAt {
            task_id: &task.id,
            pr: link,
            sha: &pr.head_sha,
            callers,
            linted: checks.linted,
            kept: checks.kept,
        };
        let head =
            self.head_now(&mut HeadTexts::new(github, at), &questions, Sides::Newest)?;
        let waits = |head: &AskedHead| {
            let open = head.questions(|standing| *standing == Standing::Open);
            open.iter().any(|question| {
                !head.is_later(question)
                    && (!question.set.is_found()
                        || questions.holds(&question.set, &question.question))
            })
        };
        let untold = self.untold_looks(task, link)?;
        let asked = head.filter(waits).map(|head| {
            let asked = AskedOfAuthor {
                unindexed: None,
                uses: None,
                task_id: at.task_id,
                pr: at.pr,
                questions: &questions,
                head: &head,
                all: false,
            };
            format!("its author answers these first.\n{asked}")
        });
        Ok(match (asked, untold) {
            (Some(asked), Some(untold)) => Some(format!("{asked}{untold}")),
            (asked, untold) => asked.or(untold.map(|untold| untold.to_string())),
        })
    }
}
