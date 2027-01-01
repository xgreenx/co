//! How CI ended on a pull request, and what is left to do once it passed or a review came in after it.

use crate::{
    hook::{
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
    },
    unsaid::Words,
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
    /// Tells the member `linked` names what CI's end on `pr` asks of it, where the company opened it: red checks that
    /// no rule requires, a draft to make ready, or who says no to the decision by which it is to merge. Passed CI that waits for a review asks nothing of it. Each reviewer its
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
        let heard = self.tell_checks(pr, linked, &ci);
        let passes = ci.outcome() == Some(Outcome::Passed) || ci.passes_the_rules();
        let ready = (passes && !draft).then(|| ci.head.clone());
        let told = match (ci.ours(), ci.outcome()) {
            // Of a check that a rule requires its author hears by the judgement of the open requests.
            (true, Some(Outcome::Failed)) if ci.passes_the_rules() => Some(Told::Red {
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
        let said = said.and(heard);
        if draft {
            return said;
        }
        let passed = match ready {
            Some(head) => self.passed(pr, &head),
            None => Ok(()),
        };
        said.and(passed).and(self.complete(pr, linked))
    }

    /// Tells the member `linked` names that every review of `pr`, which a person outside the company or a bot opened, is in
    /// and what is left of ours; or who says that the decision by which it is to merge does not cover it, where the checks that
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
        let to = match self.left(pr, linked, &ci.head)? {
            Some(Left::Line(to)) => to,
            Some(Left::Word(unsaid)) => {
                let Some(denied) = unsaid.denied() else {
                    return Ok(());
                };
                let names = format!(
                    "{} pr link {} {pr} --decision P-…",
                    self.co.display(),
                    linked.task
                );
                let told = Told::Denied {
                    head: ci.head,
                    denied,
                    names,
                };
                return self.say(linked, &pr.to_string(), &told);
            }
            Some(Left::Changes | Left::Reviews(_)) | None => return Ok(()),
        };
        self.complete.complete(pr);
        // A request that a person outside the company opened is theirs to merge: what is left of ours is the App's
        // approve, which its merger gives. A bot's, such as Dependabot's, is ours to merge: whoever linked it sends the line.
        // The author of one of ours hears that by the judgement of the open requests.
        let left = if ci.opener.opened_outside(ci.opener.is_bot()) {
            format!(
                "Every review is in. Left: the App's approve, which {to} gives with `gh pr review {pr} --approve`; {}, its \
                 author, merges it.",
                ci.opener
            )
        } else if ci.ours() {
            return Ok(());
        } else {
            format!(
                "Every review is in. Left: `{} msg send {to} --merge {pr} --sha {} --body-file -`.",
                self.co.display(),
                ci.head
            )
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

    /// What `pr` waits for at `head`; none where no task tells it, it is over, or its merge line was sent. Untold where the
    /// task or GitHub did not read.
    fn left(
        &self,
        pr: &PullRequestRef,
        linked: &Linked,
        head: &Sha,
    ) -> Result<Option<Left>, Untold> {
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
        let words = Words {
            yes: &*self.reads.yes,
            config,
        };
        let diffs = || self.github.whole_files(pr);
        match reviewed.left((head, &words), &*self.github, diffs, &mut carry) {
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
