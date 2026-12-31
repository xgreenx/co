//! The company's open PRs beside its tasks, and what each section of the board takes from them.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    At,
    PrState,
    PullRequestRef,
    company::BOARD_FIXTURES,
};
use co_github::{
    Activity,
    Answers,
    AsTold,
    Blocked,
    ByPr,
    GitHubError,
    MergeState,
};
use co_store::{
    roster::Roster,
    task::{
        Listing,
        Said,
        Task,
        TellsTurns,
        Turn,
    },
};
use indexmap::IndexMap;
use jiff::{
    SignedDuration,
    Timestamp,
};

use super::{
    NeedsError,
    Prs,
    Reads,
    item::{
        Asked,
        Item,
        Owner,
    },
    store::Approved,
};

/// A PR with its approvals in waits on its team lead this long after its last verdict or message.
const LEAD: SignedDuration = SignedDuration::from_mins(30);
/// Our PR with no activity for this long is stale.
const STALE: SignedDuration = SignedDuration::from_hours(7 * 24);
/// A PR requesting the owner's review that was opened this long ago folds into one line: no review of it is planned.
/// `gh search` gives no request time, so the PR's age stands for it.
const OLD: SignedDuration = SignedDuration::from_hours(90 * 24);

/// The company's open PRs and every task that links one.
pub(crate) struct Company<'t> {
    now: At,
    /// Its open PRs, each where it was first found, with the latest hit for it.
    ours: IndexMap<PullRequestRef, Item>,
    /// Every task, done ones too.
    every: &'t Listing,
    /// Each PR a task links.
    links: Vec<(&'t PullRequestRef, &'t Task)>,
    /// The task that owns each linked PR.
    owners: BTreeMap<&'t PullRequestRef, &'t Task>,
}

impl<'t> Company<'t> {
    /// `found`, the company's searches, beside `every` task at `now`.
    ///
    /// The company's PRs open from the App or the owner's account, so its searches hold every open one: a merge turn
    /// whose PR is not among them is merged or closed, whatever the store says.
    pub(crate) fn of(
        now: At,
        found: impl Iterator<Item = (PullRequestRef, Item)>,
        every: &'t Listing,
    ) -> Company<'t> {
        let mut ours = IndexMap::new();
        ours.extend(found.filter(|(pr, _)| !Company::fixture(pr)));
        let links: Vec<(&PullRequestRef, &Task)> = every
            .iter()
            .flat_map(|task| task.linked_prs().map(move |pr| (pr, task)))
            .collect();
        // A done task still names the PRs it reviewed while they stay open; an open task linking the same PR wins.
        let mut by_open: Vec<&(&PullRequestRef, &Task)> = links.iter().collect();
        by_open.sort_by_key(|(_, task)| task.open());
        let owners = by_open.into_iter().copied().collect();
        Company {
            now,
            ours,
            every,
            links,
            owners,
        }
    }

    /// Whether `pr` is of a repository that only tests the board.
    fn fixture(pr: &PullRequestRef) -> bool {
        BOARD_FIXTURES.contains(&pr.repo.as_str())
    }

    /// How long ago `at` was.
    fn age(&self, at: &At) -> SignedDuration {
        Timestamp::from(self.now).duration_since(Timestamp::from(*at))
    }

    /// `item` of `pr` with the task that owns it.
    fn owned(&self, pr: &PullRequestRef, mut item: Item) -> Item {
        if let Some(task) = self.owners.get(pr) {
            item.owner = Some(Owner {
                task: task.id.clone(),
                title: task.title.clone(),
            });
        }
        item
    }

    /// The open tasks.
    pub(crate) fn tasks(&self) -> Vec<&'t Task> {
        self.every.iter().filter(|task| task.open()).collect()
    }

    /// Its PRs that are neither a draft nor parked.
    pub(crate) fn ready(&self) -> impl Iterator<Item = (&PullRequestRef, &Item)> {
        self.ours
            .iter()
            .filter(|(_, item)| !item.draft && !item.parked())
    }

    /// Its PRs at their merge turn.
    pub(crate) fn at_merge(&self, carried: &dyn TellsTurns) -> AtMerge {
        let mut said = BTreeMap::new();
        let prs = self
            .links
            .iter()
            .filter(|(_, task)| task.open())
            .filter_map(|(pr, task)| Some((*pr, *task, self.ours.get(*pr)?)))
            .filter(|(_, _, item)| !item.parked())
            .filter(|(pr, task, _)| {
                let mut carry = AsTold(carried.as_ref());
                let mut turns = task.turns(&mut carry).by(carried);
                let Ok(turn) = turns.turn(*pr);
                let Some(turn) = turn.filter(Turn::is_complete) else {
                    return false;
                };
                let Ok(checks) = turns.said(*pr, turn.sha.as_ref(), self.every.iter());
                said.insert((*pr).clone(), checks);
                true
            })
            .map(|(pr, _, item)| (pr.clone(), self.owned(pr, item.clone())))
            .collect();
        AtMerge { prs, said }
    }

    /// Those of `found`, the PRs GitHub reports approved, that no open task links. Each waits on a person: the company
    /// merges only its open tasks' PRs, and those wait on a person only at the gate's merge turn, so an approved PR an
    /// open task links shows only through [`Company::at_merge`].
    pub(crate) fn approved(&self, found: Prs) -> Prs {
        let in_tasks: BTreeSet<&PullRequestRef> = self
            .links
            .iter()
            .filter(|(_, task)| task.open())
            .map(|(pr, _)| *pr)
            .collect();
        found
            .into_iter()
            .filter(|(pr, item)| {
                !item.draft
                    && !item.parked()
                    && !in_tasks.contains(pr)
                    && !Company::fixture(pr)
            })
            .map(|(pr, item)| {
                let item = self.owned(&pr, item);
                (pr, item)
            })
            .collect()
    }

    /// Its open PRs with their approvals in that wait on their team lead, but for those `waiting` on a person; one whose
    /// account has its limit used up goes to `unread`.
    pub(crate) fn unmerged(
        &self,
        reads: &Reads<'_>,
        waiting: &BTreeSet<&PullRequestRef>,
        unread: &mut BTreeSet<PullRequestRef>,
    ) -> Result<Vec<Approved>, NeedsError> {
        let roster = Roster::of(reads.store)?;
        // A PR of an account the board does not search is asked for by its link.
        let parked = |pr: &PullRequestRef| self.ours.get(pr).is_some_and(Item::parked);
        let mut unmerged: Vec<Approved> =
            Approved::listed(&self.tasks(), &roster, reads.carried)
                .into_iter()
                .filter(|done| {
                    !waiting.contains(&done.pr)
                        && !parked(&done.pr)
                        && self.age(&done.since) >= LEAD
                })
                .collect();
        let listed: Vec<PullRequestRef> =
            unmerged.iter().map(|done| done.pr.clone()).collect();
        let (open, untold) =
            Answers::past_limit(reads.github.pr_states(&listed), &listed)?.apart();
        unread.extend(untold.prs().cloned());
        unmerged.retain(|done| open.get(&done.pr) == Some(&PrState::Open));
        Ok(unmerged)
    }

    /// Its PRs whose `activity` ends in a comment that waits on our answer.
    pub(crate) fn answer(&self, activity: &ByPr<Activity>) -> Prs {
        let mut answer: Prs = self
            .ready()
            .filter_map(|(pr, item)| {
                let note = activity.get(pr)?.unanswered()?;
                let asking = Item {
                    asked: Some(Asked::from(note)),
                    ..self.owned(pr, item.clone())
                };
                Some((pr.clone(), asking))
            })
            .collect();
        answer.sort_by_key(|(_, item)| {
            (item.rank().0, item.asked.as_ref().map(|asked| asked.at))
        });
        answer
    }

    /// Those of `found`, the PRs that request the owner's review, that are not `waiting` already: the ones to review,
    /// then the old ones.
    pub(crate) fn review(
        &self,
        found: Prs,
        waiting: &BTreeSet<&PullRequestRef>,
    ) -> (Vec<Item>, Vec<Item>) {
        found
            .into_iter()
            .filter(|(pr, item)| !waiting.contains(pr) && !item.parked())
            .map(|(pr, item)| self.owned(&pr, item))
            .partition(|item| self.age(&item.created) < OLD)
    }

    /// Its PRs with no activity for a week, but for those `shown` in another section.
    pub(crate) fn stale(&self, shown: &BTreeSet<&PullRequestRef>) -> Vec<Item> {
        let mut stale: Vec<Item> = self
            .ours
            .iter()
            .filter(|(pr, item)| {
                !shown.contains(pr) && !item.parked() && self.age(&item.updated) >= STALE
            })
            .map(|(pr, item)| self.owned(pr, item.clone()))
            .collect();
        stale.sort_by_key(|item| (item.rank().0, item.updated));
        stale
    }
}

/// The company's PRs at their merge turn.
pub(crate) struct AtMerge {
    pub(crate) prs: Prs,
    /// The checks that the approves of each say.
    said: BTreeMap<PullRequestRef, Said>,
}

impl AtMerge {
    /// What a person merges now, by rank: those of it that `owner_merges` gives to the owner and the `approved` ones,
    /// each with what `states` says still blocks it, and the PRs stacked on them right after each. One of an
    /// account whose limit is used up goes to `unread`, where GitHub does not tell whose merge it is.
    pub(crate) fn merge(
        mut self,
        approved: &Prs,
        states: &ByPr<MergeState>,
        owner_merges: impl Fn(&PullRequestRef, &Said) -> Result<bool, GitHubError>,
        unread: &mut BTreeSet<PullRequestRef>,
    ) -> Result<Prs, NeedsError> {
        let stacked = |pr: &PullRequestRef| {
            states.get(pr).and_then(|state| state.stacked_on.as_ref())
        };
        let mut gated = Vec::new();
        for one in self.prs.iter().filter(|(pr, _)| stacked(pr).is_none()) {
            match owner_merges(&one.0, &self.said.remove(&one.0).unwrap_or_default()) {
                Ok(true) => gated.push(one),
                Ok(false) => {}
                Err(error)
                    if error.limited() || matches!(error, GitHubError::Unasked) =>
                {
                    unread.insert(one.0.clone());
                }
                Err(error) => return Err(error.into()),
            }
        }
        let mut merge: Prs = gated
            .into_iter()
            .chain(approved)
            .map(|(pr, item)| {
                let blocked = states.get(pr).and_then(MergeState::button);
                (
                    pr.clone(),
                    Item {
                        blocked,
                        ..item.clone()
                    },
                )
            })
            .collect();
        merge.sort_by_key(|(_, item)| item.rank());
        // A PR stacked on one that waits on the owner follows it, since it merges only once its base did: the stack in
        // one read.
        for (pr, item) in &self.prs {
            let Some(base) = stacked(pr) else {
                continue;
            };
            let Some(mut at) = merge.iter().position(|(waiting, _)| waiting == base)
            else {
                continue;
            };
            while merge
                .get(at + 1)
                .is_some_and(|(_, next)| matches!(next.blocked, Some(Blocked::After(_))))
            {
                at += 1;
            }
            let follows = Item {
                blocked: Some(Blocked::After(base.clone())),
                ..item.clone()
            };
            merge.insert(at + 1, (pr.clone(), follows));
        }
        Ok(merge)
    }
}
