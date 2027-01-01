//! The pull requests that no open task links. One that a person opened gets a review task by itself, where the settings say so. Of one
//! that requests the owner's review the standing review task's team lead is
//! told of each request at each head no task reviewed since, once: at a webhook event naming it, and from one search of
//! GitHub as the daemon starts, for what no webhook said while none ran. The watcher's own log, read once, says what
//! was told, so a restart repeats nothing.

use crate::{
    hook::{
        linked::{
            Linked,
            Since as _,
        },
        logged::{
            Logged,
            Untold,
        },
    },
    theirs::TheirRequests,
};
use co_core::{
    At,
    Live,
    PullRequestRef,
    Sha,
    company::OWNER,
};
use co_github::{
    Asked,
    GitHub,
    Head,
    SearchKind,
    Size,
};
use co_ledger::needs::REVIEW_REQUESTED;
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use co_store::settings::Settings;
use std::{
    collections::{
        BTreeSet,
        HashSet,
    },
    sync::Arc,
};

/// Who reviews the pull requests that request the owner's review, and on whose repositories.
pub struct Reviews {
    /// The standing task, whose team lead is told; nobody is, while there is none.
    pub task: Live<Option<String>>,
    /// The accounts whose repositories are read.
    pub owners: Vec<String>,
    /// What makes the tasks of those that people opened, whether or not they ask for a review.
    pub theirs: TheirRequests,
}

impl Reviews {
    /// Whether `pr` is on one of the accounts, or may make a task by itself.
    fn covers(&self, pr: &PullRequestRef) -> bool {
        self.owners.iter().any(|account| pr.repo.is_of(account)) || self.theirs.covers(pr)
    }

    /// How the notice of the request `asked` of `pr` at `sha` opens, whatever the rest says: one of that opening
    /// told the request.
    fn opening(task: &str, pr: &PullRequestRef, sha: &Sha, asked: &Asked) -> String {
        let since = asked.at.since();
        format!("{task}: {pr} requests {OWNER}'s review at {sha}{since}, ")
    }

    /// The notice that opens with `opening`, of a PR GitHub reads as `head`.
    fn text(task: &str, opening: &str, head: &Head) -> String {
        let Head {
            author,
            size:
                Size {
                    files,
                    added,
                    removed,
                },
            ..
        } = head;
        format!(
            "{opening}by {author} (+{added}/-{removed}, files: {files}).\n\
             Hand it to an idle member, who links it to {task} and reviews that head."
        )
    }
}

/// The review requests' reads: the tasks and the roster, GitHub, and whether the start's search ended.
pub(crate) struct Requests<G> {
    reviews: Reviews,
    staff: Arc<KeptStaff>,
    settings: Settings,
    github: Arc<G>,
    searched: bool,
}

impl<G: GitHub> Requests<G> {
    /// The requests `reviews` names, read through `staff` and `github`, for a lead whom the limits of `settings` do not keep off; none
    /// searched yet.
    pub(crate) fn of(
        reviews: Reviews,
        staff: Arc<KeptStaff>,
        settings: Settings,
        github: Arc<G>,
    ) -> Requests<G> {
        Requests {
            reviews,
            staff,
            settings,
            github,
            searched: false,
        }
    }

    /// Searches GitHub for the open PRs that request the owner's review, where the company names a login of theirs, and for those
    /// of people that make a task by themselves; it takes each that no open task links as [`Requests::tell`] does. Once it ended it searches no more; one whose search, read or notice failed runs again at the next event.
    pub(crate) fn search(&mut self, log: &mut Logged) {
        if self.searched || self.reviews.task.now().is_none() {
            return;
        }
        let owners: Vec<&str> = self.reviews.owners.iter().map(String::as_str).collect();
        let asked = REVIEW_REQUESTED.as_deref();
        let asked =
            asked.map(|asked| self.github.search(SearchKind::Prs, &owners, &[asked]));
        let hits = match asked.transpose() {
            Ok(hits) => hits.unwrap_or_default(),
            Err(e) => {
                tracing::warn!(error = %e, "co watch.github: the PRs requesting the owner's review were not searched");
                return;
            }
        };
        let missed = self.reviews.theirs.missed(&*self.github);
        let missed = missed.inspect_err(|e| {
            tracing::warn!(error = %e, "co watch.github: the PRs of people were not searched");
        });
        let is_whole = missed.is_ok();
        let asked = hits.iter().filter_map(|hit| hit.url.parse().ok());
        let prs: BTreeSet<PullRequestRef> =
            asked.chain(missed.unwrap_or_default()).collect();
        let prs = Vec::from_iter(prs);
        self.searched = self.tell(log, &prs).is_ok() && is_whole;
    }

    /// Makes the task of each of `prs` that a person opened and that makes one by itself. Of any other tells the review task's team lead, or the managers at work while nobody of that task is, through `log` of each of
    /// `prs` that requests the owner's review, unless an open task links it, a task, a closed one too, holds a verdict at
    /// its head later than the request, or the request was told at that head: one read of GitHub for them all, none when
    /// every one is linked. Untold when a read or a notice failed.
    pub(crate) fn tell(
        &self,
        log: &mut Logged,
        prs: &[PullRequestRef],
    ) -> Result<(), Untold> {
        let Some(task) = &*self.reviews.task.now() else {
            return Ok(());
        };
        let read = self.staff.read(|index, roster| {
            let unlinked =
                |pr: &&PullRequestRef| Linked::find(index.open(), pr).is_none();
            let covered = prs.iter().filter(|pr| self.reviews.covers(pr));
            let unlinked: Vec<PullRequestRef> =
                covered.filter(unlinked).cloned().collect();
            let asked: HashSet<&PullRequestRef> = unlinked.iter().collect();
            let verdicts = index
                .tasks()
                .flat_map(|task| task.verdicts().map(move |verdict| (task, verdict)));
            let verdicts = verdicts.filter(|(_, verdict)| verdict.body.beside.is_none());
            let judged = verdicts.filter_map(|(task, verdict)| {
                let pr = verdict.body.subject.of(task).link()?;
                let sha = verdict.body.sha.clone()?;
                asked.contains(pr).then_some((pr.clone(), sha, verdict.at))
            });
            let judged: Vec<(PullRequestRef, Sha, At)> = judged.collect();
            let review = index.open().find(|open| open.id == *task);
            let gone = roster.gone(&self.settings.now().limits);
            let leads: Option<Vec<String>> =
                review.map(|review| match review.lead(&gone) {
                    Some(lead) => vec![lead.to_owned()],
                    None => roster.managers_at_work(&gone).map(str::to_owned).collect(),
                });
            (unlinked, judged, leads.unwrap_or_default())
        });
        let (unlinked, judged, leads) = read.map_err(|e| {
            tracing::warn!(error = %e, "co watch.github: the tasks linking a review request were not read");
            Untold
        })?;
        if unlinked.is_empty() {
            return Ok(());
        }
        if leads.is_empty() {
            tracing::warn!(%task, "co watch.github: no open review task has anybody at work to tell of a review request");
            return Ok(());
        }
        let answers = self.github.heads(&unlinked).map_err(|e| {
            tracing::warn!(prs = unlinked.len(), error = %e, "co watch.github: unlinked PRs were not read");
            Untold
        })?;
        let (heads, unread) = answers.apart();
        // A request GitHub gives no time for counts as older than any verdict.
        let reviewed = |pr: &PullRequestRef, sha: &Sha, asked: &Asked| {
            let mut verdicts = judged.iter().filter(|(judged, _, _)| judged == pr);
            verdicts.any(|(_, head, at)| head == sha && Some(*at) > asked.at)
        };
        let mut untold = Ok(());
        for (pr, head) in &heads {
            match self.reviews.theirs.takes(pr, head) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(e) => {
                    tracing::warn!(url = %pr, error = %e, "co watch.github: a PR of a person got no task");
                    untold = Err(Untold);
                }
            }
            let Some(asked) = head
                .asks_owner()
                .filter(|asked| !reviewed(pr, &head.sha, asked))
            else {
                continue;
            };
            let opening = Reviews::opening(task, pr, &head.sha, asked);
            if !log.opened(&opening)? {
                let text = Reviews::text(task, &opening, head);
                for lead in &leads {
                    log.once(lead, &text, Wake::Now)?;
                }
            }
        }
        if !unread.is_empty() {
            // The event comes again for them, and the log knows those opened now.
            tracing::warn!(%unread, "co watch.github: some unlinked PRs were not read");
            return Err(Untold);
        }
        untold
    }
}
