//! How CI ended on a pull request, and what is left to do once it passed.

use crate::hook::left::{Left, Reviewed};
use crate::hook::linked::Linked;
use crate::hook::logged::Untold;
use crate::hook::notices::Teller;
use crate::hook::notices::told::Told;
use co_core::{PullRequestRef, Sha};
use co_github::{Carry, Ci, GitHub, GitHubError, Outcome};
use std::slice;

impl<G: GitHub> Teller<G> {
    /// `told` for the member `linked` names; where it tells that CI passed, with what is left to do for `pr`, and none
    /// where the member heard of this head's CI before, whatever was left then.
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
            ..
        } = &mut told
        {
            if self.told.contains(&key) || self.log.told_opening(&opening)?.contains(&linked.to) {
                return Ok(None);
            }
            *left = self
                .left(pr, linked, head, *draft)
                .map(|read| read.text(pr, head, &self.co));
        }
        Ok(Some(told))
    }

    /// What is left to do for `pr` at `head`; none where no task or GitHub told it, where it is over, or where its merge
    /// line was sent.
    fn left(&self, pr: &PullRequestRef, linked: &Linked, head: &Sha, draft: bool) -> Option<Left> {
        let config = &self.reads.config;
        let reviewed = self.reads.staff.read(|index, roster| {
            let gone = roster.gone(&self.reads.limits);
            Reviewed::of(pr, &linked.to, (index, roster), gone, config)
        });
        let reviewed = reviewed.unwrap_or_else(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the task of its reviews was not read");
            None
        })?;
        if draft {
            return Some(Left::Ready);
        }
        let mut carry = Carry::new(&*self.github, self.reads.known.clone(), Carry::monotonic());
        match reviewed.left(head, config, &*self.github, &mut carry) {
            Ok(Left::Line(_)) if self.settles.lined(pr, head) => None,
            Ok(left) => Some(left),
            Err(e) => {
                tracing::warn!(url = %pr, error = %e, "co watch.github: what it still needs was not read");
                None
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
            })
        }))
    }
}
