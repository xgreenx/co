//! Who gives a pull request the company's approval on GitHub, and when: a manager, a team lead of its task or one of its
//! reviewers, once the review round is finished at its head.

use co_core::{
    Decision,
    PullRequestRef,
    Refusal,
};
use co_github::GitHub;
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
    merge::MergeRequest,
    state::State,
};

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

    /// What the review round of `pr` lacks at the head that `state` tells, or what holds an approval back; none once
    /// every review that the change needs approves it there and nobody's last word asks for changes.
    pub(crate) fn round_lacks(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        state: &State,
    ) -> Result<Option<String>, CompanyError> {
        let sha = &state.standing.ci.head;
        let Some((task_id, _)) = &state.reviews else {
            return Ok(Some(format!("No task links {pr}.")));
        };
        state.holds.as_ref().map_err(Refusal::clone)?;
        let request = MergeRequest::at(pr.clone(), sha.clone());
        let stops = self.stops(github, &request, state)?;
        if let Some(stop) = stops.into_iter().find(|stop| stop.kind.keeps_approval()) {
            return Ok(Some(stop.why));
        }
        let mut last = state.counted();
        if let Some(asks) = last.find(|last| last.decision == Decision::Changes) {
            return Ok(Some(format!(
                "{} {} asked for changes and has not approved since.",
                called(asks.role.as_str()),
                asks.by
            )));
        }
        // `Company::stops` reads these only where nothing else is in the way, and GitHub's lack of an approval is.
        let at = AskedAt {
            task_id,
            pr,
            sha,
            callers: &NoCallers,
            linted: None,
        };
        if let Some(why) = self.unjudged(github, at)? {
            return Ok(Some(format!("{why}.")));
        }
        let unfitting = self.unfitting(github, at)?.into_iter().next();
        Ok(unfitting.map(|unfitting| format!("{}.", unfitting.why)))
    }
}
