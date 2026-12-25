//! How CI ended on a pull request, and what is left to do once it passed or a review came in after it.

use crate::hook::left::{Left, Reviewed};
use crate::hook::linked::Linked;
use crate::hook::logged::Untold;
use crate::hook::notices::Teller;
use crate::hook::notices::told::Told;
use co_core::{PullRequestRef, Sha};
use co_github::{Ci, GitHub, GitHubError, Outcome, RequiredChecks};
use std::slice;

impl<G: GitHub> Teller<G> {
    /// `told` for the member `linked` names; where it tells that CI passed, with what is left to do for `pr`, and none
    /// where the member heard of this head's CI before, whatever was left then, or that every review is in there.
    pub(crate) fn with_left(
        &mut self,
        pr: &PullRequestRef,
        linked: &Linked,
        mut told: Told,
    ) -> Result<Option<Told>, Untold> {
        let url = pr.to_string();
        let (key, opening) = (told.key(linked, &url), told.text(linked, &url));
        if let Told::Ci {
            head,
            outcome: Outcome::Passed,
            draft,
            left,
            complete,
            ..
        } = &mut told
        {
            let last = Told::Complete {
                head: head.clone(),
                left: Left::COMPLETE.to_owned(),
            };
            if self.told.contains(&key)
                || self.log.told_opening(&opening)?.contains(&linked.to)
                || self.log.told_opening(&last.text(linked, &url))?.contains(&linked.to)
            {
                return Ok(None);
            }
            // The checks are news without it, so one that was not read is told of no more.
            let read = self.left(pr, linked, head, *draft).unwrap_or_default();
            *complete = matches!(read, Some(Left::Line(_)));
            *left = read.map(|read| read.text(pr, head, &self.co));
        }
        Ok(Some(told))
    }

    /// Tells the member `linked` names that every review of `pr` is in and its merge line is left, where its checks
    /// passed or its head runs none: once for a head, whether this or the end of its CI told it.
    pub(crate) fn complete(&mut self, pr: &PullRequestRef, linked: &Linked) -> Result<(), Untold> {
        let read = self.reads.checks.read(slice::from_ref(pr), self.reads.clock.now());
        let read = read.map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the checks of an approved PR were not read");
            Untold
        })?;
        let Some(ci) = read.into_values().next() else {
            return Ok(());
        };
        let none = matches!(ci.required_checks(), RequiredChecks::Absent(required) if required.is_empty());
        if ci.outcome() != Some(Outcome::Passed) && !none {
            return Ok(());
        }
        let Some(left @ Left::Line(_)) = self.left(pr, linked, &ci.head, ci.draft)? else {
            return Ok(());
        };
        let url = pr.to_string();
        let passed = Told::Ci {
            head: ci.head.clone(),
            outcome: Outcome::Passed,
            failing: Vec::new(),
            failed: None,
            draft: false,
            left: Some(Left::COMPLETE.to_owned()),
            complete: true,
        };
        if self.log.told_opening(&passed.text(linked, &url))?.contains(&linked.to) {
            return Ok(());
        }
        let told = Told::Complete {
            left: left.text(pr, &ci.head, &self.co),
            head: ci.head,
        };
        self.say(linked, &url, &told)
    }

    /// What is left to do for `pr` at `head`; none where no task tells it, where it is over, or where its merge line was
    /// sent. Untold where the task or GitHub did not read.
    fn left(&self, pr: &PullRequestRef, linked: &Linked, head: &Sha, draft: bool) -> Result<Option<Left>, Untold> {
        let config = &self.reads.config;
        let reviewed = self.reads.staff.read(|index, roster| {
            let gone = roster.gone(&self.reads.limits);
            Reviewed::of(pr, &linked.to, (index, roster), gone, config)
        });
        let reviewed = reviewed.map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the task of its reviews was not read");
            Untold
        })?;
        let Some(reviewed) = reviewed else {
            return Ok(None);
        };
        if draft {
            return Ok(Some(Left::Ready));
        }
        let mut carry = self.carry();
        match reviewed.left(head, config, &*self.github, &mut carry) {
            Ok(Left::Line(_)) if self.settles.lined(pr, head) => Ok(None),
            Ok(left) => Ok(Some(left)),
            Err(e) => {
                tracing::warn!(url = %pr, error = %e, "co watch.github: what it still needs was not read");
                Err(Untold)
            }
        }
    }

    /// How CI ended on the head of a PR the company opened; none while it runs, or when every failing check is a run
    /// GitHub refused for the account's billing. A head that waits for its first workflow is read again when that ends.
    pub(crate) fn ci(&mut self, pr: &PullRequestRef) -> Result<Option<Told>, GitHubError> {
        let ci = self
            .reads
            .checks
            .read(slice::from_ref(pr), self.reads.clock.now())?
            .into_values()
            .next();
        let ci = ci.filter(Ci::ours);
        match ci.as_ref().and_then(Ci::settles) {
            Some(settles) => self.fresh.insert(pr.clone(), settles),
            None => self.fresh.remove(pr),
        };
        Ok(ci.and_then(|ci| {
            let outcome = ci.outcome().filter(|outcome| *outcome == Outcome::Passed || ci.red())?;
            Some(Told::Ci {
                outcome,
                head: ci.head,
                failing: ci.failing,
                failed: ci.failed,
                draft: ci.draft,
                left: None,
                complete: false,
            })
        }))
    }
}
