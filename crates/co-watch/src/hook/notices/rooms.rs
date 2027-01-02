//! Where the notices go, and what waits on a pull request or a run.

use co_core::{
    At,
    Clock,
    MANAGER,
    PrState,
    PullRequestRef,
    Refusal,
    RunRef,
    Sha,
};
use co_github::{
    GitHub,
    RunStand,
    Settlement,
};
use co_messages::{
    messages::{
        mailroom::Mailroom,
        record::{
            Awaited,
            Ending,
            Merge,
            RowsAtMerge,
            Settling,
            Wake,
        },
        room::Room,
    },
    msg::{
        acted::Named,
        notices::{
            About,
            GoesTo,
            WatcherSends,
        },
    },
    send::Settlements,
};
use co_store::task::Task;
use std::{
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
    },
    slice,
    sync::Arc,
};

/// Where the watcher's notices go.
pub trait Notify: Send + Sync {
    /// Logs `text` as the watcher's notice to a member about what the names beside tell, which reaches its session as `wake`
    /// says.
    fn notify(
        &self,
        to: (&str, &BTreeSet<Named>),
        text: &str,
        wake: Wake,
    ) -> Result<(), Refusal>;

    /// Where a text for `member` about what `on` names would go now: the action that it would lie at, or whoever would get it.
    fn places(
        &self,
        member: &str,
        on: &BTreeSet<Named>,
    ) -> Result<HashSet<String>, Refusal>;

    /// Each text the watcher logged so far, with the members it went to, the actions it lies at and who read it there.
    fn told(&self) -> Result<HashMap<String, HashSet<String>>, Refusal>;
}

/// Where a pull request's merge or close is logged for the asks parked until it.
pub trait Settles: Send + Sync {
    /// Whether an ask waits for `pr` to merge or close.
    fn waits_on(&self, pr: &PullRequestRef) -> bool;

    /// Whether an open ask of `member`'s names `pr` alone, as one for its review does.
    fn asked(&self, member: &str, pr: &PullRequestRef) -> bool;

    /// Whether a merge line for `pr` at `head` stands open.
    fn lined(&self, pr: &PullRequestRef, head: &Sha) -> bool;

    /// Each pull request an ask waits on to merge or close.
    fn waited(&self) -> Vec<PullRequestRef>;

    /// Logs that `pr` settled as `how` says, at `at` as GitHub gives it, else now; the author of each merge line that a
    /// merge answers, told of the merge by it, but for those whose row it ends by `rows`, whom the word on that tells of it.
    fn settled(
        &self,
        pr: &PullRequestRef,
        at: Option<At>,
        how: Settling,
        rows: &RowsAtMerge,
    ) -> Result<Vec<String>, Refusal>;

    /// Each pull request an item on the owner's list waits on.
    fn listed(&self) -> BTreeSet<PullRequestRef>;

    /// When the first item on the owner's list that waits on `pr` was added; none when none does.
    fn listed_since(&self, pr: &PullRequestRef) -> Option<At>;

    /// Logs that `ending` of `pr` came, at `at` as GitHub gives it, else now, and takes the items that wait on it off the
    /// owner's list, each manager who added one told in the same write.
    fn unlisted(
        &self,
        pr: &PullRequestRef,
        ending: &Ending,
        at: Option<At>,
    ) -> Result<(), Refusal>;

    /// Each workflow run whose approval or end somebody waits to read of.
    fn runs(&self) -> BTreeSet<RunRef>;

    /// Logs what `run`, which stands as `now`, changes: the items it ends off the owner's list, and its end after an
    /// approval, each told in the same write.
    fn run_moved(&self, run: &RunRef, now: &RunStand) -> Result<(), Refusal>;

    /// The members whose items' end told them that `pr` merged.
    fn merge_told(&self, pr: &PullRequestRef) -> Vec<String>;
}

/// A settlement, as the mailroom logs it.
pub(crate) trait Merging {
    /// How the PR ended; None for one still open.
    fn ending(&self) -> Option<Ending>;

    /// How the PR settled, a merge with its head and commit where GitHub gave one; None for one still open.
    fn settling(&self) -> Option<Settling>;
}

impl Merging for Settlement {
    fn ending(&self) -> Option<Ending> {
        match self.state {
            PrState::Open => None,
            PrState::Merged => Some(Ending::Merged(self.by.clone())),
            PrState::Closed => Some(Ending::Closed),
        }
    }

    fn settling(&self) -> Option<Settling> {
        match self.state {
            PrState::Open => None,
            PrState::Merged => {
                Some(Settling::Merged(self.commit.as_ref().map(|commit| Merge {
                    head: self.head.to_string(),
                    commit: commit.to_string(),
                })))
            }
            PrState::Closed => Some(Settling::Closed),
        }
    }
}

/// Where a linked pull request's merge, close or reopening is recorded in an open task linking it.
pub trait TaskSettles: Send + Sync {
    /// Records in `task` the state GitHub reports for a PR it links, whose last commit is this, and the steps that decides.
    fn settled(
        &self,
        task: &Task,
        at: (&PullRequestRef, &Sha),
        state: PrState,
    ) -> Result<(), Refusal>;

    /// Records that the review of `pr` is over, a coworker's PR that merged or closed before, unless its task went on since it was
    /// read as `task`.
    fn reviewed(&self, task: &Task, pr: &PullRequestRef) -> Result<(), Refusal>;
}

/// GitHub, read for how a pull request a park or an item on the owner's list would wait on ended already.
pub struct GitHubSettlements<G>(pub Arc<G>);

impl<G: GitHub + Send + Sync> Settlements for GitHubSettlements<G> {
    fn settled(&self, pr: &PullRequestRef) -> Result<Option<Ending>, Refusal> {
        let read = self.0.settlements(slice::from_ref(pr))?.whole()?;
        Ok(read.values().find_map(Merging::ending))
    }

    fn settling(&self, pr: &PullRequestRef) -> Result<Option<Settling>, Refusal> {
        let read = self.0.settlements(slice::from_ref(pr))?.whole()?;
        Ok(read.values().find_map(Merging::settling))
    }

    fn run(&self, run: &RunRef) -> Result<RunStand, Refusal> {
        Ok(self.0.run_stand(run)?)
    }
}

/// The daemon's mailroom, in whose log each merge or close goes.
pub struct RoomNotices {
    /// The mailroom.
    pub room: Arc<Room>,
    /// The time each is logged at.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Settles for RoomNotices {
    fn waits_on(&self, pr: &PullRequestRef) -> bool {
        self.room.read(|mailroom| mailroom.waits_on(pr))
    }

    fn asked(&self, member: &str, pr: &PullRequestRef) -> bool {
        self.room.read(|mailroom| {
            let mut asks = mailroom.inbox(member).queue();
            asks.any(|ask| mailroom.review_ask(ask).is_some_and(|ask| ask.pr == *pr))
        })
    }

    fn lined(&self, pr: &PullRequestRef, head: &Sha) -> bool {
        self.room.read(|mailroom| {
            mailroom
                .merge_lines(pr)
                .any(|line| line.sha == head.as_str())
        })
    }

    fn waited(&self) -> Vec<PullRequestRef> {
        self.room.read(Mailroom::waited)
    }

    fn settled(
        &self,
        pr: &PullRequestRef,
        at: Option<At>,
        how: Settling,
        rows: &RowsAtMerge,
    ) -> Result<Vec<String>, Refusal> {
        let at = at.unwrap_or_else(|| self.clock.now().into());
        let authors = |mailroom: &Mailroom| {
            mailroom
                .merge_lines(pr)
                .map(|line| line.by.clone())
                .collect()
        };
        let answered = match &how {
            Settling::Merged(Some(_)) => self.room.read(authors),
            Settling::Merged(None) | Settling::Closed => Vec::new(),
        };
        self.room
            .settle_beside(pr, at, how, rows)
            .map_err(|e| Refusal::new(format!("the settle did not log: {e}")))?;
        Ok(answered)
    }

    fn listed(&self) -> BTreeSet<PullRequestRef> {
        self.room.read(|mailroom| {
            mailroom
                .awaited_items()
                .filter_map(|item| item.link.clone())
                .collect()
        })
    }

    fn listed_since(&self, pr: &PullRequestRef) -> Option<At> {
        self.room
            .read(|mailroom| mailroom.items_on(pr).map(|item: &Awaited| item.at).min())
    }

    fn runs(&self) -> BTreeSet<RunRef> {
        self.room
            .read(|mailroom| mailroom.runs().into_iter().cloned().collect())
    }

    fn run_moved(&self, run: &RunRef, now: &RunStand) -> Result<(), Refusal> {
        self.room
            .run_moved(run, now, self.clock.now().into())
            .map_err(|e| Refusal::new(format!("what the run changed did not log: {e}")))
    }

    fn merge_told(&self, pr: &PullRequestRef) -> Vec<String> {
        self.room
            .read(|mailroom| mailroom.merge_told(pr).map(str::to_owned).collect())
    }

    fn unlisted(
        &self,
        pr: &PullRequestRef,
        ending: &Ending,
        at: Option<At>,
    ) -> Result<(), Refusal> {
        let at = at.unwrap_or_else(|| self.clock.now().into());
        self.room
            .end_items(pr, ending, at)
            .map_err(|e| Refusal::new(format!("the item's end did not log: {e}")))
    }
}

impl Notify for WatcherSends {
    fn notify(
        &self,
        (member, on): (&str, &BTreeSet<Named>),
        text: &str,
        wake: Wake,
    ) -> Result<(), Refusal> {
        let on = About::Named(on.clone());
        self.tell((member, &on, &[]), text, wake, |sent| sent)
            .map(drop)
            .map_err(|e| Refusal::new(format!("the notice did not log: {e}")))
    }

    fn places(
        &self,
        member: &str,
        on: &BTreeSet<Named>,
    ) -> Result<HashSet<String>, Refusal> {
        let on = About::Named(on.clone());
        let goes_to = self
            .goes_to(member, &on, &[])
            .map_err(|e| Refusal::new(format!("where a notice goes: {e}")))?;
        Ok(match goes_to {
            GoesTo::Action(action) => HashSet::from([action.to_string()]),
            GoesTo::Address(address) => {
                let directory = self.staff.reach()?.directory;
                let to = |address: &str| directory.resolve(address).unwrap_or_default();
                // The managers hear what is for a lead that the company has not, or that is off.
                let managers = match address == member {
                    true => Vec::new(),
                    false => to(MANAGER),
                };
                to(&address).into_iter().chain(managers).collect()
            }
        })
    }

    fn told(&self) -> Result<HashMap<String, HashSet<String>>, Refusal> {
        let written = self.room.read(Mailroom::written);
        written
            .told()
            .map_err(|e| Refusal::new(format!("the notices told do not read: {e}")))
    }
}
