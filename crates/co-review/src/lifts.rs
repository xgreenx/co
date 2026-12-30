//! A review that ends the `changes` of other members of its role: whoever of a role is free reads a mended request, so a
//! request waits for nobody who asked for the mend and is busy since.
//!
//! The review names each such member in `lifts`, with when the `changes` it read was given, and judges every finding of
//! theirs, as `prior` judges the reviewer's own. A newer `changes` that came while it read stands.
//! It takes the place of theirs, so without that it is not recorded ([`crate::round`]).
//! A review of the whole change judges each other verdict of its role that leaves a finding open the same way: what it ends
//! is over, and the verdict stands. One of what changed since judges only what was open when its member last read.
//! Only a `changes` of an earlier commit ends so: at its own commit nothing is mended yet, and its findings would lead the
//! look of whoever has not judged that commit. The review is given in the very role of the `changes`, and is by nobody who has a part in the change,
//! but for a review apart from that work.
//! The manager's `changes` holds a merge and is no review, so its giver alone ends it.

use std::collections::BTreeSet;

use co_core::{
    At,
    ChangeName,
    MANAGER,
    NamesChange,
    Refusal,
    RoleKey,
    Scope,
    Sha,
    VerdictAct,
};
use co_store::{
    Plan,
    called::called,
    task::{
        Asking,
        Of,
        Task,
        Voice,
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
    pub(crate) voice: Voice<'a>,
    /// The member's name, as a plan has it.
    pub(crate) name: &'a str,
    pub(crate) role: &'a RoleKey,
    /// When the member gave its last verdict in the role; none for its first.
    pub(crate) last: Option<At>,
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
        if let Some(why) = self.barred() {
            return Err(Refusal::new(format!(
                "your review lifts no changes on {}: {why}",
                self.pr
            )));
        }
        for lift in typed.lifts() {
            if let Some(finding) = lift.withdraws() {
                return Err(Refusal::new(format!(
                    "lifts withdraws finding {finding} of {by}: {by} alone withdraws it",
                    by = lift.by()
                )));
            }
            let ended = self.ended(lift)?;
            if typed.read() == Scope::Since
                && self.last.is_none_or(|last| last < ended.at)
            {
                return Err(Refusal::new(format!(
                    "your review reads the change since your last verdict alone, and {} gave the verdict of {} after it: \
                     read the whole",
                    lift.by(),
                    ended.at
                )));
            }
            if let Some(why) = typed.unlifted(lift, self.task.left_by(self.pr, &ended)) {
                return Err(why);
            }
            if !seen.insert((ended.member, ended.at)) {
                return Err(Refusal::new(format!(
                    "lifts judges the verdict of {} of {} more than once",
                    lift.by(),
                    ended.at
                )));
            }
            lifts.push((lift, ended));
        }
        Ok(lifts)
    }

    /// What keeps the review from lifting any `changes`, in words.
    fn barred(&self) -> Option<String> {
        if *self.role == *MANAGER {
            return Some(format!(
                "the {:#}'s changes holds the merge until its giver ends it",
                called(MANAGER)
            ));
        }
        if self.beside {
            return Some("it is given beside the seats and counts for nothing".to_owned());
        }
        self.has_a_part()
            .then(|| "you have a part in the change".to_owned())
    }

    /// Why the review leaves out a verdict in its role that holds an open finding, which it has to judge: each given at an
    /// earlier commit than `head`, for a review of the whole change. None for a member that may judge none.
    pub(crate) fn unread(
        &self,
        typed: &Findings,
        ended: &[(&Lift, Asking<'_>)],
        head: &Sha,
    ) -> Option<Refusal> {
        if typed.read() == Scope::Since || self.barred().is_some() {
            return None;
        }
        let mut leaving = self.task.leaving(self.pr, self.role).into_iter();
        let left = leaving.find(|one| {
            one.member != self.voice.member
                && Lifter::before(one, head)
                && !ended
                    .iter()
                    .any(|(_, had)| had.member == one.member && had.at == one.at)
        })?;
        Some(Refusal::new(format!(
            "no verdict is recorded: the verdict that {} gave at {} left findings open, and yours judges none of them. \
             `co pr diff {}` shows them: judge each under `lifts` in your --findings file",
            self.task.reviewer(left.member, left.verdict),
            left.at,
            self.pr
        )))
    }

    /// Whether the member opened the change or linked it once, or owns a plan row that it is for. Who linked an outside person's
    /// request is not its author, and a review apart from the member's own work is none of these.
    fn has_a_part(&self) -> bool {
        let Lifter {
            task,
            pr,
            voice: Voice { member, act },
            name,
            ..
        } = *self;
        if act == VerdictAct::Review && task.has_written(pr, member) {
            return false;
        }
        let linked = task.self_reviewer(pr).is_some()
            && task.events.iter().any(|event| {
                task.brings(&event.body, pr) && task.member_id(&event.session) == member
            });
        let its = task.rows_of(pr, Of::Any);
        let mut rows = self.plan.rows().into_iter();
        linked
            || task.self_reviewer(pr) == Some(member)
            || rows.any(|row| its.iter().any(|id| id == row.id()) && row.owned_by(name))
    }

    /// The verdict that `lift` names: a standing `changes`, or another one that leaves a finding open.
    fn ended(&self, lift: &Lift) -> Result<Asking<'a>, Refusal> {
        let (task, by) = (self.task, lift.by());
        let mut others = Lifter::judged(task, self.pr, self.voice.member, self.role);
        let its = |one: &Asking<'_>| task.reviewer(one.member, one.verdict) == by;
        let named = |one: &Asking<'_>| its(one) && one.at == lift.given();
        let Some(at) = others
            .iter()
            .position(named)
            .or(others.iter().position(its))
        else {
            let others: Vec<&str> = others
                .iter()
                .map(|one| task.reviewer(one.member, one.verdict))
                .collect();
            let others = match others.is_empty() {
                true => "nobody else does".to_owned(),
                false => format!("those who do: {}", others.join(", ")),
            };
            return Err(Refusal::new(format!(
                "{by} has no open finding on {} as {} now; {others}",
                self.pr,
                called(self.role.as_str())
            )));
        };
        let ended = others.swap_remove(at);
        if ended.at != lift.given() {
            return Err(Refusal::new(format!(
                "the verdict of {by} that stands was given at {}, and your review judges the one of {}: read what it \
                 finds now with `co pr diff {}`",
                ended.at,
                lift.given(),
                self.pr
            )));
        }
        if ended.verdict.findings.is_empty() {
            return Err(Refusal::new(format!(
                "the changes of {by} holds no typed finding that you could judge: {by} alone ends it"
            )));
        }
        Ok(ended)
    }

    /// Each verdict of another member in the role that a review of the whole change at `head` judges; none for a member
    /// that may judge none.
    pub(crate) fn to_judge(&self, head: &Sha) -> Vec<Asking<'a>> {
        if self.barred().is_some() {
            return Vec::new();
        }
        let mut others = Lifter::judged(self.task, self.pr, self.voice.member, self.role);
        others.retain(|one| Lifter::before(one, head));
        others
    }

    /// Whether `one` judges an earlier commit than `head`, so that what it asks for may be mended there.
    pub(crate) fn before(one: &Asking<'_>, head: &Sha) -> bool {
        one.verdict.sha.as_ref() != Some(head)
    }

    /// Each verdict in `role` on `pr` of a member other than `member` whose findings a review may judge: the standing
    /// `changes`, then those that leave a finding open beside.
    pub(crate) fn judged(
        task: &'a Task,
        pr: &impl NamesChange,
        member: &str,
        role: &RoleKey,
    ) -> Vec<Asking<'a>> {
        let mut judged = Lifter::others(task, pr, member, role);
        let leaving = task.leaving(pr, role);
        judged.extend(leaving.into_iter().filter(|one| one.member != member));
        judged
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
