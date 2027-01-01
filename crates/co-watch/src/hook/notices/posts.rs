//! Reviews and comments, those from outside the repository too, and the owner's approval of a listed pull request.

use crate::{
    event::{
        By,
        OutsidePost,
    },
    hook::{
        linked::Linked,
        logged::Untold,
        notices::{
            HOUR,
            Teller,
            told::{
                Stand,
                Told,
            },
        },
        pushed::Pushed,
    },
};
use co_core::{
    At,
    PrState,
    PullRequestRef,
    Sha,
};
use co_github::{
    Ci,
    GitHub,
    GitHubError,
    Note,
    Outcome,
};
use co_messages::{
    messages::record::{
        Ending,
        Wake,
    },
    msg::acted::Named,
};
use co_store::action::Action;
use jiff::{
    SignedDuration,
    Timestamp,
};

/// How long before a verdict is recorded its hand-in may have read what people wrote: what came in that time is told, though the
/// reviewer may have it.
const HANDING_IN: SignedDuration = SignedDuration::from_mins(1);

impl<G: GitHub> Teller<G> {
    /// Whether one of the repository's own people wrote `outside` on `pr` after all: a contributor GitHub is asked about
    /// once. A comment deleted since counts as from outside this time. Untold when GitHub gave no answer.
    pub(crate) fn insider(
        &mut self,
        pr: &PullRequestRef,
        outside: &OutsidePost,
    ) -> Result<bool, Untold> {
        let By::Contributor(id) = outside.by else {
            return Ok(false);
        };
        let person = (pr.repo.clone(), id);
        if let Some(insider) = self.insiders.get(&person) {
            return Ok(*insider);
        }
        match self.github.by_insider(pr, outside.posted) {
            Ok(insider) => {
                self.insiders.put(person, insider);
                Ok(insider)
            }
            Err(e) => {
                tracing::warn!(url = %pr, error = %e, "co watch.github: who wrote on it was not read");
                if e.answered() { Ok(false) } else { Err(Untold) }
            }
        }
    }

    /// Tells the member an open task names for `pr` where `outside` stands, unless a bot wrote it or a link of the PR
    /// was told within the [`HOUR`]. No GitHub call.
    pub(crate) fn link(
        &mut self,
        pr: &PullRequestRef,
        outside: &OutsidePost,
    ) -> Result<(), Untold> {
        let now = self.reads.clock.now();
        let told = self.outside.get(pr);
        if outside.by == By::Bot
            || told.is_some_and(|told| now.duration_since(*told) < HOUR)
        {
            return Ok(());
        }
        let url = pr.to_string();
        let linked = self.linked(pr).map_err(|e| {
            tracing::warn!(%url, error = %e, "co watch.github: who hears of it was not read");
            Untold
        })?;
        if let Some(linked) = linked {
            let link = outside.posted.on(pr);
            self.say(&linked, &url, &Told::Outside { link })?;
            self.outside.put(pr.clone(), now);
        }
        Ok(())
    }

    /// Takes the items that wait on `pr` off the owner's list once he approved it since they were added. GitHub is read
    /// only while an item waits on it.
    pub(crate) fn approved(&self, pr: &PullRequestRef) -> Result<(), Untold> {
        let Some(since) = self.settles.listed_since(pr) else {
            return Ok(());
        };
        let reviews = self.github.reviews(pr).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the reviews of a listed PR were not read");
            Untold
        })?;
        let approval = reviews
            .into_iter()
            .filter(|review| {
                review.owner_approves() && review.at.is_some_and(|at| at >= since)
            })
            .max_by_key(|review| review.id);
        if let Some(approval) = approval {
            self.unlist(pr, &Ending::Approved(approval.author), approval.at)?;
        }
        Ok(())
    }

    /// The newest review one of the repo's own people submitted, the company's agents aside, after each earlier one
    /// that came since the company's last reply and push: one read finds all that were submitted at once.
    pub(crate) fn reviewed(&self, pr: &PullRequestRef) -> Result<Vec<Told>, GitHubError> {
        let mut reviews = self.github.reviews(pr)?;
        reviews.retain(|review| review.by_member() && !review.from_agent());
        reviews.sort_by_key(|review| review.id);
        let newest = reviews.pop();
        if !reviews.is_empty() {
            let activity = self.activity(pr)?;
            let answered = activity.map(|activity| activity.answered());
            reviews
                .retain(|review| answered.is_some_and(|answered| review.at > answered));
        }
        reviews.extend(newest);
        if reviews.is_empty() {
            return Ok(Vec::new());
        }
        let spoken = self.github.spoken(pr)?;
        let words = |id: u64| {
            let of = spoken.iter().filter(|one| one.review == Some(id));
            of.map(|one| self.cleaned(one.note.clone())).collect()
        };
        let told = reviews.into_iter().map(|review| Told::Reviewed {
            words: words(review.id),
            id: review.id,
            at: review.at,
            author: review.author,
            state: review.state,
            commit: review.commit,
        });
        Ok(told.collect())
    }

    /// Each comment on the PR's conversation still waiting on the company, oldest first: one of the repo's own people
    /// wrote or edited it, no bot, after the company's last comment and push. One the company answered stays untold after a
    /// restart empties what was told.
    pub(crate) fn commented(
        &self,
        pr: &PullRequestRef,
    ) -> Result<Vec<Told>, GitHubError> {
        let Some(activity) = self.activity(pr)? else {
            tracing::debug!(url = %pr, "co watch.github: GitHub read no activity of it");
            return Ok(Vec::new());
        };
        let conversation = activity.in_conversation(self.github.conversation(pr)?);
        let waiting = conversation.waiting().into_iter().cloned();
        let waiting: Vec<Note> = waiting.map(|note| self.cleaned(note)).collect();
        Ok(match waiting.is_empty() {
            true => Vec::new(),
            false => vec![Told::Commented(waiting)],
        })
    }

    /// The reviews of `pr`, which `linked` names a task of, that somebody has in a chat now.
    fn being_read(
        &self,
        pr: &PullRequestRef,
        linked: &Linked,
    ) -> Result<Vec<Linked>, Untold> {
        let roles = self.reads.build.seats().map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the roles that review were not read");
            Untold
        })?;
        let on = Named::in_text(&pr.to_string());
        let mut read = Vec::new();
        for role in roles {
            let review = Action::review(role.as_str(), pr.clone().into());
            if self.log.lies_at(&review, &on)? {
                read.push(Linked {
                    task: linked.task.clone(),
                    to: review.to_string(),
                });
            }
        }
        Ok(read)
    }

    /// Tells whoever reads a review of `pr` now which commit is its newest.
    pub(crate) fn tell_head(
        &mut self,
        pr: &PullRequestRef,
        linked: &Linked,
    ) -> Result<(), Untold> {
        let read = self.being_read(pr, linked)?;
        if read.is_empty() {
            return Ok(());
        }
        let now = self.settlement(pr).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the head of a PR under review was not read");
            Untold
        })?;
        let Some(now) = now.filter(|now| now.state == PrState::Open) else {
            return Ok(());
        };
        self.tell_stand(&read, pr, now.head, Stand::Pushed)
    }

    /// Tells whoever reads a review of `pr` now how the checks of its newest commit ended, as `ci` says.
    pub(crate) fn tell_checks(
        &mut self,
        pr: &PullRequestRef,
        linked: &Linked,
        ci: &Ci,
    ) -> Result<(), Untold> {
        let read = self.being_read(pr, linked)?;
        let how = match ci.outcome() {
            Some(Outcome::Passed) => Stand::Passed,
            Some(Outcome::Failed) => Stand::Failed(ci.failing.clone()),
            None => return Ok(()),
        };
        self.tell_stand(&read, pr, ci.head.clone(), how)
    }

    /// Tells each of the reviews `read` of `pr` that `head` stands so.
    fn tell_stand(
        &mut self,
        read: &[Linked],
        pr: &PullRequestRef,
        head: Sha,
        how: Stand,
    ) -> Result<(), Untold> {
        let told = Told::Stands { head, how };
        let url = pr.to_string();
        read.iter().try_for_each(|to| self.say(to, &url, &told))
    }

    /// Lays `told`, which people wrote on `pr`, at the review of each role whose verdict is of its newest commit, while somebody
    /// reads there: what was written since that verdict, whose hand-in had all before. A role that is still to judge that commit
    /// gets it once its findings are written, so that nobody's words lead its look.
    pub(crate) fn tell_reviewers(
        &mut self,
        pr: &PullRequestRef,
        told: &[Told],
    ) -> Result<(), Untold> {
        let mut linking = self.linking(pr);
        linking.retain(|task| {
            let thread = task.thread(&pr.into());
            thread.iter().any(|entry| entry.review().is_some())
        });
        if told.is_empty() || linking.is_empty() {
            return Ok(());
        }
        // The thread names a commit that was pushed since only once somebody spoke of it.
        let now = self.settlement(pr).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the head of a PR that people wrote on was not read");
            Untold
        })?;
        let Some(now) = now.filter(|now| now.state == PrState::Open) else {
            return Ok(());
        };
        let url = pr.to_string();
        let reviews = linking.iter().flat_map(|task| {
            let pushed = Pushed {
                task,
                url: pr,
                head: &now.head,
            };
            let reviews = pushed.reviews().into_iter();
            reviews.map(|(review, at)| (task.id.clone(), review, at))
        });
        for (task, review, judged) in reviews {
            let to = review.to_string();
            let linked = Linked { task, to };
            let since = At::from(Timestamp::from(judged) - HANDING_IN);
            for one in told.iter().filter_map(|one| one.after(since)) {
                if self.log.lies_at(&review, &one.on(&url))? {
                    self.say_as(&linked, &url, &one, Wake::Ride)?;
                }
            }
        }
        Ok(())
    }
}
