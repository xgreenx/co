//! A review that ends the `changes` of other members of its role: whoever of a role is free reads a mended request, so a
//! request waits for nobody who asked for the mend and is busy since.
//!
//! The review names each such member in `lifts`, with when the `changes` it read was given, and judges every finding of
//! theirs, as `prior` judges the reviewer's own. A newer `changes` that came while it read stands.
//! Only a `changes` of an earlier commit ends so: at its own commit nothing is mended yet, and its findings would lead the
//! look of whoever has not judged that commit. The review is given in the very role of the `changes`, reads the whole change, and is by nobody who has a part in the change.
//! The manager's `changes` holds a merge and is no review, so its giver alone ends it.

use std::collections::BTreeSet;

use co_core::{
    Body,
    ChangeName,
    MANAGER,
    NamesChange,
    Refusal,
    RoleKey,
    Scope,
    Sha,
};
use co_store::{
    Plan,
    called::called,
    task::{
        Asking,
        Task,
    },
};

use crate::findings::{
    Findings,
    Lift,
};

/// A review by `member` in `role` of the change `pr`, as it lifts others' `changes`.
pub(crate) struct Lifter<'a> {
    pub(crate) task: &'a Task,
    /// The task's plan.
    pub(crate) plan: &'a Plan,
    pub(crate) pr: &'a ChangeName,
    pub(crate) member: &'a str,
    /// The member's name, as a plan has it.
    pub(crate) name: &'a str,
    pub(crate) role: &'a RoleKey,
    /// The commit that the review judges.
    pub(crate) head: &'a Sha,
    /// The files the request changes.
    pub(crate) files: &'a [String],
    /// Whether it is given beside the seats, where it counts for nothing.
    pub(crate) beside: bool,
}

impl<'a> Lifter<'a> {
    /// Each `changes` that `typed` ends, with its judgement of it.
    pub(crate) fn lifts<'f>(
        &self,
        typed: &'f Findings,
    ) -> Result<Vec<(&'f Lift, Asking<'a>)>, Refusal> {
        let mut lifts = Vec::new();
        let mut seen = BTreeSet::new();
        if typed.lifts().is_empty() {
            return Ok(lifts);
        }
        if let Some(why) = self.barred(typed) {
            return Err(Refusal::new(format!(
                "your review lifts no changes on {}: {why}",
                self.pr
            )));
        }
        for lift in typed.lifts() {
            let ended = self.ended(lift)?;
            if let Some(why) = typed.unlifted(lift, self.files, &ended.verdict.findings) {
                return Err(why);
            }
            if !seen.insert(ended.member) {
                return Err(Refusal::new(format!(
                    "lifts names {} more than once",
                    lift.by()
                )));
            }
            lifts.push((lift, ended));
        }
        Ok(lifts)
    }

    /// What keeps the review from lifting any `changes`, in words.
    fn barred(&self, typed: &Findings) -> Option<String> {
        if *self.role == *MANAGER {
            return Some(format!(
                "the {:#}'s changes holds the merge until its giver ends it",
                called(MANAGER)
            ));
        }
        if self.beside {
            return Some("it is given beside the seats and counts for nothing".to_owned());
        }
        if self.has_a_part() {
            return Some("you have a part in the change".to_owned());
        }
        (typed.read() == Scope::Since).then(|| {
            "it reads the change since your last verdict alone: read the whole".to_owned()
        })
    }

    /// Whether the member opened the change or linked it once, or owns a plan row that it is for. Who linked an outside person's
    /// request is not its author.
    fn has_a_part(&self) -> bool {
        let Lifter {
            task,
            pr,
            member,
            name,
            ..
        } = *self;
        let linked = task.self_reviewer(pr).is_some()
            && task.events.iter().any(|event| {
                matches!(&event.body, Body::PrLinked(linked) if pr.is(&linked.url))
                    && task.member_id(&event.session) == member
            });
        let its = task.rows_of(pr);
        let mut rows = self.plan.rows().into_iter();
        linked
            || task.self_reviewer(pr) == Some(member)
            || rows.any(|row| its.iter().any(|id| id == row.id()) && row.owned_by(name))
    }

    /// The standing `changes` that `lift` names.
    fn ended(&self, lift: &Lift) -> Result<Asking<'a>, Refusal> {
        let (task, by) = (self.task, lift.by());
        let mut others = Lifter::others(task, self.pr, self.member, self.role);
        let named = |one: &Asking<'_>| task.reviewer(one.member, one.verdict) == by;
        let Some(at) = others.iter().position(named) else {
            let others: Vec<&str> = others
                .iter()
                .map(|one| task.reviewer(one.member, one.verdict))
                .collect();
            let others = match others.is_empty() {
                true => "nobody else does".to_owned(),
                false => format!("those who do: {}", others.join(", ")),
            };
            return Err(Refusal::new(format!(
                "{by} asks for no change of {} as {} now; {others}",
                self.pr,
                called(self.role.as_str())
            )));
        };
        let ended = others.swap_remove(at);
        if !Lifter::before(&ended, self.head) {
            return Err(Refusal::new(format!(
                "{by} asks for changes at this very commit, where nothing is mended yet: a review of a later one ends that"
            )));
        }
        if ended.at != lift.given() {
            return Err(Refusal::new(format!(
                "the changes of {by} that stands was given at {}, and your review judges the one of {}: read what it \
                 asks for now with `{}`",
                ended.at,
                lift.given(),
                self.task.shows_diff(self.pr)
            )));
        }
        if ended.verdict.findings.is_empty() {
            return Err(Refusal::new(format!(
                "the changes of {by} holds no typed finding that you could judge: {by} alone ends it"
            )));
        }
        Ok(ended)
    }

    /// Whether `one` judges an earlier commit than `head`, so that what it asks for may be mended there.
    pub(crate) fn before(one: &Asking<'_>, head: &Sha) -> bool {
        one.verdict.sha.as_ref() != Some(head)
    }

    /// Each standing `changes` in `role` on `pr` of a member other than `member`.
    pub(crate) fn others(
        task: &'a Task,
        pr: &impl NamesChange,
        member: &str,
        role: &RoleKey,
    ) -> Vec<Asking<'a>> {
        let mut asking = task.asking(pr, role);
        asking.retain(|one| one.member != member);
        asking
    }
}
