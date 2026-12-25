//! A push: the reviewers it left behind, the commits of a person, and what it adds that needs a yes.

use crate::hook::linked::Linked;
use crate::hook::logged::Untold;
use crate::hook::notices::Teller;
use crate::hook::notices::told::Told;
use crate::hook::pushed::Pushed;
use co_core::{PrState, PullRequestRef, Sha};
use co_github::{Activity, Carry, GitHub};
use co_ledger::{Consent, ConsentError};
use co_messages::messages::record::Wake;
use co_store::task::Task;
use std::collections::BTreeSet;
use std::slice;

impl<G: GitHub> Teller<G> {
    /// Tells what a push of `pr` leaves to tell: the reviewers it left behind, and the member `linked` names of a
    /// person's commit. GitHub's state and head of it are read only where somebody judged it before, since a delivery
    /// that comes late names a head that is gone.
    pub(crate) fn pushed_to(&mut self, pr: &PullRequestRef, linked: Option<&Linked>) -> Result<(), Untold> {
        let linking = self.linking(pr);
        if self.judged(pr, &linking)? {
            let read = self.github.settlements(slice::from_ref(pr)).map_err(|e| {
                tracing::warn!(url = %pr, error = %e, "co watch.github: a pushed PR was not read");
                Untold
            })?;
            match read.into_values().next() {
                Some(now) if now.state == PrState::Open => self.pushed(pr, &now.head, &linking)?,
                _ => return Ok(()),
            }
        }
        match linked {
            Some(linked) => {
                self.committed(pr, linked)?;
                self.unagreed(pr, linked)
            }
            None => Ok(()),
        }
    }

    /// Tells the member `linked` names of each entry `pr` adds that needs a yes, once for the same ones.
    fn unagreed(&mut self, pr: &PullRequestRef, linked: &Linked) -> Result<(), Untold> {
        let questions = match Consent::questions(&self.reads.build, &*self.github, pr, &linked.task) {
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

    /// Whether a reviewer who would hear of a push gave a verdict on `pr` in a task of `linking`, at any head.
    fn judged(&self, pr: &PullRequestRef, linking: &[Task]) -> Result<bool, Untold> {
        let gone = self.gone()?;
        Ok(linking
            .iter()
            .any(|task| !Pushed::reviewers_of(task, pr, None, &gone).is_empty()))
    }

    /// Tells the member `linked` names of the newest commit a person of the repo made on `pr`, open and the company's.
    pub(crate) fn committed(&mut self, pr: &PullRequestRef, linked: &Linked) -> Result<(), Untold> {
        let read = self.github.activity(slice::from_ref(pr)).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the commits on it were not read");
            Untold
        })?;
        let activity = read.into_values().next();
        let Some(commit) = activity.as_ref().and_then(Activity::newest_commit) else {
            return Ok(());
        };
        let told = Told::Committed {
            author: commit.author.clone(),
            link: commit.url.clone(),
        };
        self.say(linked, &pr.to_string(), &told)
    }

    /// Tells each reviewer of `pr`, open at `head`, whose verdicts in a task of `linking` were all at other heads and do
    /// not count at this one, how to read what changed since.
    pub(crate) fn pushed(&mut self, pr: &PullRequestRef, head: &Sha, linking: &[Task]) -> Result<(), Untold> {
        let gone = self.gone()?;
        for task in linking {
            let pushed = Pushed { task, url: pr, head };
            let text = pushed.text(&self.co);
            for member in self.behind(&pushed, &gone, &text)? {
                self.log.once(member, &text, Wake::Ride)?;
            }
        }
        Ok(())
    }

    /// Tells each reviewer the open PR `pr` left behind that CI passed at `head`, in every open task
    /// linking it. The notice rides, but wakes one who was asked for that PR's review: it can be given now.
    pub(crate) fn passed(&mut self, pr: &PullRequestRef, head: &Sha) -> Result<(), Untold> {
        let gone = self.gone()?;
        for task in &self.linking(pr) {
            let pushed = Pushed { task, url: pr, head };
            if pushed.over() {
                continue;
            }
            let text = pushed.passed();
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
        gone: &BTreeSet<String>,
        text: &str,
    ) -> Result<BTreeSet<&'p str>, Untold> {
        let mut reviewers = BTreeSet::new();
        for member in pushed.reviewers(gone) {
            if !self.log.holds(member, text)? {
                reviewers.insert(member);
            }
        }
        if reviewers.is_empty() {
            return Ok(reviewers);
        }
        let mut carry = Carry::new(&*self.github, self.reads.known.clone(), Carry::monotonic());
        pushed.behind(reviewers, &mut carry).map_err(|e| {
            tracing::warn!(error = %e, "co watch.github: whose verdicts count at the new head was not read");
            Untold
        })
    }
}
