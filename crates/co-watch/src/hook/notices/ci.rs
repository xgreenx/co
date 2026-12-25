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
    /// Tells how CI ended on `pr`: the member `linked` names, where the company opened it, each reviewer its head left
    /// behind, and the merge line where that is left and no notice of this head's CI held what is left.
    pub(crate) fn ended(&mut self, pr: &PullRequestRef, linked: &Linked) -> Result<(), Untold> {
        let ci = self.ci(pr).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: GitHub was not read");
            Untold
        })?;
        let Some(ci) = ci else {
            return self.complete(pr, linked);
        };
        let ready = (ci.outcome() == Some(Outcome::Passed) && !ci.draft).then(|| ci.head.clone());
        let told = match ci.ours() {
            true => self.with_left(pr, linked, ci),
            false => Ok(None),
        };
        let left = matches!(told, Ok(Some(Told::Ci { left: Some(_), .. })));
        let said = match told {
            Ok(Some(told)) => self.say(linked, &pr.to_string(), &told),
            Ok(None) => Ok(()),
            Err(Untold) => Err(Untold),
        };
        let passed = match ready {
            Some(head) => self.passed(pr, &head),
            None => Ok(()),
        };
        let complete = if left { Ok(()) } else { self.complete(pr, linked) };
        said.and(passed).and(complete)
    }

    /// The notice of `ci`, which ended, for the member `linked` names; where it passed, with what is left to do for `pr`,
    /// and none where the member heard of this head's CI before, whatever was left then, or that every review is in
    /// there.
    fn with_left(&mut self, pr: &PullRequestRef, linked: &Linked, ci: Ci) -> Result<Option<Told>, Untold> {
        let Some(outcome) = ci.outcome() else {
            return Ok(None);
        };
        let url = pr.to_string();
        let mut told = Told::Ci {
            outcome,
            head: ci.head,
            failing: ci.failing,
            failed: ci.failed,
            draft: ci.draft,
            left: None,
            complete: false,
        };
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
            // The checks are news without it: where it does not read, they are told alone, and `complete` says the rest.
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

    /// The checks of the open `pr` once CI ended on its head; none while it runs, or when every failing check is a run
    /// GitHub refused for the account's billing. A head that waits for its first workflow is read again when that ends.
    fn ci(&mut self, pr: &PullRequestRef) -> Result<Option<Ci>, GitHubError> {
        let ci = self
            .reads
            .checks
            .read(slice::from_ref(pr), self.reads.clock.now())?
            .into_values()
            .next();
        match ci.as_ref().and_then(Ci::settles) {
            Some(settles) => self.fresh.insert(pr.clone(), settles),
            None => self.fresh.remove(pr),
        };
        Ok(ci.filter(|ci| ci.outcome() == Some(Outcome::Passed) || ci.red()))
    }
}
