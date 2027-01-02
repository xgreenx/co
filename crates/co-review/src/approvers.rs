//! Who gives a pull request the company's approval on GitHub, and when: a manager, a team lead of its task or one of its
//! reviewers, once the review round is finished at its head.

use std::fmt;

use co_core::{
    Decision,
    PullRequestRef,
    Refusal,
};
use co_github::{
    Approval,
    GitHub,
};
use co_store::{
    called::called,
    store::ReadStore,
    task::{
        Entry,
        Tasks as _,
    },
};

use crate::{
    answers::{
        AskedAt,
        NoCallers,
    },
    company::{
        Company,
        CompanyError,
    },
    merge::{
        MergeRequest,
        Stop,
        StopKind,
    },
    state::State,
};

/// Why a review round is not finished, in words.
#[derive(Debug)]
pub(crate) enum Lack {
    /// A member or a person asks for changes, or a member holds it.
    Stopped(String),
    /// A review or an answer is still to come, or something else keeps the approval back.
    Review(String),
}

impl fmt::Display for Lack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Lack::Stopped(why) | Lack::Review(why) => f.write_str(why),
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Refused unless this session may approve `pr` on GitHub now: it leads the task that links it, or its own last
    /// verdict there is a reviewer's approve, and the round is finished. An author's word on their own is none.
    pub fn may_approve(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<(), CompanyError> {
        // Asked ahead of GitHub, so that nothing is read there for whoever may not.
        self.approver(pr)?;
        let state = self.state(github, pr)?;
        match self.round_lacks(github, pr, &state)? {
            Some(why) => Err(Refusal::new(format!(
                "{pr} is not approved: its reviews are not finished. {why}"
            ))
            .into()),
            None => Ok(()),
        }
    }

    /// Refused unless this session leads the task that links `pr`, or its last review there approved it.
    fn approver(&self, pr: &PullRequestRef) -> Result<(), CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let task = self.linking(&listing, pr)?;
        let staff = self.staff()?;
        let reviewed = || {
            let member = self.member_of(task, &staff)?;
            // On GitHub nobody approves what they wrote, however they reviewed it here.
            if task.self_reviewer(pr) == Some(member) {
                return None;
            }
            let thread = task.thread(&pr.into());
            let of_member =
                |entry: &&Entry<'_>| task.member_id(&entry.event.session) == member;
            let mut own = thread.iter().rev().filter(of_member);
            own.find_map(|entry| entry.review())
                .map(|last| last.decision == Decision::Approve)
        };
        match self.leads(task, &staff) || reviewed() == Some(true) {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "{pr} is not approved: on GitHub a team lead of {} and those whose review approved it do that, and this \
                 session is neither. A review is recorded with `co verdict`.",
                task.id
            ))
            .into()),
        }
    }

    /// What the company's approval of `pr` comes to at its head: due once the round is finished, undue while somebody asks
    /// for changes or holds it.
    pub fn approval(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<Approval, CompanyError> {
        let state = self.state(github, pr)?;
        let head = state.standing.ci.head.clone();
        Ok(match self.round_lacks(github, pr, &state)? {
            Some(Lack::Stopped(_)) => Approval::Undue { head },
            Some(Lack::Review(_)) => Approval::Open,
            None => {
                let given = state.counted().filter(|last| !last.own);
                given
                    .map(|last| last.at)
                    .max()
                    .map_or(Approval::Open, |since| Approval::Due { head, since })
            }
        })
    }

    /// What the review round of `pr` lacks at the head that `state` tells, or what holds an approval back; none once
    /// every review that the change needs approves it there and nobody's last word asks for changes.
    pub(crate) fn round_lacks(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        state: &State,
    ) -> Result<Option<Lack>, CompanyError> {
        let sha = &state.standing.ci.head;
        let Some((task_id, _)) = &state.reviews else {
            return Ok(Some(Lack::Review(format!("No task links {pr}."))));
        };
        state.holds.as_ref().map_err(Refusal::clone)?;
        let request = MergeRequest::at(pr.clone(), sha.clone());
        let stops = self.stops(github, &request, state)?;
        let veto = |stop: &&Stop| matches!(stop.kind, StopKind::Veto { .. });
        if let Some(stop) = stops.iter().find(veto) {
            return Ok(Some(Lack::Stopped(stop.why.clone())));
        }
        let mut last = state.counted();
        if let Some(asks) = last.find(|last| last.decision == Decision::Changes) {
            return Ok(Some(Lack::Stopped(format!(
                "{} {} asked for changes and has not approved since.",
                called(asks.role.as_str()),
                asks.by
            ))));
        }
        let held = |stop: &&Stop| matches!(stop.kind, StopKind::Held);
        if let Some(stop) = stops.iter().find(held) {
            return Ok(Some(Lack::Stopped(stop.why.clone())));
        }
        if let Some(stop) = stops.into_iter().find(|stop| stop.kind.keeps_approval()) {
            return Ok(Some(Lack::Review(stop.why)));
        }
        // `Company::stops` reads these only where nothing else is in the way, and GitHub's lack of an approval is.
        let at = AskedAt {
            task_id,
            pr,
            sha,
            callers: &NoCallers,
            linted: None,
            kept: None,
        };
        if let Some(waits) = self.unjudged(github, at)? {
            return Ok(Some(Lack::Review(format!("{}.", waits.why))));
        }
        let unfitting = self.unfitting(github, at)?.into_iter().next();
        Ok(unfitting.map(|unfitting| Lack::Review(format!("{}.", unfitting.why))))
    }
}
