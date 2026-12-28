//! How CI ended on a pull request, and what is left to do once it passed or a review came in after it.

use crate::hook::{
    left::{
        Left,
        Reviewed,
    },
    linked::Linked,
    logged::Untold,
    notices::{
        Teller,
        told::Told,
    },
};
use co_core::{
    PullRequestRef,
    Sha,
};
use co_github::{
    Answers,
    Ci,
    GitHub,
    GitHubError,
    Outcome,
    RequiredChecks,
};
use std::slice;

impl<G: GitHub> Teller<G> {
    /// Tells the member `linked` names what CI's end on `pr` asks of it, where the company opened it: red checks, a draft
    /// to make ready, or the merge line to send. Passed CI that waits for a review asks nothing of it. Each reviewer its
    /// head left behind hears that it passed.
    pub(crate) fn ended(
        &mut self,
        pr: &PullRequestRef,
        linked: &Linked,
    ) -> Result<(), Untold> {
        let ci = self.ci(pr).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: GitHub was not read");
            Untold
        })?;
        let Some(ci) = ci else {
            return self.complete(pr, linked);
        };
        let draft = ci.draft;
        let passes = ci.outcome() == Some(Outcome::Passed) || ci.passes_the_rules();
        let ready = (passes && !draft).then(|| ci.head.clone());
        let told = match (ci.ours(), ci.outcome()) {
            (true, Some(Outcome::Failed)) => Some(Told::Red {
                head: ci.head,
                failing: ci.failing,
                failed: ci.failed,
            }),
            (true, Some(Outcome::Passed)) if ci.draft => {
                Some(Told::Draft { head: ci.head })
            }
            _ => None,
        };
        let said = told.map_or(Ok(()), |told| self.say(linked, &pr.to_string(), &told));
        if draft {
            return said;
        }
        let passed = match ready {
            Some(head) => self.passed(pr, &head),
            None => Ok(()),
        };
        said.and(passed).and(self.complete(pr, linked))
    }

    /// Tells the member `linked` names that every review of `pr` is in and its merge line is left, where the checks that
    /// its base's rules require passed, or all of them, or its head runs none: once for a head.
    pub(crate) fn complete(
        &mut self,
        pr: &PullRequestRef,
        linked: &Linked,
    ) -> Result<(), Untold> {
        let read = self
            .reads
            .checks
            .read(slice::from_ref(pr), self.reads.clock.now())
            .and_then(Answers::whole);
        let read = read.map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the checks of an approved PR were not read");
            Untold
        })?;
        let Some(ci) = read.into_values().next() else {
            return Ok(());
        };
        let none = matches!(ci.required_checks(), RequiredChecks::Absent(required) if required.is_empty());
        if ci.outcome() != Some(Outcome::Passed) && !ci.passes_the_rules() && !none {
            return Ok(());
        }
        if ci.draft {
            return Ok(());
        }
        let Some(to) = self.merger(pr, linked, &ci.head)? else {
            return Ok(());
        };
        self.complete.complete(pr);
        // A request that a person outside the company opened is theirs to merge: what is left of ours is the App's
        // approve, which its merger gives. A bot's, such as Dependabot's, is ours to merge.
        let left = match ci.opener.opened_outside(ci.opener.is_bot()) {
            false => format!(
                "Every review is in. Left: `{} msg send {to} --merge {pr} --sha {} --body-file -`.",
                self.co.display(),
                ci.head
            ),
            true => format!(
                "Every review is in. Left: the App's approve, which {to} gives with `gh pr review {pr} --approve`; {}, its \
                 author, merges it.",
                ci.opener
            ),
        };
        self.say(
            linked,
            &pr.to_string(),
            &Told::Complete {
                head: ci.head,
                left,
            },
        )
    }

    /// The member that takes the merge line of `pr` at `head`, by name; none where a review is still to come, no task
    /// tells it, it is over, or its merge line was sent. Untold where the task or GitHub did not read.
    fn merger(
        &self,
        pr: &PullRequestRef,
        linked: &Linked,
        head: &Sha,
    ) -> Result<Option<String>, Untold> {
        let set = self.reads.settings.now();
        let config = &set.config;
        let reviewed = self.reads.staff.read(|index, roster| {
            let gone = roster.gone(&set.limits);
            Reviewed::of(pr, &linked.to, (index, roster), &gone, config)
        });
        let reviewed = reviewed.map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the task of its reviews was not read");
            Untold
        })?;
        let Some(reviewed) = reviewed else {
            return Ok(None);
        };
        let mut carry = self.carry();
        match reviewed.left(head, config, &*self.github, &mut carry) {
            Ok(Left::Line(to)) => Ok((!self.settles.lined(pr, head)).then_some(to)),
            Ok(_) => Ok(None),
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
            .whole()?
            .into_values()
            .next();
        match ci.as_ref().and_then(Ci::settles) {
            Some(settles) => self.fresh.insert(pr.clone(), settles),
            None => self.fresh.remove(pr),
        };
        Ok(ci.filter(|ci| ci.outcome() == Some(Outcome::Passed) || ci.red()))
    }
}
