//! Where the notices go, and what waits on a pull request or a run.

use co_core::{
    At,
    Clock,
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
        WatcherNotice,
        mailroom::Mailroom,
        record::{
            Awaited,
            Ending,
            Merge,
            Record,
            Settling,
            Wake,
        },
        room::Room,
    },
    msg::acted::Named,
    send::Settlements,
};
use co_store::{
    action::Action,
    task::Task,
};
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
    /// Logs `text` as the watcher's notice to a member about what the names beside tell, which reaches its session as `wake` says.
    fn notify(
        &self,
        to: (&str, &BTreeSet<Named>),
        text: &str,
        wake: Wake,
    ) -> Result<(), Refusal>;

    /// The piece of `member`'s at which a text about what `on` names would lie now; none where it goes to the member itself.
    fn place(&self, member: &str, on: &BTreeSet<Named>) -> Option<Action>;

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
    /// merge answers, told of the merge by it, but for those of `asked`, whom the word on their row tells of it.
    fn settled(
        &self,
        pr: &PullRequestRef,
        at: Option<At>,
        how: Settling,
        asked: &BTreeSet<String>,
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
    /// Records in `task` the state GitHub reports for each of its linked PRs in `states`, and the steps that decides.
    fn settled(
        &self,
        task: &Task,
        states: &[(&PullRequestRef, PrState)],
    ) -> Result<(), Refusal>;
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

/// The daemon's mailroom: each notice goes into its log as a message the watcher sent.
pub struct RoomNotices {
    /// The mailroom.
    pub room: Arc<Room>,
    /// The time each notice is logged at.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl RoomNotices {
    /// The piece of `member`'s that `on` names.
    fn piece(mailroom: &Mailroom, member: &str, on: &BTreeSet<Named>) -> Option<Action> {
        mailroom.piece_on(member, on, &[])
    }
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
        asked: &BTreeSet<String>,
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
            .settle_beside(pr, at, how, asked)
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

impl Notify for RoomNotices {
    fn notify(
        &self,
        (member, on): (&str, &BTreeSet<Named>),
        text: &str,
        wake: Wake,
    ) -> Result<(), Refusal> {
        let at: At = self.clock.now().into();
        let staged = |mailroom: &Mailroom| {
            let sent = WatcherNotice {
                address: member.to_owned(),
                to: vec![member.to_owned()],
                text: text.to_owned(),
                at,
                wake,
            }
            .sent(mailroom.next_id());
            let sent = match RoomNotices::piece(mailroom, member, on) {
                Some(action) => sent.at_piece(&action),
                None => sent,
            };
            Ok::<_, Refusal>((vec![Record::Sent(sent)], ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(|e| Refusal::new(format!("the notice did not log: {e}"))))
    }

    fn place(&self, member: &str, on: &BTreeSet<Named>) -> Option<Action> {
        self.room
            .read(|mailroom| RoomNotices::piece(mailroom, member, on))
    }

    fn told(&self) -> Result<HashMap<String, HashSet<String>>, Refusal> {
        let written = self.room.read(Mailroom::written);
        written
            .told()
            .map_err(|e| Refusal::new(format!("the notices told do not read: {e}")))
    }
}
