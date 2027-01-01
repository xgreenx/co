//! A push to a pull request its reviewers judged: which of their verdicts it left behind, the command that prints each
//! one what changed since its own, once the new head's CI passed or the head runs none.

use co_core::{
    At,
    Body,
    PullRequestRef,
    Sha,
    ShortSha as _,
};
use co_store::{
    action::Action,
    roster::Absent,
    task::{
        Carries,
        Task,
    },
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::Path,
};

/// A task's open PR at the head a push gave it.
pub(crate) struct Pushed<'p> {
    /// The task.
    pub(crate) task: &'p Task,
    /// The PR.
    pub(crate) url: &'p PullRequestRef,
    /// The head's full sha.
    pub(crate) head: &'p Sha,
}

impl<'p> Pushed<'p> {
    /// Whether the task records the PR as merged or closed.
    pub(crate) fn over(&self) -> bool {
        self.task.settled.contains_key(self.url)
    }

    /// The members that gave the PR a verdict and none at this head: neither its author, nor one of `gone`, nor one the
    /// task unassigned since. A standing reviewer gives its verdict with no role on the task.
    pub(crate) fn reviewers(&self, gone: &Absent) -> BTreeSet<&'p str> {
        Pushed::reviewers_of(self.task, self.url, Some(self.head), gone)
    }

    /// The same for the PR `url` of `task` at `head`; with none, whoever gave it a verdict at any head. One beside the
    /// seats asks for no other, nor does one whose place another of the role took.
    pub(crate) fn reviewers_of(
        task: &'p Task,
        url: &PullRequestRef,
        head: Option<&Sha>,
        gone: &Absent,
    ) -> BTreeSet<&'p str> {
        let subject = url.into();
        let change = task.first_name(&subject);
        let mut given = BTreeMap::new();
        for event in &task.events {
            match &event.body {
                Body::Verdict(verdict)
                    if verdict.beside.is_none()
                        && verdict.subject.of(task).first() == change =>
                {
                    let here = head.is_some() && verdict.sha.as_ref() == head;
                    *given.entry(task.member_id(&event.session)).or_insert(false) |= here;
                }
                Body::Unassigned(left) if !task.members.contains_key(&left.member) => {
                    given.remove(left.member.as_str());
                }
                _ => {}
            }
        }
        let author = task.self_reviewer(url);
        let thread = task.thread(&subject);
        let last = thread
            .iter()
            .filter(|entry| entry.counted().is_some() && entry.successor().is_none());
        let speak: BTreeSet<&str> = last
            .map(|entry| task.member_id(&entry.event.session))
            .collect();
        given
            .into_iter()
            .filter(|(member, answered)| {
                speak.contains(member)
                    && !answered
                    && Some(*member) != author
                    && !gone.has(member)
            })
            .map(|(member, _)| member)
            .collect()
    }

    /// The review of each role whose last reader judged this head, with when it did so last.
    pub(crate) fn reviews(&self) -> BTreeMap<Action, At> {
        let thread = self.task.thread(&self.url.into());
        let last = thread.iter().filter(|entry| entry.successor().is_none());
        last.filter_map(|entry| Some((entry.review()?, entry.event.at)))
            .filter(|(verdict, _)| verdict.sha.as_ref() == Some(self.head))
            .map(|(verdict, at)| {
                let review =
                    Action::review(verdict.role.clone(), self.url.clone().into());
                (review, at)
            })
            .collect()
    }

    /// Of `reviewers`, those no verdict of whose counts at this head, as `carry` reads what the head kept of an earlier
    /// one: a clean merge of the base asks nobody to look again.
    pub(crate) fn behind<C: Carries + ?Sized>(
        &self,
        reviewers: BTreeSet<&'p str>,
        carry: &mut C,
    ) -> Result<BTreeSet<&'p str>, C::Error> {
        let ballots =
            self.task
                .turns(carry)
                .ballots(&self.url.into(), Some(self.head), None)?;
        let counted: BTreeSet<&str> = ballots
            .reviews()
            .map(|((voice, _), _)| voice.member)
            .collect();
        Ok(&reviewers - &counted)
    }

    /// The notice to a reviewer that the PR moved on to a head without checks.
    pub(crate) fn unchecked(&self, co: &Path) -> String {
        let Pushed { task, url, head } = self;
        format!(
            "{}: {url} is at {}, past your verdict. {}",
            task.id,
            head.short_sha(),
            self.since(co)
        )
    }

    /// The notice to a reviewer that CI passed at the head, where its verdict is still to come.
    pub(crate) fn passed(&self, co: &Path) -> String {
        let Pushed { task, url, head } = self;
        format!(
            "{}: {url}: CI passed at {}, past your verdict. {}",
            task.id,
            head.short_sha(),
            self.since(co)
        )
    }

    /// Ready to run in a clone, the command that prints the change since the reviewer's own verdict with `co`.
    fn since(&self, co: &Path) -> String {
        let Pushed { url, head, .. } = self;
        format!(
            "What changed since, from a clone: `git fetch origin {head} && {} pr diff {url} --since`",
            co.display()
        )
    }
}
