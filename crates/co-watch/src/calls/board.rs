//! What the duty that calls the reviewers shows others: the open seats of each request it follows, by which an author's
//! ask by hand is refused; and what it hears of GitHub.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    fmt,
    mem,
    slice,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        atomic::{
            AtomicBool,
            AtomicU64,
            Ordering,
        },
    },
};

use co_core::{
    At,
    ChangeId,
    ChangeName,
    CompanyRoles,
    DEVELOPER,
    Group,
    Live,
    NamesChange,
    PullRequestRef,
    Refusal,
    Refuses,
    RoleKey,
    Scope,
    Whole as _,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
        Serves,
    },
};
use co_ledger::{
    gripes::Minutes,
    reviews::{
        NeededReview,
        ReviewStands,
        TellsReviews,
    },
    times::Waits,
};
use co_messages::{
    answer::{
        Answer,
        Asks,
        Identify,
    },
    envelope::{
        Asking,
        Outgoing,
        SendRoute,
        SentTo,
    },
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        room::{
            Part,
            Room,
        },
    },
    msg::{
        notices::{
            NoticeError,
            WatcherSends,
        },
        runs::Sitting,
    },
    send::Sending,
};
use co_store::{
    LastMover,
    Movers,
    action::{
        Act,
        Action,
        NamedAction,
    },
    assignments::Assignment,
    exchanges::Exchanges,
    order::Subtask,
    roster::{
        Assigned,
        Change,
        Released,
        Roster,
        SeatOf,
        TellsConversation,
        Why,
    },
    store::{
        Store,
        StoreError,
    },
    task::Turn,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::RawValue;
use thiserror::Error;

use super::{
    KnowsIdle,
    Shut,
    Words,
    shut::Closed,
};
use crate::{
    duty::{
        News,
        news::{
            Bell,
            BellNews,
            CountNews,
        },
    },
    event::GitHubEvent,
    hook::Kind as EventKind,
    prs::{
        Hears,
        HearsSettings,
    },
    unseated::Missing,
};

/// A review seat of a request that no verdict fills at its newest commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenSeat {
    /// The positions that fill it.
    pub group: Group,
    /// The sessions of the members that can fill it; kept in the daemon.
    #[serde(skip)]
    pub readers: BTreeSet<String>,
    /// Who reads, by name; none while it is open to its role.
    pub name: Option<String>,
    /// Since when.
    pub since: At,
    /// The sessions of those who may take it; kept in the daemon, as all below.
    #[serde(skip)]
    pub able: BTreeSet<String>,
    /// The session of who reads.
    #[serde(skip)]
    pub to: Option<String>,
    /// What the ask of who reads says.
    #[serde(skip)]
    pub text: String,
    /// Whether who reads asked for more time.
    #[serde(skip)]
    pub longer: bool,
    /// Whether who reads keeps it until its verdict, as nobody else can fill it.
    #[serde(skip)]
    pub alone: bool,
    /// The sessions of those who heard that it is open.
    #[serde(skip)]
    pub heard: BTreeSet<String>,
    /// When the last of them heard.
    #[serde(skip)]
    pub asked: Option<At>,
    /// The sessions of those who gave it back since the duty's last pass.
    #[serde(skip)]
    pub left: BTreeSet<String>,
    /// The sessions of those in whose chats the daemon does not open it: who gave it back at this commit, or let its time pass.
    #[serde(skip)]
    pub passed: BTreeSet<String>,
    /// The sessions of those of them whose time passed.
    #[serde(skip)]
    pub late: BTreeSet<String>,
    /// The session of who gave the last verdict for it.
    #[serde(skip)]
    pub last: Option<String>,
    /// Whether its call waits for the answer about the request's design. A member may take it all the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
    /// The sessions of those who wrote a part of the change: they read it only in the conversation that was begun for its
    /// review.
    #[serde(skip)]
    pub wrote: BTreeSet<String>,
    /// Whether none of those who may take it is here.
    #[serde(skip)]
    pub nobody: bool,
    /// What its reader does: a review, or a draft of a design; the daemon alone knows it.
    #[serde(skip)]
    pub act: Option<Act>,
    /// What is said of it.
    #[serde(skip)]
    pub(crate) words: Words,
}

impl OpenSeat {
    /// Whether `member` may take it now.
    pub(crate) fn free_for(&self, member: &str) -> bool {
        self.to.is_none() && self.able.contains(member)
    }

    /// Whether the daemon opens it in the chat of `member`: a review of a pull request alone, that the member did not pass on.
    fn opens_for(&self, member: &str) -> bool {
        let is_review = matches!(&self.act, Some(Act::Review { change, .. }) if change.pull_request().is_some());
        is_review
            && !self.waits
            && !self.left.contains(member)
            && !self.passed.contains(member)
    }

    /// Whether those who heard of it had `time` to take it at `now`.
    fn next_hears(&self, now: Timestamp, time: Minutes) -> bool {
        let over = |asked| Timestamp::from(asked) + SignedDuration::from(time) <= now;
        !self.waits && self.asked.is_none_or(over)
    }
}

/// An open request or change that is ready for its reviews.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Followed {
    /// The number of the change that a request shows; none for a request that shows none.
    pub number: Option<ChangeId>,
    /// The task it is for.
    pub task: String,
    /// The session of the member that linked or opened it.
    pub author: String,
    /// Its open seats; none once every review is in.
    pub seats: Vec<OpenSeat>,
    /// Its reviews that are in.
    pub given: Vec<NeededReview>,
    /// The reviewers whose changes stand at its newest commit, by name: its author has to push where there is one.
    pub changes: Vec<String>,
}

impl From<&OpenSeat> for NeededReview {
    fn from(seat: &OpenSeat) -> NeededReview {
        let since = seat.since;
        let stands = match &seat.to {
            Some(by) => ReviewStands::Read {
                by: by.clone(),
                since,
            },
            None if seat.nobody => ReviewStands::NobodyCan,
            // Without anybody who may take it `nobody` is set, so a stop of the work has emptied it.
            None if seat.able.is_empty() => ReviewStands::Stopped,
            None if seat.waits => ReviewStands::WaitsForDesign,
            None => ReviewStands::Free { since },
        };
        NeededReview {
            group: seat.group.clone(),
            stands,
        }
    }
}

/// A request with a seat that waits for the answer about its design.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WaitsForDesign {
    /// The request.
    pub pr: PullRequestRef,
    /// The task it is for.
    pub task: String,
    /// The session of the member that linked it.
    pub author: String,
}

/// Rings while a seat waits for the answer about its design, for the duty that has the question asked.
#[derive(Debug)]
struct WaitBell {
    bell: Bell,
    rung: BellNews,
}

impl Default for WaitBell {
    fn default() -> WaitBell {
        let (bell, rung) = Bell::hung();
        WaitBell { bell, rung }
    }
}

/// The requests whose reviewers the duty calls, as its last pass left them.
#[derive(Clone, Debug)]
pub struct CallBoard {
    /// The conversation that each reader's chat came to for a review and had that printed in, by its session, with when that
    /// one began: the next take there asks for more time.
    came: Arc<Mutex<BTreeMap<String, At>>>,
    /// Each by its link, or by its number where no request shows it.
    followed: Arc<Mutex<BTreeMap<ChangeName, Followed>>>,
    /// What keeps the seats closed of each open request that has none, but for one whose reviews are in.
    shut: Arc<Mutex<Closed>>,
    /// The session of the member that linked each draft.
    drafts: Arc<Mutex<BTreeMap<PullRequestRef, String>>>,
    /// Held by a pass of the duty and by a take, so that a seat goes to one member.
    turn: Arc<Mutex<()>>,
    /// The requests whose answer about the design could not be written: their architects are called without it.
    gave_up: Arc<Mutex<BTreeSet<PullRequestRef>>>,
    waits: Arc<WaitBell>,
    /// How long each call waits.
    times: Live<Waits>,
    /// Whether a pass of the duty has filled it since the daemon started.
    filled: Arc<AtomicBool>,
    /// The groups that nobody was called for, of each request whose lead was asked to do it.
    uncalled: Arc<Mutex<BTreeMap<ChangeName, Vec<Group>>>>,
}

impl TellsReviews for CallBoard {
    fn reviews(&self) -> BTreeMap<PullRequestRef, Vec<NeededReview>> {
        let followed = self.followed.lock().whole();
        let reviews = followed.iter().filter_map(|(change, one)| {
            let open = one.seats.iter().map(NeededReview::from);
            let all = open.chain(one.given.iter().cloned()).collect();
            Some((change.pull_request()?.clone(), all))
        });
        reviews.collect()
    }
}

impl CallBoard {
    /// An empty board, whose calls wait as `times` says.
    pub fn of(times: Live<Waits>) -> CallBoard {
        CallBoard {
            came: Arc::default(),
            followed: Arc::default(),
            shut: Arc::default(),
            drafts: Arc::default(),
            turn: Arc::default(),
            gave_up: Arc::default(),
            waits: Arc::default(),
            times,
            filled: Arc::default(),
            uncalled: Arc::default(),
        }
    }

    /// How long each call waits now.
    pub(crate) fn times(&self) -> Arc<Waits> {
        self.times.now()
    }

    /// Shows `followed` and `drafts` in place of what the pass before left, and tells whether a review stands otherwise, or
    /// nobody knew of any before.
    pub fn show(
        &self,
        followed: BTreeMap<ChangeName, Followed>,
        drafts: BTreeMap<PullRequestRef, String>,
    ) -> bool {
        let before = self.reviews();
        *self.followed.lock().whole() = followed;
        *self.drafts.lock().whole() = drafts;
        let is_first = !self.filled.swap(true, Ordering::AcqRel);
        if !self.waiting().is_empty() {
            self.waits.bell.ring();
        }
        is_first || self.reviews() != before
    }

    /// Says of each of `shut` what keeps its seats closed, in place of what the pass before said.
    pub(crate) fn shuts(&self, shut: Closed) {
        *self.shut.lock().whole() = shut;
    }

    /// What keeps the seats of `change` closed; none while one is open or read. `next` tells whose move it waits for.
    fn shut(
        &self,
        change: &ChangeName,
        next: impl FnOnce() -> Option<LastMover>,
    ) -> Option<Shut> {
        if !self.is_filled() {
            return Some(Shut::Starting);
        }
        if let Some(shut) = self.shut.lock().whole().why(change) {
            return Some(shut.clone());
        }
        let Some(followed) = self.seats(change) else {
            return Some(Shut::Over);
        };
        followed
            .seats
            .is_empty()
            .then(|| match followed.changes.is_empty() {
                true => Shut::Reviewed { next: next() },
                false => Shut::Changes(followed.changes),
            })
    }

    /// The groups of `missing`, whose approves the merge of `change` lacks, that have no seat though nothing keeps it closed;
    /// none where each has one or a reason. That it is over is none, for a request whose merge waits for a review. A review that
    /// any reviewer may give is a developer's.
    pub(crate) fn unseated(
        &self,
        change: &ChangeName,
        missing: Missing,
    ) -> Option<Vec<Group>> {
        let shut = self.shut(change, || None);
        let is_called = match shut {
            Some(Shut::Reviewed { .. } | Shut::Over) => false,
            Some(_) => return None,
            None => true,
        };
        let mut groups = match missing {
            Missing::Of(groups) => groups,
            Missing::Any if is_called => return None,
            Missing::Any => vec![vec![DEVELOPER.to_owned()]],
        };
        if is_called {
            let followed = self.seats(change)?;
            // Its author pushes first.
            if !followed.changes.is_empty() {
                return None;
            }
            groups.retain(|group| {
                let mut seats = followed.seats.iter();
                !seats.any(|seat| group.iter().any(|role| seat.group.contains(role)))
            });
        }
        (!groups.is_empty()).then_some(groups)
    }

    /// Whether nothing told how `change` stands, so that its seats are not known.
    pub(crate) fn is_unread(&self, change: &ChangeName) -> bool {
        self.shut(change, || None) == Some(Shut::Unread)
    }

    /// Takes `uncalled`, the groups of each request whose lead was asked to call for them, from now on: an ask for the verdict
    /// may wait at each such review. Whether they are others than before.
    pub(crate) fn names(&self, uncalled: BTreeMap<ChangeName, Vec<Group>>) -> bool {
        let mut known = self.uncalled.lock().whole();
        let moved = *known != uncalled;
        *known = uncalled;
        moved
    }

    /// What has a duty look while a seat waits for the answer about its design; the first who asks takes it.
    pub(crate) fn waits_news(&self) -> Option<Box<dyn News>> {
        self.waits.rung.taken()
    }

    /// The requests with a seat that waits for the answer about their design. None whose seats nobody may take: a stop of
    /// the work starts no question.
    pub fn waiting(&self) -> Vec<WaitsForDesign> {
        let followed = self.followed.lock().whole();
        let waits = |seat: &OpenSeat| seat.waits && !seat.able.is_empty();
        let waiting = followed
            .iter()
            .filter(|(_, one)| one.seats.iter().any(waits));
        waiting
            .filter_map(|(change, one)| {
                Some(WaitsForDesign {
                    pr: change.pull_request()?.clone(),
                    task: one.task.clone(),
                    author: one.author.clone(),
                })
            })
            .collect()
    }

    /// Lets the seats of `pr` go without the answer about its design.
    pub(crate) fn give_up(&self, pr: &PullRequestRef) {
        self.gave_up.lock().whole().insert(pr.clone());
    }

    pub(crate) fn gave_up(&self, pr: &PullRequestRef) -> bool {
        self.gave_up.lock().whole().contains(pr)
    }

    /// The session of the member that linked `pr`, where it is a draft.
    pub fn drafted(&self, pr: &PullRequestRef) -> Option<String> {
        self.drafts.lock().whole().get(pr).cloned()
    }

    /// The open seats of `change`; none where the duty calls nobody for it.
    pub fn seats(&self, change: &impl NamesChange) -> Option<Followed> {
        let name = self.listed(change.name());
        self.followed.lock().whole().get(&name).cloned()
    }

    /// Each change with an open seat that a member has, and those of its seats; none before the first pass of the duty.
    pub fn taken(&self) -> Option<Vec<(ChangeName, Followed)>> {
        if !self.is_filled() {
            return None;
        }
        let followed = self.followed.lock().whole();
        let taken = followed.iter().map(|(change, one)| {
            let mut one = one.clone();
            one.seats.retain(|seat| seat.to.is_some());
            (change.clone(), one)
        });
        Some(taken.filter(|(_, one)| !one.seats.is_empty()).collect())
    }

    /// Whether the chat of `member`, who has a seat since `since`, came to its conversation in that second or after it; told once
    /// of each.
    fn arrived(&self, roster: &Roster, member: &str, since: At) -> bool {
        let running = roster.running.get(member).map(|running| running.since);
        let Some(began) = running.filter(|began| *began >= since) else {
            return false;
        };
        let mut came = self.came.lock().whole();
        came.insert(member.to_owned(), began) != Some(began)
    }

    /// Forgets that the chat of `member` came to its conversation, and gives when that began.
    fn takes_back_arrival(&self, member: &str) -> Option<At> {
        self.came.lock().whole().remove(member)
    }

    /// The chat of `member` came to its conversation, which began `at`.
    fn arrives(&self, member: String, at: At) {
        self.came.lock().whole().insert(member, at);
    }

    /// Whether `member` reviews a change: it has the seat, or its time for that passed and no verdict fills the seat, which it may
    /// read on for. None before the first pass of the duty.
    pub fn reviews_now(&self, member: &str) -> Option<bool> {
        if !self.is_filled() {
            return None;
        }
        let followed = self.followed.lock().whole();
        let mut seats = followed.values().flat_map(|one| &one.seats);
        Some(seats.any(|seat| {
            let reads = seat.to.as_deref() == Some(member) || seat.late.contains(member);
            reads && !matches!(seat.act, Some(Act::Draft { .. }))
        }))
    }

    /// Whether a pass of the duty has filled it: before the first one nobody knows which seats are open.
    pub fn is_filled(&self) -> bool {
        self.filled.load(Ordering::Acquire)
    }

    /// What whoever takes a seat that nobody has would do, in each role that fills it, and the reviews that an ask opens a seat
    /// for; none before the first pass of the duty.
    fn open(&self) -> Option<Vec<Action>> {
        self.is_filled().then(|| {
            let followed = self.followed.lock().whole();
            let seats = followed.values().flat_map(|one| &one.seats);
            let free = seats.filter(|seat| seat.to.is_none());
            let actions = free.flat_map(|seat| {
                let roles = seat.group.iter();
                roles.filter_map(|role| {
                    Some(Action {
                        role: role.as_str().into(),
                        act: seat.act.clone()?,
                    })
                })
            });
            let uncalled = self.uncalled.lock().whole();
            let uncalled = uncalled.iter().flat_map(|(change, groups)| {
                let roles = groups.iter().flatten();
                roles.map(|role| Action::review(role.as_str(), change.clone()))
            });
            actions.chain(uncalled).collect()
        })
    }

    /// The name that `change` stands under here: its link where a request shows it.
    fn listed(&self, change: ChangeName) -> ChangeName {
        let ChangeName::Number(number) = change else {
            return change;
        };
        let followed = self.followed.lock().whole();
        let mut shown = followed.iter();
        let link = shown.find(|(_, one)| one.number == Some(number));
        link.map_or(change, |(link, _)| link.clone())
    }

    /// Keeps every take waiting until the guard goes.
    pub(crate) fn turn(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().whole()
    }

    /// Who heard since the last pass, or at it, that the seat of `group` on `change` is open, and when the last of them did.
    pub(crate) fn heard(
        &self,
        change: &ChangeName,
        group: &Group,
    ) -> (BTreeSet<String>, Option<At>) {
        self.of_seat(change, group, |seat| (seat.heard.clone(), seat.asked))
            .unwrap_or_default()
    }

    /// Since when the seat of `group` on `change` waits for the answer about its design.
    pub(crate) fn waits_since(&self, change: &ChangeName, group: &Group) -> Option<At> {
        self.of_seat(change, group, |seat| seat.waits.then_some(seat.since))?
    }

    /// Who gave the seat of `group` on `change` back since the last pass, and since when it is open where nobody took it.
    pub(crate) fn left(
        &self,
        change: &ChangeName,
        group: &Group,
    ) -> Option<(BTreeSet<String>, Option<At>)> {
        self.of_seat(change, group, |seat| (seat.left.clone(), Some(seat.since)))
    }

    /// What `read` makes of the seat of `group` on `change`.
    fn of_seat<T>(
        &self,
        change: &ChangeName,
        group: &Group,
        read: impl FnOnce(&OpenSeat) -> T,
    ) -> Option<T> {
        let followed = self.followed.lock().whole();
        let mut seats = followed.get(change)?.seats.iter();
        seats.find(|seat| seat.group == *group).map(read)
    }

    /// What the asks of all who read say.
    pub(crate) fn asks(&self) -> BTreeSet<String> {
        let followed = self.followed.lock().whole();
        let seats = followed.values().flat_map(|followed| &followed.seats);
        seats.map(|seat| seat.text.clone()).collect()
    }

    /// What the ask of `member`, who reads for the seat of `group` on `change`, says, and whether they asked for more time; none
    /// where the seat is not known here as theirs.
    pub(crate) fn reads(
        &self,
        change: &ChangeName,
        group: &Group,
        member: &str,
    ) -> Option<(String, bool)> {
        self.of_seat(change, group, |seat| {
            let own = seat.to.as_deref() == Some(member);
            own.then(|| (seat.text.clone(), seat.longer))
        })?
    }

    /// Keeps the seat of `change` that `member` reads for longer, once; none where `member` reads for none.
    fn longer(&self, change: &ChangeName, member: &str) -> Option<bool> {
        self.own(change, member, |seat| {
            seat.alone || !mem::replace(&mut seat.longer, true)
        })
    }

    /// What `change` makes of the seat of `name` that `member` has; none where they have none.
    fn own<T>(
        &self,
        name: &ChangeName,
        member: &str,
        change: impl FnOnce(&mut OpenSeat) -> T,
    ) -> Option<T> {
        let mut followed = self.followed.lock().whole();
        let mut seats = followed.get_mut(name)?.seats.iter_mut();
        seats
            .find(|seat| seat.to.as_deref() == Some(member))
            .map(change)
    }

    /// The review that `member` reads, and its seat: the one taken last, where a lead reads several.
    fn held(&self, member: &str) -> Option<(ChangeName, OpenSeat)> {
        let followed = self.followed.lock().whole();
        let seats = followed
            .iter()
            .flat_map(|(change, one)| one.seats.iter().map(move |seat| (change, seat)));
        let own = seats.filter(|(_, seat)| {
            seat.to.as_deref() == Some(member)
                && matches!(seat.act, Some(Act::Review { .. }))
        });
        let (change, seat) = own.max_by_key(|(_, seat)| seat.since)?;
        Some((change.clone(), seat.clone()))
    }

    /// What `change` makes of the open seat that `member` may take and `fits` lets through: one that a message waits at, by
    /// `asked`, else the one that has waited longest; none where there is none. Nobody holds two seats of one request.
    fn oldest<T>(
        &self,
        member: &str,
        fits: impl Fn(&ChangeName, &OpenSeat) -> bool,
        asked: &BTreeSet<Action>,
        change: impl FnOnce(&ChangeName, &mut OpenSeat) -> T,
    ) -> Option<T> {
        let mut followed = self.followed.lock().whole();
        let seats = followed.iter_mut().flat_map(|(pr, followed)| {
            let holds = followed
                .seats
                .iter()
                .any(|seat| seat.to.as_deref() == Some(member));
            let seats = followed
                .seats
                .iter_mut()
                .filter(move |seat| !holds && seat.free_for(member));
            let number = followed.number;
            seats.map(move |seat| (pr, number, seat))
        });
        let waits = |pr: &ChangeName, number: Option<ChangeId>, seat: &OpenSeat| {
            let number = number.map(ChangeName::Number);
            asked.iter().any(|action| {
                action.role.is_in(&seat.group)
                    && action.act.change().is_some_and(|change| {
                        change == pr || Some(change) == number.as_ref()
                    })
            })
        };
        let (pr, _, seat) = seats
            .filter(|(pr, _, seat)| fits(pr, seat))
            .min_by_key(|(pr, number, seat)| (!waits(pr, *number, seat), seat.since))?;
        Some(change(pr, seat))
    }
}

/// `calls.read`: the open seats of a change whose reviewers are called; none of any other.
pub struct CallsRoute;

impl Route for CallsRoute {
    const NAME: &'static str = "calls.read";
    type Ask = ChangeName;
    type Answer = Vec<OpenSeat>;
    const WRITES: bool = false;
}

impl Serves for CallBoard {
    type Route = CallsRoute;
    type Error = Infallible;

    fn serve(&self, change: ChangeName) -> Result<Vec<OpenSeat>, Infallible> {
        Ok(self
            .seats(&change)
            .map(|followed| followed.seats)
            .unwrap_or_default())
    }
}

impl fmt::Display for OpenSeat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let positions = Turn::positions(slice::from_ref(&self.group));
        match &self.name {
            Some(name) => write!(f, "{positions}: {name} reads since {}", self.since),
            None if self.waits => write!(
                f,
                "{positions}: open to that role since {}, and called once the question about its design is answered",
                self.since
            ),
            None => write!(f, "{positions}: open to that role since {}", self.since),
        }
    }
}

/// `msg.send` where the duty calls the reviewers: an author's own new ask of a member of an open seat is refused.
pub struct CalledSends {
    /// What sends.
    pub sending: Sending,
    /// The open seats.
    pub board: CallBoard,
    /// Has the duty look again: an ask for a verdict may open a seat.
    pub news: CallNews,
    /// Rings where a question waits at a research that nobody works on: a free chat goes on with it.
    pub offers: Bell,
}

impl Answer<SendRoute> for CalledSends {
    fn answer(&self, asking: &Asking, ask: Outgoing) -> Result<SentTo, Refusal> {
        if let Some(refusal) = self.refused(asking, &ask)? {
            return Err(refusal);
        }
        let draft = self.draft(&ask)?;
        let judges = ask.kind.verdicts().next().is_some();
        let sent = Answer::<SendRoute>::answer(&self.sending, asking, ask)?;
        if judges {
            self.news.all();
        }
        if !sent.comes.is_empty() {
            self.offers.ring();
        }
        Ok(SentTo { draft, ..sent })
    }
}

impl CalledSends {
    /// The members that a message to `address` reaches now; for an action, who works on it.
    fn members(&self, address: &str) -> Result<Vec<String>, Refusal> {
        if let Ok(typed) = address.parse::<NamedAction>() {
            let Some(action) = self.sending.staff.key(typed)? else {
                return Ok(Vec::new());
            };
            let runner =
                |mailroom: &Mailroom| mailroom.runner(&action).map(str::to_owned);
            return Ok(self.sending.room.read(runner).into_iter().collect());
        }
        self.sending.staff.reach()?.directory.resolve(address)
    }

    /// The draft whose verdict `ask` asks of another than its author. Nobody judges a draft, so its sender is told.
    fn draft(&self, ask: &Outgoing) -> Result<Option<PullRequestRef>, Refusal> {
        let mut drafts = ask.kind.verdicts();
        let Some((pr, author)) =
            drafts.find_map(|pr| Some((pr.clone(), self.board.drafted(pr)?)))
        else {
            return Ok(None);
        };
        let to = self.members(&ask.address)?;
        Ok(to.iter().any(|member| *member != author).then_some(pr))
    }

    /// Why `ask` does not go out: it asks for a review whose seat is the duty's to call.
    fn refused(
        &self,
        asking: &Asking,
        ask: &Outgoing,
    ) -> Result<Option<Refusal>, Refusal> {
        let mut called = ask.kind.verdicts();
        let Some((pr, followed)) = called.find_map(|pr| {
            let seats = self.board.seats(pr)?;
            (seats.author == asking.member.as_str()).then_some((pr, seats))
        }) else {
            return Ok(None);
        };
        let to = self.members(&ask.address)?;
        let typed = ask.address.parse::<NamedAction>().ok();
        let typed = typed
            .map(|typed| self.sending.staff.key(typed))
            .transpose()?;
        // Of a seat that is free the role is asked, by the review that the ask goes to.
        let role = typed
            .flatten()
            .filter(|action| matches!(action.act, Act::Review { .. } | Act::Cover(_)))
            .map(|action| action.role);
        let sits = |seat: &&OpenSeat| {
            to.iter().any(|member| seat.readers.contains(member))
                || role.as_ref().is_some_and(|role| role.is_in(&seat.group))
        };
        let Some(seat) = followed.seats.iter().find(sits) else {
            return Ok(None);
        };
        let positions = Turn::positions(slice::from_ref(&seat.group));
        let stands = match (&seat.name, seat.group.first()) {
            (Some(name), Some(role)) => {
                let at = Action::review(role.as_str(), pr.clone().into());
                format!(
                    "{name} has it. A question about it: `co msg send {at} --ask --body-file -`."
                )
            }
            (Some(name), None) => format!("{name} has it."),
            (None, _) => "Whoever of that role is free takes it.".to_owned(),
        };
        Ok(Some(Refusal::new(format!(
            "`co` told of the {positions} seat of {pr} at {}: ask nobody by hand. {stands}",
            seat.since
        ))))
    }
}

/// `calls.take`: gives the caller a seat of the request named, or the one that has waited longest of all it may take, and
/// answers what its ask says. Asked again by who has it, it leaves it to them once for as long again.
pub struct TakeRoute;

impl Route for TakeRoute {
    const NAME: &'static str = "calls.take";
    type Ask = Option<ChangeName>;
    type Answer = Taken;
}

/// A review that a member took, or has for as long again.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Taken {
    /// The change.
    pub change: ChangeName,
    /// What the member reads of it.
    pub said: String,
    /// How much of the change it reads.
    pub reads: Scope,
    /// What the member does, by the name that its conversation is kept under; none by an older version.
    #[serde(default)]
    pub action: Option<Action>,
    /// Whether the member's chat goes on with it in another conversation, once the turn is over.
    #[serde(default)]
    pub moves: bool,
}

/// `calls.leave`: opens the seat of the request that the caller has to its role again, and answers what it did.
pub struct LeaveRoute;

impl Route for LeaveRoute {
    const NAME: &'static str = "calls.leave";
    type Ask = ChangeName;
    type Answer = String;
}

/// `calls.reading`: since when the caller has a review seat of the request; none where it has none.
pub struct ReadingRoute;

impl Route for ReadingRoute {
    const NAME: &'static str = "calls.reading";
    type Ask = ChangeName;
    type Answer = Option<At>;
    const WRITES: bool = false;
}

/// `calls.hear`: what the caller hears of the seat that has waited longest of those it may take and did not hear of; none
/// where there is none, or while another member who just heard of it has time to take it.
pub struct HearRoute;

impl Route for HearRoute {
    const NAME: &'static str = "calls.hear";
    type Ask = ();
    type Answer = Option<String>;
}

/// Where a member's chat goes on with a review.
struct Stands {
    /// What the member does, by the name that its conversation is kept under.
    action: Action,
    /// Since when the member has it.
    since: At,
    /// Whether that is another conversation, once the turn is over.
    moves: bool,
}

/// Why no seat was given.
#[derive(Debug, Error)]
pub enum NotTaken {
    /// No open seat is one the caller may take.
    #[error("no review waits that you can take: you hear of the next one")]
    Nothing,
    /// The request has no open seat.
    #[error("{change} has no open seat: {shut}")]
    NoSeat {
        /// The request or change.
        change: ChangeName,
        /// What keeps them closed.
        shut: Shut,
    },
    /// Somebody else has it, or it is not the caller's to take.
    #[error("{change} has no open seat for you: {seats}")]
    NotYours {
        /// The request or change.
        change: ChangeName,
        /// How each seat stands.
        seats: String,
    },
    /// The caller wrote a part of it and asks from the conversation of another work.
    #[error(
        "you wrote a part of {0}, so you take its review only from the conversation that was begun for that review"
    )]
    AtWork(ChangeName),
    /// The caller's chat goes on with a row it took, whose conversation comes first.
    #[error(
        "no review is taken: this chat goes on with {} {} in the conversation of that row once your turn is over, and the row \
         would lose it. End your turn, and take the review there.",
        .0.task, .0.row
    )]
    RowAhead(Subtask),
    /// What the conversation was begun for, or who has what, did not read.
    #[error("{0}")]
    Unread(Refusal),
    /// Who has the seat was not written down.
    #[error(transparent)]
    Unwritten(#[from] StoreError),
    /// The ask did not log.
    #[error(transparent)]
    Ask(#[from] NoticeError),
}

impl Refuses for NotTaken {}

/// Why a seat was not given back.
#[derive(Debug, Error)]
pub enum NotLeft {
    /// The caller has no seat of it.
    #[error("you have no review of {0} to give back")]
    NoSeat(ChangeName),
    /// Nobody else can fill it.
    #[error("nobody else can give your review of {0}: it stays yours until your verdict")]
    Alone(ChangeName),
    /// Who had it did not read.
    #[error("{0}")]
    Unread(Refusal),
    /// That it is given back was not written down.
    #[error(transparent)]
    Unwritten(#[from] StoreError),
    /// Its ask was not taken back.
    #[error(transparent)]
    Ask(#[from] NoticeError),
}

impl Refuses for NotLeft {}

/// Gives the seats to those who take them, and opens those that are given back.
#[derive(Clone)]
pub struct SeatTakes {
    /// The seats.
    pub board: CallBoard,
    /// Logs the ask of who takes one.
    pub sends: WatcherSends,
    /// Has the duty look again once a member heard of one.
    pub news: CallNews,
    /// Whose move a request without an open seat waits for.
    pub movers: Arc<dyn Movers>,
    /// The staff, whose logs tell who has what.
    pub staff: Arc<KeptStaff>,
    /// The store, in whose staff log a seat is given.
    pub store: Arc<Store>,
    /// Whose turn ends with nothing in hand.
    pub idle: Arc<dyn KnowsIdle>,
    /// Rings the exchange, which brings a chat to its review.
    pub exchange: Bell,
}

/// `calls.take`, served: it goes by the conversation that asks beside the member.
pub struct ServedTakes {
    /// What gives the seats.
    pub takes: SeatTakes,
    /// Who names the member and the conversation.
    pub identify: Arc<dyn Identify>,
}

impl Handler for ServedTakes {
    fn routes(&self) -> &'static [&'static str] {
        &[TakeRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        let identify = &*self.identify;
        TakeRoute::reply(ask, |change| {
            let asking = identify.asking(caller)?;
            Ok::<_, Refusal>(self.takes.take(
                &asking,
                &Asks { identify, caller },
                change,
            )?)
        })
    }
}

impl Sitting for SeatTakes {
    fn open(&self) -> Option<Vec<Action>> {
        self.board.open()
    }
}

impl SeatTakes {
    /// `act` as `member` does it, in the position that its verdict counts for.
    fn action(&self, member: &str, act: Act) -> Result<Action, Refusal> {
        let directory = self.sends.staff.reach()?.directory;
        let role = directory.staff.get(member);
        let role = role.ok_or_else(|| {
            Refusal::new(format!("{member} is not on the staff, so it has no review"))
        })?;
        Ok(Action {
            role: CompanyRoles::position_of(role).into(),
            act,
        })
    }

    /// How the seat that `assigned` gives stands once that is written.
    fn once(&self, assigned: &Assigned) -> Result<Option<Assignment>, Refusal> {
        let roster = self.staff.members_now()?.roster.after(assigned.clone());
        let set = self.sends.settings.now();
        let have = self.staff.assignments_of(&roster, &set)?;
        let of = SeatOf::act(&assigned.action.act);
        Ok(of.and_then(|of| have.seat(&of, &assigned.group).cloned()))
    }

    /// Whether the chat of `member` came to the review of `assigned` since it has the seat, and goes nowhere from there.
    fn is_there(&self, member: &str, assigned: &Assigned) -> Result<bool, Refusal> {
        let roster = self.staff.members_now()?.roster;
        let set = self.sends.settings.now();
        let have = self.staff.assignments_of(&roster, &set)?;
        let of = SeatOf::act(&assigned.action.act);
        let has = of.and_then(|of| have.seat(&of, &assigned.group));
        let Some((has, running)) = has.zip(roster.running.get(member)) else {
            return Ok(false);
        };
        let given = roster.given_at((member, &running.conversation), &has.kept_by);
        Ok(has.goes.is_none() && given.is_some_and(|given| given >= has.since))
    }

    /// Gives `member`, whose turn ends, the open review that waits longest, where it has nothing in hand: its chat goes there as
    /// the turn is over. Whether it did.
    fn opens(&self, asking: &Asking) -> Result<bool, Refusal> {
        let member = asking.member.as_str();
        let waiting = self.sends.room.read(Mailroom::waited_at);
        let fits = |_: &ChangeName, seat: &OpenSeat| seat.opens_for(member);
        // Every take waits for the turn: what its member has in hand is read before.
        let is_open = self
            .board
            .oldest(member, fits, &waiting, |_, _| ())
            .is_some();
        if !is_open || !self.idle.ends(&self.staff.members_now()?.roster, member)? {
            return Ok(false);
        }
        let turn = self.board.turn();
        let open = self
            .board
            .oldest(member, fits, &waiting, |_, seat| seat.clone());
        let Some(seat) = open else {
            return Ok(false);
        };
        let roster = self.staff.members_now()?.roster;
        let have = self
            .staff
            .assignments_of(&roster, &self.sends.settings.now())?;
        if have.reads(member) {
            return Ok(false);
        }
        let Some(act) = seat.act else {
            return Ok(false);
        };
        let assigned = Assigned {
            at: self.sends.clock.now().into(),
            action: self.action(member, act)?,
            session: member.to_owned(),
            group: seat.group,
        };
        self.writes(assigned.clone(), "assigned")
            .map_err(Refusal::of)?;
        let (text, acts) = (&seat.words.opened, &seat.words.acts);
        self.sends
            .ask_read(member, Some(&assigned.action), text, acts)
            .map_err(Refusal::of)?;
        self.board.oldest(member, fits, &waiting, |_, seat| {
            seat.to = Some(member.to_owned());
            seat.name = Some(asking.name.as_str().to_owned());
            seat.since = assigned.at;
            seat.text.clone_from(text);
        });
        drop(turn);
        self.sends.room.moved(Part::Seats);
        self.exchange.ring();
        Ok(true)
    }

    /// The open tasks that have `change` where more than one does: no pass follows it then.
    fn shared(&self, change: &ChangeName) -> Result<Option<Vec<String>>, Refusal> {
        self.staff.read(|index, _| {
            let shared = index.task_of(&change.subject()).err();
            shared.map(|shared| shared.tasks)
        })
    }

    /// Writes `line` to the staff log.
    fn writes(&self, line: impl Into<Change>, kind: &str) -> Result<(), StoreError> {
        let line = [line.into()];
        self.store.write(|write| write.add_rows(&line, kind))
    }

    /// What the conversation that `runs` tells was begun for, where that is a review: the change, by the name that its seats
    /// have, and the role.
    fn reviews_apart(
        &self,
        member: &str,
        runs: &dyn TellsConversation,
    ) -> Result<Option<(ChangeName, RoleKey)>, NotTaken> {
        let begun = self.staff.read(|_, roster| {
            let begun = roster.runs_for((member, runs)).and_then(Action::reviewed);
            begun.map(|(change, role)| (change.clone(), role.clone()))
        });
        let begun = begun.map_err(NotTaken::Unread)?;
        Ok(begun.map(|(change, role)| (self.board.listed(change), role)))
    }

    /// Whether the chat of `member` goes on with a review in another conversation than the one that asks, as `runs` tells, which
    /// it has to run by the staff log too.
    fn is_exchanged(
        &self,
        member: &str,
        runs: &dyn TellsConversation,
    ) -> Result<bool, Refusal> {
        let roster = self.staff.members_now()?.roster;
        let running = roster.running.get(member).map(|one| &one.conversation);
        if running.is_none() || runs.conversation(&roster).as_ref() != running {
            return Ok(false);
        }
        let chats = Exchanges::chats(&self.sends.settings.now(), &roster);
        Ok(chats.map_err(Refusal::of)?.contains(member))
    }

    /// The same as [`CallBoard::arrived`], by the staff as it stands now.
    fn arrived(&self, member: &str, since: At) -> bool {
        let staff = self.staff.members_now().inspect_err(|error| {
            tracing::warn!(%error, member, "whether a chat came to its review is not known");
        });
        staff.is_ok_and(|staff| self.board.arrived(&staff.roster, member, since))
    }

    /// Forgets that the chat of `member` came to its conversation, as a take noted it, and gives when that began: its next take is
    /// the first one there again.
    pub fn takes_back_arrival(&self, member: &str) -> Option<At> {
        self.board.takes_back_arrival(member)
    }

    /// The chat of `member` has the review in its conversation, which began `at`: its next take asks for longer.
    pub fn arrives(&self, member: String, at: At) {
        self.board.arrives(member, at);
    }

    /// Gives the member of `asking` the seat, and answers what its ask says. Who wrote a part of the change takes it only from
    /// the conversation, as `runs` tells, that was begun for its review, or where its chat goes there for it. The staff log has
    /// the seat before its ask goes out: a pass of the duty sends one that a stop kept back.
    pub fn take(
        &self,
        asking: &Asking,
        runs: &dyn TellsConversation,
        change: Option<ChangeName>,
    ) -> Result<Taken, NotTaken> {
        let (member, name) = (asking.member.as_str(), asking.name.as_str());
        // Without an answer it reads where it is.
        let goes_there = self.is_exchanged(member, runs).unwrap_or_else(|error| {
            tracing::warn!(%error, member, "whether a chat is exchanged is not known");
            false
        });
        if goes_there {
            let have = self.staff.assignments(&self.sends.settings.now());
            let have = have.map_err(NotTaken::Unread)?;
            if let Some(Act::Work(row)) = have.next(member).map(|next| &next.action.act) {
                return Err(NotTaken::RowAhead(row.clone()));
            }
        }
        let turn = self.board.turn();
        let change = change.map(|change| self.board.listed(change));
        if let Some(change) = &change
            && let Some((text, brief, reads, act, group)) =
                self.board.own(change, member, |seat| {
                    let again = seat.last.as_deref() == Some(member);
                    let reads = seat.words.reads(again);
                    let text = seat.text.clone();
                    let brief = seat.words.brief.clone();
                    (text, brief, reads, seat.act.clone(), seat.group.clone())
                })
        {
            let act = act.ok_or(NotTaken::Nothing)?;
            // Nobody waits for its time, so a take says what it is of each time.
            let writes = matches!(act, Act::Draft { .. });
            let assigned = Assigned {
                at: self.sends.clock.now().into(),
                action: self.action(member, act).map_err(NotTaken::Unread)?,
                session: member.to_owned(),
                group,
            };
            let Stands {
                action,
                since,
                moves,
            } = self
                .stands(goes_there, &assigned)
                .map_err(NotTaken::Unread)?;
            if moves {
                self.writes(assigned, "assigned")?;
            }
            // The time for a review counts once it is read, not for the way there.
            let arrives = !moves && goes_there && self.arrived(member, since);
            // No take is refused for the time: the chat may have lost the change to a compaction.
            let said = if arrives || writes {
                Words::told(text, &brief)
            } else if !moves && self.board.longer(change, member) == Some(false) {
                format!(
                    "{change} stays yours, for no more time than you had: you asked for more once. Give your verdict, or its role \
                     takes the seat."
                )
            } else {
                format!("{change} stays yours.")
            };
            return Ok(Taken {
                change: change.clone(),
                said,
                reads,
                action: Some(action),
                moves,
            });
        }
        let begun = self.reviews_apart(member, runs)?;
        let lets = |one: &ChangeName, seat: &OpenSeat| {
            let of_seat = |(change, role): &(ChangeName, RoleKey)| {
                change == one && role.is_in(&seat.group)
            };
            !seat.wrote.contains(member)
                || goes_there
                || begun.as_ref().is_some_and(of_seat)
        };
        let named = |one: &ChangeName, seat: &OpenSeat| {
            change.as_ref().is_none_or(|change| change == one) && lets(one, seat)
        };
        let waiting = self.sends.room.read(Mailroom::waited_at);
        let open = self.board.oldest(member, named, &waiting, |change, seat| {
            let again = seat.last.as_deref() == Some(member);
            let words = &seat.words;
            let ask = (words.ask(again), words.acts.clone());
            let seat = (seat.act.clone(), seat.group.clone());
            let ask = (ask, words.brief.clone());
            (change.clone(), ask, words.reads(again), seat)
        });
        let Some((taken, ((text, acts), brief), reads, (act, group))) = open else {
            let Some(change) = change else {
                return Err(NotTaken::Nothing);
            };
            let next = || change.pull_request().and_then(|pr| self.movers.mover(pr));
            let shut = self.board.shut(&change, next);
            if matches!(shut, None | Some(Shut::Reviewed { .. } | Shut::Changes(_)))
                && let Some(taken) = self
                    .judged(member, goes_there, &change)
                    .map_err(NotTaken::Unread)?
            {
                return Ok(taken);
            }
            if let Some(mut shut) = shut {
                if shut == Shut::Over
                    && let Some(tasks) = self.shared(&change).map_err(NotTaken::Unread)?
                {
                    shut = Shut::Shared(tasks);
                }
                return Err(NotTaken::NoSeat { change, shut });
            }
            let followed = self.board.seats(&change).unwrap_or_default();
            let mut seats = followed.seats.iter();
            if seats.any(|seat| seat.free_for(member) && !lets(&change, seat)) {
                return Err(NotTaken::AtWork(change));
            }
            let seats: Vec<String> =
                followed.seats.iter().map(ToString::to_string).collect();
            return Err(NotTaken::NotYours {
                change,
                seats: seats.join("; "),
            });
        };
        let act = act.ok_or(NotTaken::Nothing)?;
        let action = self.action(member, act).map_err(NotTaken::Unread)?;
        let since = self.sends.clock.now().into();
        let assigned = Assigned {
            at: since,
            action: action.clone(),
            session: member.to_owned(),
            group,
        };
        self.writes(assigned.clone(), "assigned")?;
        // Who leads work runs no review, so its ask lies with the member.
        let reach = self.sends.staff.reach().map_err(NoticeError::from)?;
        let review = (!reach.directory.leads_work(member)).then_some(&action);
        self.sends.ask_read(member, review, &text, &acts)?;
        self.board.oldest(member, named, &waiting, |_, seat| {
            seat.to = Some(member.to_owned());
            seat.name = Some(name.to_owned());
            seat.since = since;
            seat.text = text.clone();
            seat.left.remove(member);
        });
        drop(turn);
        self.sends.room.moved(Part::Seats);
        let has = self.once(&assigned).unwrap_or_else(|error| {
            tracing::warn!(%error, member, "the conversation of a review is not known");
            None
        });
        let moves = goes_there && has.as_ref().is_some_and(|has| has.goes.is_some());
        Ok(Taken {
            change: taken,
            said: Words::told(text, &brief),
            reads,
            action: Some(has.map_or(action, |has| has.kept_by)),
            moves,
        })
    }

    /// Where the chat of the member goes on with the review whose seat `assigned` gives. `goes_there` where it is one that is
    /// exchanged.
    fn stands(&self, goes_there: bool, assigned: &Assigned) -> Result<Stands, Refusal> {
        let is_there = goes_there && self.is_there(&assigned.session, assigned)?;
        let has = self.once(assigned)?;
        let goes = has.as_ref().is_some_and(|has| has.goes.is_some());
        Ok(Stands {
            since: has.as_ref().map_or(assigned.at, |has| has.since),
            action: has.map_or_else(|| assigned.action.clone(), |has| has.kept_by),
            moves: goes_there && !is_there && goes,
        })
    }

    /// The review of `change` whose newest commit `member` gave its verdict on, where no seat of its role waits: it has the change
    /// to read once more, and no seat. None for a chat that `goes_there`, to each piece in its own conversation, and runs another one now.
    fn judged(
        &self,
        member: &str,
        goes_there: bool,
        change: &ChangeName,
    ) -> Result<Option<Taken>, Refusal> {
        let act = Act::Review {
            change: change.clone(),
            seat: None,
        };
        let action = self.action(member, act)?;
        let subject = change.subject();
        let is_given = self.staff.read(|index, roster| {
            let task = index.task_of(&subject).ok().flatten();
            let given = task.is_some_and(|task| {
                let thread = task.thread(&subject);
                let judged = || {
                    thread
                        .iter()
                        .rev()
                        .filter(|entry| entry.verdict().is_some())
                };
                let own = judged().find(|entry| entry.event.session == member);
                // The newest verdict of all is at the newest commit that anybody judged.
                own.zip(judged().next())
                    .is_some_and(|(own, newest)| own.sha() == newest.sha())
            });
            let running = roster.running.get(member).map(|one| &one.conversation);
            let knows =
                running.is_some_and(|one| roster.known_to(member, one).contains(&action));
            given && (!goes_there || knows)
        })?;
        let followed = self.board.seats(change).unwrap_or_default();
        let waits = followed
            .seats
            .iter()
            .any(|seat| action.role.is_in(&seat.group));
        Ok((is_given && !waits).then(|| Taken {
            change: change.clone(),
            said: format!(
                "Your verdict on {change} is recorded, and no review of it waits for you. Hand in again only where you judge \
                 otherwise now."
            ),
            reads: Scope::Whole,
            action: Some(action),
            moves: false,
        }))
    }

    /// The review that the member of `asking` has the seat of now and reads in the conversation that `runs` tells, as its take
    /// gave it: none without one. Nothing of the seat changes.
    pub fn held(
        &self,
        asking: &Asking,
        runs: &dyn TellsConversation,
    ) -> Result<Option<Taken>, Refusal> {
        let member = asking.member.as_str();
        let Some((change, seat)) = self.board.held(member) else {
            return Ok(None);
        };
        let Some(act) = seat.act else {
            return Ok(None);
        };
        let assigned = Assigned {
            at: seat.since,
            action: self.action(member, act)?,
            session: member.to_owned(),
            group: seat.group,
        };
        let goes_there = self.is_exchanged(member, runs)?;
        let Stands { action, moves, .. } = self.stands(goes_there, &assigned)?;
        Ok((!moves).then(|| Taken {
            change,
            said: Words::told(seat.text, &seat.words.brief),
            reads: seat.words.reads(seat.last.as_deref() == Some(member)),
            action: Some(action),
            moves,
        }))
    }

    /// Opens the seat of `change` that `member` has to its role again, without the ask of it.
    fn leave(&self, member: &str, change: ChangeName) -> Result<String, NotLeft> {
        let turn = self.board.turn();
        let change = self.board.listed(change);
        let held = self.board.own(&change, member, |seat| {
            let told = (seat.text.clone(), seat.act.clone(), seat.group.clone());
            (seat.alone, told)
        });
        let Some((alone, (text, Some(act), group))) = held else {
            return Err(NotLeft::NoSeat(change));
        };
        if alone {
            return Err(NotLeft::Alone(change));
        }
        let now = self.sends.clock.now().into();
        let released = Released {
            at: now,
            action: self.action(member, act).map_err(NotLeft::Unread)?,
            session: member.to_owned(),
            group,
            why: Why::GivenBack,
        };
        self.writes(released, "released")?;
        self.sends.take_back(&text)?;
        self.board.own(&change, member, |seat| {
            seat.to = None;
            seat.name = None;
            seat.since = now;
            seat.text.clear();
            seat.longer = false;
            seat.heard.insert(member.to_owned());
            seat.left.insert(member.to_owned());
        });
        drop(turn);
        self.sends.room.moved(Part::Seats);
        // The role hears of it by a pass.
        self.news.all();
        Ok(format!("{change} is open to its role again."))
    }
}

impl Answer<LeaveRoute> for SeatTakes {
    fn answer(&self, asking: &Asking, change: ChangeName) -> Result<String, Refusal> {
        Ok(self.leave(asking.member.as_str(), change)?)
    }
}

impl Answer<ReadingRoute> for SeatTakes {
    fn answer(&self, asking: &Asking, change: ChangeName) -> Result<Option<At>, Refusal> {
        let seats = self.board.seats(&change).unwrap_or_default().seats;
        let own = |seat: &&OpenSeat| seat.to.as_deref() == Some(asking.member.as_str());
        Ok(seats.iter().find(own).map(|seat| seat.since))
    }
}

impl Answer<HearRoute> for SeatTakes {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Option<String>, Refusal> {
        let member = asking.member.as_str();
        let opens = self.opens(asking).unwrap_or_else(|error| {
            tracing::warn!(%error, member, "whether a review is opened for a member is not known: it hears of the open ones");
            false
        });
        if opens {
            return Ok(None);
        }
        let turn = self.board.turn();
        let now = self.sends.clock.now();
        let time = self.board.times().next;
        let new = |_: &ChangeName, seat: &OpenSeat| {
            !seat.heard.contains(member) && seat.next_hears(now, time)
        };
        let waiting = self.sends.room.read(Mailroom::waited_at);
        let offer = self.board.oldest(member, new, &waiting, |_, seat| {
            seat.heard.insert(member.to_owned());
            seat.asked = Some(now.into());
            seat.words.offer.clone()
        });
        drop(turn);
        if offer.is_some() {
            // The next one hears of it by a pass, which counts from now.
            self.news.all();
        }
        Ok(offer)
    }
}

/// The requests that GitHub's events named since the duty last looked.
#[derive(Debug, Default)]
pub(crate) struct Named {
    pub(crate) requests: BTreeSet<PullRequestRef>,
}

/// What hears of the requests at GitHub.
#[derive(Clone)]
pub struct CallNews {
    room: Arc<Room>,
    named: Arc<Mutex<Named>>,
    /// How many events came.
    heard: Arc<AtomicU64>,
}

impl CallNews {
    /// What hears of them, over the room whose tasks the duty follows too.
    pub fn of(room: Arc<Room>) -> CallNews {
        CallNews {
            room,
            named: Arc::default(),
            heard: Arc::default(),
        }
    }

    /// Has the duty look again: what a request needs may have changed for all of them.
    pub fn all(&self) {
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }

    /// What wakes a duty that follows them: a change of the tasks or the staff, or an event of GitHub's.
    pub(crate) fn wakes(&self) -> Box<dyn News> {
        let heard = Arc::clone(&self.heard);
        let count = move |room: &Room, _: &Mailroom| {
            [heard.load(Ordering::SeqCst), room.moves(Part::Store)]
        };
        Box::new(CountNews::since(None, &self.room, count))
    }

    /// What was named since the last look.
    pub(crate) fn take(&self) -> Named {
        mem::take(&mut *self.named.lock().whole())
    }
}

impl HearsSettings for CallNews {
    fn settings_moved(&self) {
        self.all();
    }
}

impl Hears for CallNews {
    fn hear(&self, event: &GitHubEvent) {
        let Some(number) = event
            .number
            .filter(|_| event.kind == EventKind::PullRequest)
        else {
            return;
        };
        let repo = event.repo.clone();
        self.named
            .lock()
            .whole()
            .requests
            .insert(PullRequestRef { repo, number });
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}
