//! A push: the reviewers it left behind, the commits of a person, and what it adds that needs a yes.

use crate::hook::{
    linked::Linked,
    logged::Untold,
    notices::{
        Teller,
        told::Told,
    },
    pushed::Pushed,
};
use co_core::{
    PrState,
    PullRequestRef,
    Sha,
};
use co_github::{
    Activity,
    Answers,
    GitHub,
    GitHubError,
};
use co_ledger::{
    Consent,
    ConsentError,
};
use co_messages::messages::record::Wake;
use co_store::{
    roster::Absent,
    task::Task,
};
use jiff::SignedDuration;
use std::{
    collections::BTreeSet,
    slice,
};

/// How long after a push its head has a check at the latest, where its repository runs any.
const FIRST_CHECK: SignedDuration = SignedDuration::from_mins(1);

impl<G: GitHub> Teller<G> {
    /// Tells what a push of `pr` leaves to tell: the member `linked` names of a person's commit. The reviewers it left
    /// behind hear once the CI of its head passed; where somebody judged it before, whether it runs any is looked at
    /// after [`FIRST_CHECK`].
    pub(crate) fn pushed_to(
        &mut self,
        pr: &PullRequestRef,
        linked: Option<&Linked>,
    ) -> Result<(), Untold> {
        self.await_check(pr, &self.linking(pr), None)?;
        match linked {
            Some(linked) => {
                self.tell_head(pr, linked)?;
                self.committed(pr, linked)?;
                self.unagreed(pr, linked)
            }
            None => Ok(()),
        }
    }

    /// Tells the member `linked` names of each entry `pr` adds that needs a yes, once for the same ones.
    fn unagreed(&mut self, pr: &PullRequestRef, linked: &Linked) -> Result<(), Untold> {
        let questions = match Consent::questions(
            &self.reads.build,
            &*self.github,
            pr,
            &linked.task,
        ) {
            Ok(questions) => questions,
            Err(error) => {
                tracing::warn!(url = %pr, %error, "co watch.github: what needs a yes was not read");
                return match error {
                    ConsentError::GitHub(_) => Err(Untold),
                    ConsentError::Table(_)
                    | ConsentError::Toml { .. }
                    | ConsentError::NoList { .. }
                    | ConsentError::Quote(_) => Ok(()),
                };
            }
        };
        questions
            .iter()
            .try_for_each(|question| self.log.once(&linked.to, question, Wake::Now))
    }

    /// Has the open PR `pr` looked at after [`FIRST_CHECK`] where a reviewer judged it in a task of `linking`, and none of
    /// its verdicts is at `head`, where that is known.
    pub(crate) fn await_check(
        &mut self,
        pr: &PullRequestRef,
        linking: &[Task],
        head: Option<&Sha>,
    ) -> Result<(), Untold> {
        if self.judged(pr, linking, head)? {
            let due = self.reads.clock.now() + FIRST_CHECK;
            self.unchecked.insert(pr.clone(), due.into());
        }
        Ok(())
    }

    /// Has the CI of `pr`, a draft no more, looked at after [`FIRST_CHECK`]: a head that runs no new check has no other
    /// event.
    pub(crate) fn made_ready(&mut self, pr: &PullRequestRef) {
        let due = self.reads.clock.now() + FIRST_CHECK;
        self.fresh.insert(pr.clone(), due.into());
    }

    /// Whether a reviewer who would hear of a push gave a verdict on `pr` in a task of `linking`, and none at `head`.
    fn judged(
        &self,
        pr: &PullRequestRef,
        linking: &[Task],
        head: Option<&Sha>,
    ) -> Result<bool, Untold> {
        let gone = self.gone()?;
        Ok(linking
            .iter()
            .any(|task| !Pushed::reviewers_of(task, pr, head, &gone).is_empty()))
    }

    /// Tells the member `linked` names of the newest commit a person of the repo made on `pr`, open and the company's.
    pub(crate) fn committed(
        &mut self,
        pr: &PullRequestRef,
        linked: &Linked,
    ) -> Result<(), Untold> {
        let activity = self.activity(pr).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the commits on it were not read");
            Untold
        })?;
        let Some(commit) = activity.as_ref().and_then(Activity::newest_commit) else {
            return Ok(());
        };
        let told = Told::Committed {
            author: commit.author.clone(),
            link: commit.url.clone(),
        };
        self.say(linked, &pr.to_string(), &told)
    }

    /// Tells each reviewer of `pr`, open at a head that runs no check, whose verdicts in a task were all at other heads
    /// and do not count at this one, how to read what changed since. GitHub is read, since the push that brought the news
    /// may be an older one.
    pub(crate) fn unchecked(&mut self, pr: &PullRequestRef) -> Result<(), Untold> {
        let unread = |e: GitHubError| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: a pushed PR was not read");
            Untold
        };
        let checks = self
            .reads
            .checks
            .read(slice::from_ref(pr), self.reads.clock.now())
            .and_then(Answers::whole);
        if checks
            .map_err(unread)?
            .values()
            .any(|ci| ci.state.is_some())
        {
            return Ok(());
        }
        let head = match self.settlement(pr).map_err(unread)? {
            Some(now) if now.state == PrState::Open => now.head,
            _ => return Ok(()),
        };
        let gone = self.gone()?;
        for task in &self.linking(pr) {
            let pushed = Pushed {
                task,
                url: pr,
                head: &head,
            };
            let text = pushed.unchecked(&self.co);
            for member in self.behind(&pushed, &gone, &text)? {
                self.log.once(member, &text, Wake::Ride)?;
            }
        }
        Ok(())
    }

    /// Tells each reviewer the open PR `pr` left behind that CI passed at `head`, in every open task
    /// linking it. The notice rides, but wakes one who was asked for that PR's review: it can be given now.
    pub(crate) fn passed(
        &mut self,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<(), Untold> {
        let gone = self.gone()?;
        for task in &self.linking(pr) {
            let pushed = Pushed {
                task,
                url: pr,
                head,
            };
            if pushed.over() {
                continue;
            }
            let text = pushed.passed(&self.co);
            for member in self.behind(&pushed, &gone, &text)? {
                let wake = match self.settles.asked(member, pr) {
                    true => Wake::Now,
                    false => Wake::Ride,
                };
                self.log.once(member, &text, wake)?;
            }
        }
        Ok(())
    }

    /// The reviewers `pushed` left behind who were not told `text`, those `gone` aside. GitHub is read for what the
    /// head keeps of an earlier one only while there may be one.
    fn behind<'p>(
        &mut self,
        pushed: &Pushed<'p>,
        gone: &Absent,
        text: &str,
    ) -> Result<BTreeSet<&'p str>, Untold> {
        let mut reviewers = BTreeSet::new();
        // Where the reviewers are called, a call tells them.
        let set = self.reads.settings.now();
        let now = self.reads.clock.now();
        if pushed
            .task
            .calls_reviewers(pushed.url, &set.config.routing, now)
        {
            return Ok(reviewers);
        }
        for member in pushed.reviewers(gone) {
            if !self.log.holds(member, text)? {
                reviewers.insert(member);
            }
        }
        if reviewers.is_empty() {
            return Ok(reviewers);
        }
        let mut carry = self.carry();
        pushed.behind(reviewers, &mut carry).map_err(|e| {
            tracing::warn!(error = %e, "co watch.github: whose verdicts count at the new head was not read");
            Untold
        })
    }
}
