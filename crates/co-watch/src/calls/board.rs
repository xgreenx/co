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
    members::{
        KeptStaff,
        Members,
        Sits,
    },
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
    exchanges::Exchanges,
    order::Subtask,
    roster::{
        Roster,
        TellsConversation,
    },
    settings::SettingsSet,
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

use super::Words;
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
    prs::Hears,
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
    /// When who reads last took it again, to go on with it in another conversation.
    #[serde(skip)]
    pub again: Option<At>,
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
    /// Whose chat has the conversation of the review still, having given it back.
    #[serde(skip)]
    pub leaving: Option<Leaving>,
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
    /// What its reader does: a review, or a draft of a design; none for a design that names no row.
    #[serde(skip)]
    pub act: Option<Act>,
    /// What is said of it.
    #[serde(skip)]
    pub(crate) words: Words,
}

impl OpenSeat {
    /// Whether `member` may take it now.
    pub(crate) fn free_for(&self, member: &str) -> bool {
        let leaving = self.leaving.as_ref();
        self.to.is_none()
            && self.able.contains(member)
            && leaving.is_none_or(|leaving| leaving.member == member)
    }

    /// When who reads took it last.
    fn took(&self) -> At {
        self.again.map_or(self.since, |again| again.max(self.since))
    }

    /// Whether those who heard of it had `time` to take it at `now`.
    fn next_hears(&self, now: Timestamp, time: Minutes) -> bool {
        let over = |asked| Timestamp::from(asked) + SignedDuration::from(time) <= now;
        !self.waits && self.asked.is_none_or(over)
    }
}

/// A seat that was given back while the chat of who did so ran the conversation of its review: whoever takes it next goes on in
/// that one, so it opens to nobody else before that lies in the store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaving {
    /// The session of who gave it back.
    pub member: String,
    /// When.
    pub at: At,
}

impl Leaving {
    /// When the seat opens all the same, `time` being how long a seat is kept.
    pub(crate) fn until(&self, time: Minutes) -> Timestamp {
        Timestamp::from(self.at) + SignedDuration::from(time)
    }

    /// Whether the chat still runs, by `roster`, the conversation that was begun for the review of the change with `names` by
    /// one of `group`, and `time` is not over at `now`.
    pub(crate) fn lasts(
        &self,
        roster: &Roster,
        (names, group): (&BTreeSet<ChangeName>, &Group),
        (now, time): (Timestamp, Minutes),
    ) -> bool {
        let member = roster.by_session(&self.member);
        let running = member.and_then(|_| roster.running.get(&self.member));
        let keeper = running.and_then(|running| {
            Action::keeper(roster.known_to(&self.member, &running.conversation))
        });
        let role = keeper.and_then(|keeper| keeper.reviews(names));
        now < self.until(time) && role.is_some_and(|role| role.is_in(group))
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

impl Followed {
    /// The names of it, which its request has as `change`.
    pub(crate) fn names(&self, change: &ChangeName) -> BTreeSet<ChangeName> {
        let number = self.number.map(ChangeName::Number);
        number.into_iter().chain([change.clone()]).collect()
    }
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

/// A review that the chat of its reader goes on with in the conversation of that review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatMove {
    /// The change.
    pub change: ChangeName,
    /// The review, by the name that its conversation is kept under.
    pub action: Action,
    /// Whether that conversation may know nothing else: its reader wrote a part of the change.
    pub apart: bool,
    /// When its reader took it last.
    pub at: At,
}

/// A seat whose reader's chat has yet to go to the conversation of the review.
struct Ahead {
    /// What the seat says that the reader does.
    act: Act,
    /// The reader's session.
    reader: String,
    goes: SeatMove,
}

/// How a reader has a seat.
#[derive(Clone, Copy, Debug)]
struct HasSeat {
    /// Whether it wrote a part of the change.
    wrote: bool,
    /// When it took the seat last: by that it goes on with the review now.
    took: At,
}

impl HasSeat {
    /// The review `action` of the change that has `names`, by the name under which a conversation was given it, and whether the
    /// chat of `member` goes on with it in another conversation than it runs now: in one that knows the review, or for who wrote
    /// a part of the change in one that knows nothing else. One that knows nothing yet does for a review that no stored one
    /// knows, but for who wrote a part: only the daemon's word tells that theirs was begun for the review. A conversation that
    /// began since the reader took the seat last is the one that it came to, or chose itself.
    fn place(
        &self,
        roster: &Roster,
        member: &str,
        (names, action): (&BTreeSet<ChangeName>, Action),
    ) -> (Action, bool) {
        if action.reviewed().is_none() {
            return (action, false);
        }
        let running = roster.running.get(member);
        let is_it = |one: &&Action| one.reviews(names) == Some(&action.role);
        let known = running.map(|running| roster.known_to(member, &running.conversation));
        let all = known.unwrap_or_default();
        let known = all.iter().find(is_it).cloned();
        let knows = match self.wrote {
            true => roster.begun_for(member).is_some_and(|one| is_it(&one)),
            false => known.is_some(),
        };
        let given = roster.given();
        let given = match given.contains(&action) {
            true => None,
            false => given.into_iter().find(is_it).cloned(),
        };
        let action = known.or(given).unwrap_or(action);
        let is_new = !self.wrote && all.is_empty() && !roster.is_stored(&action);
        let moves =
            !knows && !is_new && running.is_some_and(|running| running.since < self.took);
        (action, moves)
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
            drafts: Arc::default(),
            turn: Arc::default(),
            gave_up: Arc::default(),
            waits: Arc::default(),
            times,
            filled: Arc::default(),
        }
    }

    /// How long each call waits now.
    pub(crate) fn times(&self) -> Arc<Waits> {
        self.times.now()
    }

    /// Shows `followed` and `drafts` in place of what the pass before left, and tells whether a review stands otherwise.
    pub fn show(
        &self,
        followed: BTreeMap<ChangeName, Followed>,
        drafts: BTreeMap<PullRequestRef, String>,
    ) -> bool {
        let before = self.reviews();
        *self.followed.lock().whole() = followed;
        *self.drafts.lock().whole() = drafts;
        self.filled.store(true, Ordering::Release);
        if !self.waiting().is_empty() {
            self.waits.bell.ring();
        }
        self.reviews() != before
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

    /// The role as which `member` has a seat of the design `pr`, a draft still; none where they have none.
    pub(crate) fn designs(&self, pr: &PullRequestRef, member: &str) -> Option<String> {
        self.drafted(pr)?;
        let seats = self.seats(pr)?.seats;
        let seat = seats
            .into_iter()
            .find(|seat| seat.to.as_deref() == Some(member))?;
        seat.group.into_iter().next()
    }

    /// The open seats of `change`; none where the duty calls nobody for it.
    pub fn seats(&self, change: &impl NamesChange) -> Option<Followed> {
        let name = self.listed(change.name());
        self.followed.lock().whole().get(&name).cloned()
    }

    /// Each change with an open seat that a member has, and those of its seats; none before the first pass of the duty.
    pub fn taken(&self) -> Option<Vec<(ChangeName, Followed)>> {
        if !self.filled.load(Ordering::Acquire) {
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

    /// The reviews that a chat has yet to go on with in the conversation of each, by the session of the reader: of the chats
    /// that change their conversation by `set`, by the seat that the reader has and what the log says of the chat.
    pub fn moving(
        &self,
        set: &SettingsSet,
        roster: &Roster,
    ) -> Result<BTreeMap<String, SeatMove>, Refusal> {
        let mut moves: BTreeMap<String, SeatMove> = BTreeMap::new();
        for Ahead { reader, goes, .. } in self.ahead(set, roster)? {
            let last = moves.get(&reader).map(|last| last.at);
            if last.is_none_or(|last| last < goes.at) {
                moves.insert(reader, goes);
            }
        }
        Ok(moves)
    }

    /// Each of them: a reader may have several.
    fn ahead(&self, set: &SettingsSet, roster: &Roster) -> Result<Vec<Ahead>, Refusal> {
        let chats = Exchanges::chats(set, roster).map_err(Refusal::of)?;
        let mut moves = Vec::new();
        for (change, followed) in self.taken().unwrap_or_default() {
            for seat in &followed.seats {
                let member = seat.to.as_ref().filter(|to| chats.contains(*to));
                let member = member.and_then(|member| roster.by_session(member));
                let Some((member, act)) = member.zip(seat.act.clone()) else {
                    continue;
                };
                let action = Action {
                    role: CompanyRoles::position_of(&member.role).into(),
                    act: act.clone(),
                };
                let has = HasSeat {
                    wrote: seat.wrote.contains(&member.session),
                    took: seat.took(),
                };
                let names = followed.names(&change);
                let (action, moves_there) =
                    has.place(roster, &member.session, (&names, action));
                if moves_there {
                    let goes = SeatMove {
                        change: change.clone(),
                        action,
                        apart: has.wrote,
                        at: has.took,
                    };
                    let reader = member.session.clone();
                    moves.push(Ahead { act, reader, goes });
                }
            }
        }
        Ok(moves)
    }

    /// Whether the chat of `member`, who has a seat since `since`, came to its conversation after that; told once of each.
    fn arrived(&self, roster: &Roster, member: &str, since: At) -> bool {
        let running = roster.running.get(member).map(|running| running.since);
        let Some(began) = running.filter(|began| *began > since) else {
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

    /// Every seat that no verdict fills, taken or not; none before the first pass of the duty.
    fn open(&self) -> Option<Vec<OpenSeat>> {
        self.filled.load(Ordering::Acquire).then(|| {
            let followed = self.followed.lock().whole();
            let seats = followed.values().flat_map(|one| &one.seats);
            seats.cloned().collect()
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

    /// Whose chat has the conversation of the review still, having given back the seat of `group` on `change`.
    pub(crate) fn leaving(&self, change: &ChangeName, group: &Group) -> Option<Leaving> {
        self.of_seat(change, group, |seat| seat.leaving.clone())?
    }

    /// Opens to its role each seat that was given back whose conversation has left the chat by `roster`, or did not for as long
    /// as a seat is kept, and gives the sessions of the chats that the others wait for.
    pub fn opens_left(&self, roster: &Roster, now: Timestamp) -> BTreeSet<String> {
        let time = self.times().seat;
        let mut waited = BTreeSet::new();
        let mut followed = self.followed.lock().whole();
        for (change, one) in followed.iter_mut() {
            let names = one.names(change);
            for seat in &mut one.seats {
                let leaving = seat.leaving.take();
                seat.leaving = leaving.filter(|leaving| {
                    leaving.lasts(roster, (&names, &seat.group), (now, time))
                });
                waited.extend(seat.leaving.iter().map(|leaving| leaving.member.clone()));
            }
        }
        waited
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

    /// What the ask of who reads for the seat of `group` on `change` says; none while nobody does.
    pub(crate) fn ask(&self, change: &ChangeName, group: &Group) -> Option<String> {
        let followed = self.followed.lock().whole();
        let mut seats = followed
            .get(change)
            .into_iter()
            .flat_map(|followed| &followed.seats);
        let seat = seats.find(|seat| seat.group == *group && seat.to.is_some());
        seat.map(|seat| seat.text.clone())
    }

    /// What the asks of all who read say.
    pub(crate) fn asks(&self) -> BTreeSet<String> {
        let followed = self.followed.lock().whole();
        let seats = followed.values().flat_map(|followed| &followed.seats);
        seats.map(|seat| seat.text.clone()).collect()
    }

    /// Whether `member` reads for the seat of `group` on `change` and asked for more time.
    pub(crate) fn keeps(&self, change: &ChangeName, group: &Group, member: &str) -> bool {
        let followed = self.followed.lock().whole();
        let mut seats = followed
            .get(change)
            .into_iter()
            .flat_map(|followed| &followed.seats);
        seats.any(|seat| {
            seat.group == *group && seat.longer && seat.to.as_deref() == Some(member)
        })
    }

    /// When `member`, who reads for the seat of `group` on `change`, last took it again.
    pub(crate) fn again(
        &self,
        change: &ChangeName,
        group: &Group,
        member: &str,
    ) -> Option<At> {
        let own =
            |seat: &OpenSeat| seat.again.filter(|_| seat.to.as_deref() == Some(member));
        self.of_seat(change, group, own)?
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
            None if self.leaving.is_some() => write!(
                f,
                "{positions}: given back at {}, and open to that role once the conversation of the review has left the chat of \
                 who did",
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
}

impl Answer<SendRoute> for CalledSends {
    fn answer(&self, asking: &Asking, ask: Outgoing) -> Result<SentTo, Refusal> {
        if let Some(refusal) = self.refused(asking, &ask)? {
            return Err(refusal);
        }
        let draft = self.draft(&ask)?;
        let sent = Answer::<SendRoute>::answer(&self.sending, asking, ask)?;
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
    /// What the member does; none for a design that names no row, and for somebody who is not on the staff.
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

/// Why no seat was given.
#[derive(Debug, Error)]
pub enum NotTaken {
    /// No open seat is one the caller may take.
    #[error("no review waits that you can take: you hear of the next one")]
    Nothing,
    /// The duty knows no open seat of the request.
    #[error("{change} waits for no review: {}", match next {
        Some(next) => format!("the next move is of {next}"),
        None => "it is a draft, held, over, or all its reviews are in".to_owned(),
    })]
    NoSeat {
        /// The request or change.
        change: ChangeName,
        /// Whose move it was found to wait for; none where nobody looked yet.
        next: Option<LastMover>,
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
    /// The caller has had the seat for longer already.
    #[error(
        "you asked for more time on {0} once: give your verdict, or its role takes the seat"
    )]
    Longer(ChangeName),
    /// What the conversation was begun for, or goes on with, did not read.
    #[error("{0}")]
    Unread(Refusal),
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
    /// Its ask was not taken back.
    #[error(transparent)]
    Ask(#[from] NoticeError),
}

impl Refuses for NotLeft {}

/// Tells which row the chat of a member goes on with next.
pub trait RowsAhead: Send + Sync {
    /// The row that `member` took and that its chat goes on with in the conversation of that row, once the turn is over; none
    /// for one whose conversation is not exchanged.
    fn row_ahead(&self, member: &str) -> Result<Option<Subtask>, Refusal>;
}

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
    /// Which row goes before a review.
    pub rows: Arc<dyn RowsAhead>,
    /// The staff, whose roster tells what a conversation was begun for.
    pub staff: Arc<KeptStaff>,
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
    fn sits(&self) -> Option<Vec<Sits>> {
        let seats = self.board.open()?;
        let ahead = self.ahead().unwrap_or_else(|error| {
            tracing::warn!(%error, "which reviews go on in another conversation is not known");
            BTreeSet::new()
        });
        let sits = seats
            .into_iter()
            .flat_map(|seat| match (seat.act, seat.to) {
                (None, _) => Vec::new(),
                (Some(act), Some(member)) => {
                    let action = self.action(&member, Some(act.clone()));
                    let one = (act, member);
                    let ahead = ahead.contains(&one);
                    let session = Some(one.1);
                    let sits = action.map(|action| Sits {
                        action,
                        session,
                        ahead,
                    });
                    sits.into_iter().collect()
                }
                (Some(act), None) => {
                    let roles = seat.group.iter().map(|role| Sits {
                        action: Action {
                            role: role.as_str().into(),
                            act: act.clone(),
                        },
                        session: None,
                        ahead: false,
                    });
                    roles.collect()
                }
            });
        Some(sits.collect())
    }
}

impl SeatTakes {
    /// The reviews that a chat has yet to go on with in the conversation of each, with the session of the reader.
    fn ahead(&self) -> Result<BTreeSet<(Act, String)>, Refusal> {
        let roster = self.staff.members_now()?.roster;
        let ahead = self.board.ahead(&self.sends.settings.now(), &roster)?;
        Ok(ahead.into_iter().map(|one| (one.act, one.reader)).collect())
    }

    /// `act` as `member` does it, in the position that its verdict counts for.
    fn action(&self, member: &str, act: Option<Act>) -> Option<Action> {
        let reach = self.sends.staff.reach().inspect_err(|error| {
            tracing::warn!(%error, member, "the role of who took a review is not known");
        });
        let role = reach.ok()?.directory.staff.get(member).cloned()?;
        let role = CompanyRoles::position_of(&role).into();
        let act = act?;
        Some(Action { role, act })
    }

    /// What `member`, who has the seat of `change` as `has` says, does there, and whether in another conversation, which its chat
    /// goes on in once the turn is over: `goes_there` tells that it can.
    fn goes_on(
        &self,
        member: &str,
        change: &ChangeName,
        (act, has): (Option<Act>, HasSeat),
        goes_there: bool,
    ) -> (Option<Action>, bool) {
        let Some(action) = self.action(member, act) else {
            return (None, false);
        };
        match self.staff.members_now() {
            Ok(Members { roster, .. }) => {
                let names = self.board.seats(change).unwrap_or_default().names(change);
                let (action, moves) = has.place(&roster, member, (&names, action));
                (Some(action), moves && goes_there)
            }
            Err(error) => {
                tracing::warn!(%error, member, "the conversation of a review is not known");
                (Some(action), false)
            }
        }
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

    /// Opens the seats that were given back whose conversations have left the chats of who did.
    fn opens_left(&self) {
        match self.staff.members_now() {
            Ok(staff) => {
                let now = self.sends.clock.now();
                self.board.opens_left(&staff.roster, now);
            }
            Err(error) => {
                tracing::warn!(%error, "whether a review that was given back left its chat is not known");
            }
        }
    }

    /// What the seat of `group` on `change`, which `member` gives back at `at`, waits for; none where their chat does not run
    /// the conversation of that review, or keeps its own for all it does.
    fn leaving(
        &self,
        member: &str,
        (change, group): (&ChangeName, &Group),
        at: At,
    ) -> Result<Option<Leaving>, Refusal> {
        let roster = self.staff.members_now()?.roster;
        let chats = Exchanges::chats(&self.sends.settings.now(), &roster);
        let is_exchanged = chats.map_err(Refusal::of)?.contains(member);
        let names = self.board.seats(change).unwrap_or_default().names(change);
        let leaving = Leaving {
            member: member.to_owned(),
            at,
        };
        let by = (at.into(), self.board.times().seat);
        let lasts = is_exchanged && leaving.lasts(&roster, (&names, group), by);
        Ok(lasts.then_some(leaving))
    }

    /// Whether the chat of `member`, who has a seat since `since`, came to its conversation after that; told once of each.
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
    /// the conversation, as `runs` tells, that was begun for its review, or where its chat goes there for it.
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
        if goes_there
            && let Some(row) = self.rows.row_ahead(member).map_err(NotTaken::Unread)?
        {
            return Err(NotTaken::RowAhead(row));
        }
        let turn = self.board.turn();
        let change = change.map(|change| self.board.listed(change));
        if let Some(change) = &change
            && let Some((text, reads, since, (act, has))) =
                self.board.own(change, member, |seat| {
                    let again = seat.last.as_deref() == Some(member);
                    let has = HasSeat {
                        wrote: seat.wrote.contains(member),
                        took: seat.took().max(self.sends.clock.now().into()),
                    };
                    let reads = seat.words.reads(again);
                    (
                        seat.text.clone(),
                        reads,
                        seat.since,
                        (seat.act.clone(), has),
                    )
                })
        {
            let (action, moves) = self.goes_on(member, change, (act, has), goes_there);
            if moves {
                self.board
                    .own(change, member, |seat| seat.again = Some(has.took));
                // A pass writes it down, for a daemon that starts anew.
                self.news.all();
            }
            // The time for a review counts once it is read, not for the way there.
            let arrives = !moves && goes_there && self.arrived(member, since);
            if !moves && !arrives && self.board.longer(change, member) == Some(false) {
                return Err(NotTaken::Longer(change.clone()));
            }
            return Ok(Taken {
                change: change.clone(),
                said: match arrives {
                    true => text,
                    false => format!("{change} stays yours."),
                },
                reads,
                action,
                moves,
            });
        }
        self.opens_left();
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
        let asked = self.board.oldest(member, named, &waiting, |change, seat| {
            let again = seat.last.as_deref() == Some(member);
            let words = &seat.words;
            let reads = words.reads(again);
            let ask = (words.ask(again), words.acts.clone());
            (
                change.clone(),
                (ask, reads, (seat.act.clone(), seat.wrote.contains(member))),
            )
        });
        let Some((taken, ((text, acts), reads, (act, wrote)))) = asked else {
            let Some(change) = change else {
                return Err(NotTaken::Nothing);
            };
            let open = |followed: &Followed| !followed.seats.is_empty();
            let Some(followed) = self.board.seats(&change).filter(open) else {
                let next = change.pull_request().and_then(|pr| self.movers.mover(pr));
                return Err(NotTaken::NoSeat { change, next });
            };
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
        let action = self.action(member, act.clone());
        // Who leads work runs no review, so its ask lies with the member.
        let reach = self.sends.staff.reach().map_err(NoticeError::from)?;
        let review = action
            .as_ref()
            .filter(|_| !reach.directory.leads_work(member));
        let ask = self.sends.ask_read(member, review, &text, &acts)?;
        // The next pass of the duty reads the time off the ask too.
        let asked = |mailroom: &Mailroom| {
            let called = mailroom.called(member, review, &[&text])?;
            (called.id == ask).then_some(called.at)
        };
        let since = self.sends.room.read(asked);
        let since = since.unwrap_or_else(|| self.sends.clock.now().into());
        self.board.oldest(member, named, &waiting, |_, seat| {
            seat.to = Some(member.to_owned());
            seat.name = Some(name.to_owned());
            seat.since = since;
            seat.again = None;
            seat.text = text.clone();
            seat.left.remove(member);
            seat.leaving = None;
        });
        let has = HasSeat { wrote, took: since };
        let (action, moves) = self.goes_on(member, &taken, (act, has), goes_there);
        drop(turn);
        self.sends.room.moved(Part::Seats);
        Ok(Taken {
            change: taken,
            said: text,
            reads,
            action,
            moves,
        })
    }

    /// Opens the seat of `change` that `member` has to its role again, without the ask of it: at once, or as the conversation of
    /// the review has left their chat.
    fn leave(&self, member: &str, change: ChangeName) -> Result<String, NotLeft> {
        let turn = self.board.turn();
        let change = self.board.listed(change);
        let held = self.board.own(&change, member, |seat| {
            let readers = seat.readers.clone();
            (seat.alone, seat.text.clone(), readers, seat.group.clone())
        });
        let Some((alone, text, readers, group)) = held else {
            return Err(NotLeft::NoSeat(change));
        };
        // An ask that its member had not begun may have moved on since the last pass, and the seat with it.
        let moved = |mailroom: &Mailroom| {
            let mut others = readers.iter().filter(|reader| *reader != member);
            others.any(|reader| mailroom.inbox(reader).told(&[&text]).is_some())
        };
        if self.sends.room.read(moved) {
            return Err(NotLeft::NoSeat(change));
        }
        if alone {
            return Err(NotLeft::Alone(change));
        }
        self.sends.take_back(&text)?;
        let now = self.sends.clock.now().into();
        let leaving = self.leaving(member, (&change, &group), now);
        let leaving = leaving.unwrap_or_else(|error| {
            tracing::warn!(%error, member, "whether a chat runs the review that it gives back is not known");
            None
        });
        let waits = leaving.is_some();
        self.board.own(&change, member, |seat| {
            seat.leaving = leaving;
            seat.to = None;
            seat.name = None;
            seat.since = now;
            seat.text.clear();
            seat.longer = false;
            seat.again = None;
            seat.heard.insert(member.to_owned());
            seat.left.insert(member.to_owned());
        });
        drop(turn);
        self.sends.room.moved(Part::Seats);
        // The role hears of it by a pass.
        self.news.all();
        Ok(match waits {
            true => format!(
                "{change} opens to its role again once your turn is over: whoever takes it goes on in this conversation."
            ),
            false => format!("{change} is open to its role again."),
        })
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
        let turn = self.board.turn();
        self.opens_left();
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
