//! `msg.handover`, `msg.sized`, `msg.unwoken`, `msg.uncalled`, `msg.limited`, `msg.unheard` and `msg.unpublished`: the ringer's and the publisher's
//! notices from `co-watch`. Each ask names facts the
//! daemon checks, and the daemon writes the text, so a caller posts nothing of its own as `co-watch`. Beside them, the
//! watcher's own messages, which the daemon's timed duties send in its process (messages.py's `from_watcher`).

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    fmt,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
};

use co_core::{
    At,
    Clock,
    Compaction,
    CompanyRoles,
    CompanySession,
    DEVELOPER,
    MANAGER,
    Minute,
    Refusal,
    Refuses,
    TEAM_LEAD,
    WATCHER,
    Whole as _,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_store::{
    action::{
        Action,
        NamedAction,
    },
    called::called,
    publish::{
        LATE,
        Logs,
        Stall,
    },
    settings::Settings,
    store::{
        ReadStore,
        StoreError,
        Unpublished,
    },
};
use jiff::Timestamp;
use serde_json::value::RawValue;
use thiserror::Error;

use crate::{
    envelope::{
        HandedOver,
        HandoverAsk,
        HandoverRoute,
        LimitedAsk,
        LimitedRoute,
        MergeAsk,
        Recipient,
        SentTo,
        SizedAsk,
        SizedRoute,
        UncalledAsk,
        UncalledRoute,
        UnheardAsk,
        UnheardRoute,
        UnpublishedAsk,
        UnpublishedRoute,
        Unstarted,
        UnwokenAsk,
        UnwokenRoute,
        WOKEN_LIMIT,
    },
    members::{
        Reach,
        Staff,
        Standing,
    },
    messages::{
        WatcherNotice,
        mailroom::{
            Mailroom,
            MailroomError,
        },
        record::{
            MergeLine,
            MessageId,
            Read,
            Record,
            Sent,
            Wake,
            What,
        },
        room::Room,
    },
    msg::acted::{
        AskedAct,
        Named,
    },
    send::Dispatched,
};
use co_store::roster::Directory;

/// The ringer's notices over the daemon's mailroom, served to any peer of the daemon's socket: the ringer runs as no
/// member.
#[derive(Clone)]
pub struct WakeNotices {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are: whom a notice may name and the managers.
    pub staff: Arc<dyn Staff>,
    /// The daemon's clock, which a wake's start is read against.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// The task store, whose unpublished commits the publisher's notice names.
    pub store: Arc<ReadStore>,
    /// The logs the publishers' output goes to, which a failing publish's notice names.
    pub publish_logs: Logs,
    /// Each stall told, by the oldest unpublished commit's time: a backlog's stall is told once.
    pub told: Arc<Mutex<HashSet<(Stall, Timestamp)>>>,
}

/// Why a notice was not posted.
#[derive(Debug, Error)]
pub enum NoticeError {
    /// The member named is no member of a task or the staff.
    #[error("{0} is no member of a task or the staff")]
    NoMember(CompanySession),
    /// The wake's start lies ahead of now.
    #[error("the wake's start, {since}, lies ahead of now, {now}")]
    Ahead {
        /// The start asked.
        since: At,
        /// The daemon's now.
        now: At,
    },
    /// The wake's start lies before any message named the member: nothing older is the member's to hand over.
    #[error("the wake's start, {since}, lies before any message to or from {member}")]
    Before {
        /// The start asked.
        since: At,
        /// The member asked.
        member: CompanySession,
    },
    /// It is for a worker, and the daemon has not read yet who works on what.
    #[error("it is not known yet who works on what")]
    Unplaced,
    /// The ask names no message the wake was woken for.
    #[error("a hand-over names the messages its wake was woken for, and this names none")]
    NoWoken,
    /// The ask names more messages than one hand-over does.
    #[error("{0} messages are more than the {WOKEN_LIMIT} one hand-over names")]
    TooMany(usize),
    /// The ask names a message twice.
    #[error("{0} is named twice")]
    Twice(MessageId),
    /// The ask names a message the member was never sent.
    #[error("{id} is no message to {member}")]
    NotTo {
        /// The message named.
        id: MessageId,
        /// The member asked.
        member: CompanySession,
    },
    /// Origin's branch has every commit of the store.
    #[error("the task store is published: there is nothing to tell")]
    Published,
    /// The oldest unpublished commit waited no longer than a failing publish is told after.
    #[error("{waiting}: a failing publish is told once its oldest commit waited {} s", LATE.as_secs())]
    NotLate {
        /// What origin's branch lacks.
        waiting: Unpublished,
    },
    /// This stall of this backlog was told already.
    #[error("{waiting}: the {}s were told of this already", called(MANAGER))]
    Told {
        /// What origin's branch lacks.
        waiting: Unpublished,
    },
    /// The store did not read.
    #[error("the task store did not read: {0}")]
    Store(#[from] StoreError),
    /// The context is no more than a compacted wake reads.
    #[error("{tokens} tokens is no large context: the notice is for more than {limit}")]
    Small {
        /// The tokens asked.
        tokens: u64,
        /// The context the conversation is compacted at.
        limit: u64,
    },
    /// The staff could not be read, or names no manager.
    #[error(transparent)]
    Staff(#[from] Refusal),
    /// The notice could not be logged.
    #[error("the notice did not log: {0}")]
    Log(#[from] MailroomError),
}

impl Refuses for NoticeError {}

impl WakeNotices {
    /// Tells `ask.member` that its wake for `ask.woken`, started at `ask.since`, has ended, and which messages it sent
    /// since: the woken messages are checked and the sent ones read from the fold under one read; the notice is
    /// written outside the lock and logged under a write.
    pub fn handover(&self, ask: HandoverAsk) -> Result<HandedOver, NoticeError> {
        let now: At = self.clock.now().into();
        if ask.since > now {
            return Err(NoticeError::Ahead {
                since: ask.since,
                now,
            });
        }
        WakeNotices::bounded(&ask.woken)?;
        let reach = self.member(&ask.member)?;
        let member = ask.member.as_str();
        let sent = self.room.read(|mailroom| {
            let traffic = mailroom.traffic();
            if let Some(&id) = ask.woken.iter().find(|&&id| !mailroom.reached(member, id))
            {
                return Err(NoticeError::NotTo {
                    id,
                    member: ask.member.clone(),
                });
            }
            if !traffic.known_by(member, ask.since) {
                return Err(NoticeError::Before {
                    since: ask.since,
                    member: ask.member.clone(),
                });
            }
            Ok(traffic.sent_since(member, ask.since))
        })?;
        let text = Handover {
            woken: &ask.woken,
            sent: &sent,
        }
        .to_string();
        // The restarted session is waiting on it: what it missed is its next step.
        let notice = self.post(
            &reach,
            WatcherNotice::to_member(member, text, now, Wake::Now),
        )?;
        Ok(HandedOver { notice, sent })
    }

    /// Refuses a woken list that is empty, longer than [`WOKEN_LIMIT`], or names a message twice.
    fn bounded(woken: &[MessageId]) -> Result<(), NoticeError> {
        if woken.is_empty() {
            return Err(NoticeError::NoWoken);
        }
        if woken.len() > WOKEN_LIMIT {
            return Err(NoticeError::TooMany(woken.len()));
        }
        let mut seen = HashSet::with_capacity(woken.len());
        match woken.iter().find(|&&id| !seen.insert(id)) {
            Some(&id) => Err(NoticeError::Twice(id)),
            None => Ok(()),
        }
    }

    /// Tells the managers that `ask.member`'s wake read `ask.tokens` of context in its last call.
    pub fn sized(&self, ask: SizedAsk) -> Result<SentTo, NoticeError> {
        if ask.tokens <= ask.limit {
            return Err(NoticeError::Small {
                tokens: ask.tokens,
                limit: ask.limit,
            });
        }
        let now: At = self.clock.now().into();
        let reach = self.member(&ask.member)?;
        let text = Large {
            name: reach.directory.label(ask.member.as_str()),
            member: &ask.member,
            tokens: ask.tokens,
            limit: ask.limit,
        }
        .to_string();
        let notice = WatcherNotice::to_managers(&reach.directory, text, now, Wake::Ride)?;
        self.post(&reach, notice)
    }

    /// Tells the team leads, or the managers of a company without one, that `ask.member`'s wake failed.
    pub fn unwoken(&self, ask: UnwokenAsk) -> Result<SentTo, NoticeError> {
        let now: At = self.clock.now().into();
        let reach = self.member(&ask.member)?;
        let text = Unwoken {
            name: reach.directory.label(ask.member.as_str()),
            member: &ask.member,
        }
        .to_string();
        let notice = WatcherNotice::to_leads(&reach.directory, text, now, Wake::Now)?;
        self.post(&reach, notice)
    }

    /// Tells the managers that no call started `ask.member`'s chat.
    pub fn uncalled(&self, ask: UncalledAsk) -> Result<SentTo, NoticeError> {
        let now: At = self.clock.now().into();
        let reach = self.member(&ask.member)?;
        let text = Uncalled {
            name: reach.directory.label(ask.member.as_str()),
            ask: &ask,
        }
        .to_string();
        let notice = WatcherNotice::to_managers(&reach.directory, text, now, Wake::Now)?;
        self.post(&reach, notice)
    }

    /// Tells `ask.member`, whose last turn its plan's limit ended, to go on.
    pub fn limited(&self, ask: LimitedAsk) -> Result<SentTo, NoticeError> {
        let now: At = self.clock.now().into();
        let reach = self.member(&ask.member)?;
        let member = ask.member.as_str();
        self.post(
            &reach,
            WatcherNotice::to_member(member, LIMITED.to_owned(), now, Wake::Now),
        )
    }

    /// Tells the sender of each message in `ask.ids` that `ask.member` still has not read, one notice a sender. A
    /// sender that is no member now, as the watcher itself, is told nothing.
    pub fn unheard(&self, ask: UnheardAsk) -> Result<Vec<SentTo>, NoticeError> {
        let now: At = self.clock.now().into();
        let reach = self.member(&ask.member)?;
        let member = ask.member.as_str();
        let asked: HashSet<MessageId> = ask.ids.into_iter().collect();
        let mut waiting: BTreeMap<String, (Sent, Vec<MessageId>)> = BTreeMap::new();
        self.room.read(|mailroom| {
            for sent in mailroom
                .inbox(member)
                .unread()
                .filter(|sent| asked.contains(&sent.id))
            {
                waiting
                    .entry(sent.sender.clone())
                    .or_insert_with(|| (sent.clone(), Vec::new()))
                    .1
                    .push(sent.id);
            }
        });
        waiting
            .into_iter()
            .filter(|(sender, _)| reach.directory.names.contains_key(sender))
            .map(|(sender, (first, ids))| {
                let text = Unheard {
                    name: reach.directory.label(member),
                    ids: &ids,
                }
                .to_string();
                let notice = WatcherNotice::to_member(&sender, text, now, Wake::Now);
                let placed = |mailroom: &Mailroom| mailroom.of_asked(notice, &first);
                self.post(&reach, self.room.read(placed))
            })
            .collect()
    }

    /// Tells the managers that the task store is not published, as `ask.stall` says, once per stall of one backlog.
    pub fn unpublished(&self, ask: UnpublishedAsk) -> Result<SentTo, NoticeError> {
        let now: At = self.clock.now().into();
        let waiting = self.store.unpublished()?.ok_or(NoticeError::Published)?;
        if ask.stall == Stall::Failing && waiting.age(Timestamp::from(now)) <= LATE {
            return Err(NoticeError::NotLate { waiting });
        }
        let reach = self.staff.reach()?;
        let text = Stalled {
            stall: ask.stall,
            waiting,
            logs: &self.publish_logs,
        }
        .to_string();
        let notice = WatcherNotice::to_managers(&reach.directory, text, now, Wake::Now)?;
        let key = (ask.stall, waiting.since);
        if !self.told().insert(key) {
            return Err(NoticeError::Told { waiting });
        }
        let posted = self.post(&reach, notice);
        if posted.is_err() {
            self.told().remove(&key);
        }
        posted
    }

    fn told(&self) -> MutexGuard<'_, HashSet<(Stall, Timestamp)>> {
        self.told.lock().whole()
    }

    /// The staff now, refused unless it names `member`.
    fn member(&self, member: &CompanySession) -> Result<Reach, NoticeError> {
        let reach = self.staff.reach()?;
        if !reach.directory.names.contains_key(member.as_str()) {
            return Err(NoticeError::NoMember(member.clone()));
        }
        Ok(reach)
    }

    /// Logs `notice` from `co-watch` in the daemon's mailroom.
    fn post(&self, reach: &Reach, notice: WatcherNotice) -> Result<SentTo, NoticeError> {
        notice.post(&self.room, &reach.directory)
    }
}

impl Handler for WakeNotices {
    fn routes(&self) -> &'static [&'static str] {
        &[
            HandoverRoute::NAME,
            SizedRoute::NAME,
            UnwokenRoute::NAME,
            UncalledRoute::NAME,
            LimitedRoute::NAME,
            UnheardRoute::NAME,
            UnpublishedRoute::NAME,
        ]
    }

    fn handle(&self, _: &Caller, route: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        match route {
            HandoverRoute::NAME => HandoverRoute::reply(ask, |ask| self.handover(ask)),
            SizedRoute::NAME => SizedRoute::reply(ask, |ask| self.sized(ask)),
            UnwokenRoute::NAME => UnwokenRoute::reply(ask, |ask| self.unwoken(ask)),
            UncalledRoute::NAME => UncalledRoute::reply(ask, |ask| self.uncalled(ask)),
            LimitedRoute::NAME => LimitedRoute::reply(ask, |ask| self.limited(ask)),
            UnheardRoute::NAME => UnheardRoute::reply(ask, |ask| self.unheard(ask)),
            UnpublishedRoute::NAME => {
                UnpublishedRoute::reply(ask, |ask| self.unpublished(ask))
            }
            other => Reply::Refused(format!("no route {other}")),
        }
    }
}

/// The watcher's own messages to an address, which its timed duties send: the address resolves as `co msg send`
/// resolves it, so a role with standing members reaches one free member and `manager` every manager. When every
/// recipient is off it goes to the managers.
#[derive(Clone)]
pub struct WatcherSends {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are: whom an address reaches.
    pub staff: Arc<dyn Staff>,
    /// The time each message is logged at.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// What the members never take: a message to a role passes over one it keeps.
    pub settings: Settings,
}

/// What a word of the watcher's to one member is about, which says where it lies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum About {
    /// The piece that these name, or the lead of its task where they tell no single one. Where they are none, the member itself
    /// if a message may go to it by name, else a lead.
    Named(BTreeSet<Named>),
    /// The same, for a word whose reader has little time: the lead of the task hears it while nobody reads at the piece.
    Soon(BTreeSet<Named>),
    /// The member's chat itself, whatever it works on.
    Chat,
    /// This action, where it waits for whoever works on it, though the member's chat has left it; the lead of its task once
    /// nobody reads there any more.
    Action(Action),
    /// A call to this action: it lies there where the member's chat runs it or is on its way to it. Else it rings the member's
    /// chat, which may take it, under the action's name.
    Call(Action),
}

impl Default for About {
    /// No piece: the member itself.
    fn default() -> About {
        About::Named(BTreeSet::new())
    }
}

/// Where a word about a piece goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoesTo {
    /// It lies at this action.
    Action(Action),
    /// It goes to this address: the lead of the task, or the member where that leads work itself.
    Address(String),
}

impl About {
    /// Where a word about this goes that is for `member`, or for whoever works on the action of that key, and that `acts` answer. Asked with no lock of the room held: it reads
    /// the tasks. While it is not known yet who works on what, it goes to the member.
    fn goes_to(
        &self,
        sends: &WatcherSends,
        member: &str,
        acts: &[AskedAct],
    ) -> Result<GoesTo, Refusal> {
        let (room, staff) = (&*sends.room, &*sends.staff);
        // Who read a notice at an action is told of what became of it there.
        if let Ok(action) = member.parse::<Action>() {
            return match room.read(|mailroom| mailroom.goes_on(&action)) {
                true => Ok(GoesTo::Action(action)),
                false => About::lead_of(sends, [action]),
            };
        }
        let own = || GoesTo::Address(member.to_owned());
        let on = match self {
            About::Named(on) if on.is_empty() => return Ok(own()),
            About::Named(on) => on,
            About::Soon(on) => {
                let named = About::Named(on.clone());
                return match named.goes_to(sends, member, acts)? {
                    GoesTo::Action(piece)
                        if !room.read(|mailroom| mailroom.is_read(&piece)) =>
                    {
                        About::lead_of(sends, [piece])
                    }
                    to => Ok(to),
                };
            }
            About::Chat => return Ok(own()),
            About::Action(action) => {
                if room
                    .read(|mailroom| mailroom.knows_runners() && mailroom.goes_on(action))
                {
                    return Ok(GoesTo::Action(action.clone()));
                }
                if About::stays_with(room, staff, member)? {
                    return Ok(own());
                }
                return About::lead_of(sends, [action.clone()]);
            }
            About::Call(_) => return Ok(own()),
        };
        // A review waits for its reader though the chat of that runs something else.
        let piece = room.read(|mailroom| {
            let piece = mailroom.piece_on(member, on, acts);
            piece.or_else(|| mailroom.seat_on(member, on).cloned())
        });
        if let Some(piece) = piece {
            return Ok(GoesTo::Action(piece));
        }
        if About::stays_with(room, staff, member)? {
            return Ok(own());
        }
        // Its author's work is no place for an ask that a verdict answers.
        let judges = acts.iter().any(|act| matches!(act, AskedAct::Verdict(_)));
        let mut works = BTreeSet::new();
        let mut asked = Vec::new();
        for named in on {
            match named {
                Named::Row(row) => {
                    works.extend(staff.key(NamedAction::Row(row.clone()))?);
                    asked.push(Action::work(DEVELOPER, row.clone()));
                }
                Named::Request(change) => {
                    works.extend(room.read(|mailroom| mailroom.work_of(change).cloned()));
                    asked.push(Action::review(DEVELOPER, change.clone()));
                }
            }
        }
        let mut works = works.into_iter();
        if !judges
            && let (Some(only), None) = (works.next(), works.next())
            && staff.told(&only, &sends.settings.now())?.standing == Standing::Open
        {
            return Ok(GoesTo::Action(only));
        }
        About::lead_of(sends, asked)
    }

    /// Whether a word that lies at no piece stays with `member`: one that leads work is written to by name, and nobody else
    /// is found while it is not known who works on what.
    fn stays_with(room: &Room, staff: &dyn Staff, member: &str) -> Result<bool, Refusal> {
        Ok(!room.read(Mailroom::knows_runners)
            || staff.reach()?.directory.leads_work(member))
    }

    /// The lead of the first task that `actions` are of; a free lead where that has none.
    fn lead_of(
        sends: &WatcherSends,
        actions: impl IntoIterator<Item = Action>,
    ) -> Result<GoesTo, Refusal> {
        let set = sends.settings.now();
        for action in actions {
            if let Some(lead) = sends.staff.told(&action, &set)?.lead {
                return Ok(GoesTo::Address(lead));
            }
        }
        Ok(GoesTo::Address(TEAM_LEAD.to_owned()))
    }
}

/// Where a message of the watcher's to one member lies.
#[derive(Clone, Copy, Debug)]
enum Place<'a> {
    /// At this action, which it calls to, where the member reads there; else with the member, under the action's name.
    Call(&'a Action),
    /// At the piece that the message itself names, for whoever works on it; with the member where it names none.
    Said,
    /// At the action, for whoever works on it.
    At(&'a Action),
    /// With the member.
    Member,
}

impl Place<'_> {
    /// The action at which `sent` to `to` lies; none for one that lies with its members.
    fn of(self, mailroom: &Mailroom, to: &[String], sent: &Sent) -> Option<Action> {
        match (self, to) {
            (Place::Call(action), [member]) => {
                mailroom.is_read_by(action, member).then(|| action.clone())
            }
            (Place::Said, [member]) => mailroom.piece_of(member, sent),
            (Place::At(action), _) => mailroom.knows_runners().then(|| action.clone()),
            _ => None,
        }
    }

    /// The address of a word that lies with its members, which `address` reaches: of a call the action that it calls to.
    fn named(self, address: String) -> String {
        match self {
            Place::Call(action) => action.to_string(),
            _ => address,
        }
    }
}

impl WatcherSends {
    /// Whether the company has no member yet, on the staff or in a task: no address reaches anybody.
    pub fn nobody(&self) -> Result<bool, NoticeError> {
        Ok(self.staff.reach()?.directory.roles.is_empty())
    }

    /// Logs `text` to `address` from the watcher, a notice when `notice` and otherwise a message that waits on an
    /// answer, reaching its recipients as `wake` says, and answers its id.
    pub fn send(
        &self,
        address: &str,
        text: &str,
        notice: bool,
        wake: Wake,
    ) -> Result<MessageId, NoticeError> {
        let on = About::Named(Named::in_text(text));
        self.tell((address, &on, &[]), text, wake, |sent| Sent {
            notice,
            ..sent
        })
    }

    /// [`WatcherSends::send`], an ask that stays in its recipient's queue until they answer it or the watcher takes it
    /// back. `acts` are the writes of its reader's that the watcher waits for.
    pub fn ask(
        &self,
        address: &str,
        text: &str,
        acts: &[AskedAct],
        wake: Wake,
    ) -> Result<MessageId, NoticeError> {
        self.log((address, Place::Said), text, wake, |sent| {
            let ask = Sent {
                notice: false,
                asks_back: true,
                acts: acts.to_vec(),
                ..sent
            };
            (ask, None)
        })
    }

    /// [`WatcherSends::ask`] of the one session `member`, which reads `text` in the answer of its own command: it owes the
    /// act, and no message of it is still to come. It lies at `action`, which the member just took, where there is one.
    pub fn ask_read(
        &self,
        member: &str,
        action: Option<&Action>,
        text: &str,
        acts: &[AskedAct],
    ) -> Result<MessageId, NoticeError> {
        let place = action.map_or(Place::Member, Place::At);
        self.log((member, place), text, Wake::Ride, |sent| {
            let read = Read {
                id: sent.id,
                reader: member.to_owned(),
                at: sent.at,
            };
            let ask = Sent {
                notice: false,
                asks_back: true,
                acts: acts.to_vec(),
                ..sent
            };
            (ask, Some(Record::Read(read)))
        })
    }

    /// Logs what `shaped` makes of the watcher's notice `text` to `address`, reaching its recipients as `wake` says, and
    /// answers its id. It goes where [`WatcherSends::goes_to`] says of `on`, and `acts` answer it.
    pub fn tell(
        &self,
        (address, on, acts): (&str, &About, &[AskedAct]),
        text: &str,
        wake: Wake,
        shaped: impl Fn(Sent) -> Sent,
    ) -> Result<MessageId, NoticeError> {
        let shaped = |sent: Sent| {
            let sent = Sent {
                acts: acts.to_vec(),
                ..sent
            };
            (shaped(sent), None)
        };
        if let About::Call(action) = on {
            return self.log((address, Place::Call(action)), text, wake, shaped);
        }
        match &self.goes_to(address, on, acts)? {
            GoesTo::Action(action) => {
                // An action's key is no address of anybody: a lead hears it while nobody is known to read there.
                let address = match Action::is_named(address) {
                    true => TEAM_LEAD,
                    false => address,
                };
                self.log((address, Place::At(action)), text, wake, shaped)
            }
            GoesTo::Address(address) => {
                self.log((address, Place::Member), text, wake, shaped)
            }
        }
    }

    /// Where a word for `address` about what `on` tells goes, which `acts` answer: for a single reader where [`About::goes_to`]
    /// says. One that is for a worker and names no piece goes to a lead, and none goes out while it is not known who works on what.
    pub fn goes_to(
        &self,
        address: &str,
        on: &About,
        acts: &[AskedAct],
    ) -> Result<GoesTo, NoticeError> {
        let to = match Action::is_named(address) {
            true => Ok(vec![address.to_owned()]),
            false => self.staff.reach()?.directory.resolve(address),
        };
        let is_bare = matches!(on, About::Named(on) | About::Soon(on) if on.is_empty());
        let to_worker = match (&to, on) {
            (_, About::Chat) => false,
            (Ok(to), _) => self.reaches_worker(to)?,
            (Err(_), _) => false,
        };
        if to_worker && !self.room.read(Mailroom::knows_runners) {
            return Err(NoticeError::Unplaced);
        }
        Ok(match to.as_deref() {
            _ if to_worker && is_bare => {
                tracing::info!(%address, "co-watch: a word that names no piece of work goes to a lead");
                GoesTo::Address(TEAM_LEAD.to_owned())
            }
            Ok([action]) if Action::is_named(action) => on.goes_to(self, action, acts)?,
            Ok([member]) if *on != About::default() => on.goes_to(self, member, acts)?,
            _ => GoesTo::Address(address.to_owned()),
        })
    }

    /// Whether a word for a worker can't go out yet: there is one, and it is not known who works on what.
    pub fn waits_for_runners(&self) -> Result<bool, NoticeError> {
        Ok(!self.room.read(Mailroom::knows_runners)
            && !self.staff.exchanged(&self.settings.now())?.is_empty())
    }

    /// Whether one of `to` is a worker whose chat changes its conversation: a word by its name is read at whatever that runs then.
    fn reaches_worker(&self, to: &[String]) -> Result<bool, NoticeError> {
        let directory = self.staff.reach()?.directory;
        let mut workers = to
            .iter()
            .filter(|member| !Action::is_named(member) && !directory.leads_work(member))
            .peekable();
        if workers.peek().is_none() {
            return Ok(false);
        }
        let exchanged = self.staff.exchanged(&self.settings.now())?;
        Ok(workers.any(|member| exchanged.contains(member)))
    }

    /// Logs the watcher's own merge line `merge`, which `text` tells a team lead of as a notice. One that stands on the
    /// same head already is written no second time.
    pub fn merge_line(&self, merge: &MergeAsk, text: &str) -> Result<(), NoticeError> {
        let stands = |mailroom: &Mailroom| {
            let mut lines = mailroom.last_merge_lines(&merge.pr);
            lines.any(|line| line.by == WATCHER && line.sha == merge.sha)
        };
        if self.room.read(stands) {
            return Ok(());
        }
        let line = |sent: Sent| {
            let MergeAsk {
                pr,
                sha,
                tested_on,
                unnamed,
                by_itself,
            } = merge.clone();
            let line = Record::MergeLine(MergeLine {
                id: sent.id,
                by: sent.sender.clone(),
                pr,
                sha,
                tested_on: Some(tested_on),
                unnamed,
                by_itself,
                what: What::said(&sent.text),
            });
            (sent, Some(line))
        };
        // A manager who has not read a text yet is not sent the same again, and the line would go with it.
        let text = format!("{text}\nIts head: {}", merge.sha);
        self.log((TEAM_LEAD, Place::Member), &text, Wake::Ride, line)
            .map(drop)
    }

    /// Logs what `shaped` makes of the watcher's notice, with the record that goes with it. The staff is read before the
    /// mailroom's lock; under it, only the choice of recipient and the append run.
    fn log(
        &self,
        (address, place): (&str, Place<'_>),
        text: &str,
        wake: Wake,
        shaped: impl Fn(Sent) -> (Sent, Option<Record>),
    ) -> Result<MessageId, NoticeError> {
        let at: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        // A duty names a role of co's own, which the company may lack or nobody may have today: the managers hear it, once
        // where the duty tells them the same by their own role.
        let (address, to) = match reach.directory.resolve(address) {
            Err(_) if CompanyRoles::known(address) => {
                let managers = reach.directory.resolve(MANAGER)?;
                let told = |mailroom: &Mailroom| {
                    let ids = managers.iter().map(|manager| {
                        let mut unread = mailroom.inbox(manager).unread();
                        unread
                            .find(|sent| sent.sender == WATCHER && sent.text == text)
                            .map(|sent| sent.id)
                    });
                    ids.collect::<Option<Vec<_>>>()?.into_iter().max()
                };
                if let Some(id) = self.room.read(told) {
                    return Ok(id);
                }
                (MANAGER, managers)
            }
            to => (address, to?),
        };
        let set = self.settings.now();
        // By its name a notice waits for who rests; by a role that rests whole it would reach nobody.
        let rests = |to: &[String]| {
            reach.directory.is_role(address)
                && !to.is_empty()
                && to
                    .iter()
                    .all(|member| reach.directory.resting(member).is_some())
        };
        let (address, to) = match reach.but_off(to, &set.limits) {
            Ok(to) if !rests(&to) => (address, to),
            _ => (MANAGER, reach.directory.resolve(MANAGER)?),
        };
        let staged = |mailroom: &Mailroom| {
            let notice = WatcherNotice {
                address: address.to_owned(),
                to: Vec::new(),
                text: text.to_owned(),
                at,
                wake,
            };
            let (draft, more) = shaped(notice.sent(mailroom.next_id()));
            let sent = match place.of(mailroom, &to, &draft) {
                Some(action) => draft.at_piece(&action),
                None => {
                    let Dispatched { to, .. } =
                        reach.recipients(&draft, to.clone(), mailroom, &set.limits)?;
                    Sent {
                        to,
                        address: place.named(draft.address),
                        ..draft
                    }
                }
            };
            let records = [Record::Sent(sent.clone())]
                .into_iter()
                .chain(more)
                .collect();
            Ok::<_, NoticeError>((records, sent.id))
        };
        self.room
            .append(staged, |_, id| id)
            .map_err(|e| e.or(NoticeError::from))
    }
}

impl WatcherNotice {
    /// Logs it in `room`'s mailroom, and says who got it by `directory`'s names. A watcher's notice prompts its
    /// recipients, so the ringer rings or wakes each as for any message due, and a recipient's parked wait counts as
    /// rung. One at a piece of work waits there for whoever works on that.
    pub(crate) fn post(
        self,
        room: &Room,
        directory: &Directory,
    ) -> Result<SentTo, NoticeError> {
        let sessions: Vec<CompanySession> = self
            .to
            .iter()
            .filter(|to| !Action::is_named(to))
            .map(|member| {
                member.parse().map_err(|e| {
                    Refusal::new(format!("recipient {member} has no session id: {e}"))
                })
            })
            .collect::<Result<_, Refusal>>()?;
        room.append(
            |mailroom| {
                let sent = self.sent(mailroom.next_id());
                Ok::<_, NoticeError>((vec![Record::Sent(sent.clone())], sent))
            },
            |_, sent| {
                let to = sessions
                    .into_iter()
                    .map(|session| Recipient {
                        name: directory.name_of(&session),
                        rang: sent.prompts() && room.parked(session.as_str()),
                        due: None,
                        session,
                        deaf: None,
                    })
                    .collect();
                SentTo {
                    action: sent.action(),
                    id: sent.id,
                    to,
                    unopened: Vec::new(),
                    passed_over: Vec::new(),
                    draft: None,
                    question: None,
                    line: None,
                }
            },
        )
        .map_err(|e| e.or(NoticeError::from))
    }
}

/// What the member's session is told once a wake that ran beside it has ended.
struct Handover<'a> {
    woken: &'a [MessageId],
    sent: &'a [MessageId],
}

impl fmt::Display for Handover<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "A headless wake of this session ran beside you for {}",
            Ids(self.woken)
        )?;
        write!(f, " and has ended. Its work is not in your conversation: ")?;
        if self.sent.is_empty() {
            write!(f, "it sent no message")?;
        } else {
            write!(
                f,
                "it sent {} (`co msg inbox --all | tail -60`)",
                Ids(self.sent)
            )?;
        }
        write!(
            f,
            ". Read your threads and branches before you redo or continue it."
        )
    }
}

/// What the managers are told of a wake that read more context than a compacted one does.
struct Large<'a> {
    name: &'a str,
    member: &'a CompanySession,
    tokens: u64,
    limit: u64,
}

impl fmt::Display for Large<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({})'s wake read {} tokens of context in its last call, past the {} it is compacted at, so claude did not \
             compact it, and each cold wake writes that history to the cache again. A claude release may have dropped \
             the variable {}.",
            self.name,
            self.member,
            Grouped(self.tokens),
            Grouped(self.limit),
            Compaction::VARIABLE,
        )
    }
}

/// What the team leads are told of a wake that failed.
struct Unwoken<'a> {
    name: &'a str,
    member: &'a CompanySession,
}

impl fmt::Display for Unwoken<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The wake of {} ({}) failed, so its messages wait. The ringer's log holds the reason, at `the wake failed`. \
             It is woken again every ten minutes. While wakes go on failing for that reason, no other is told.",
            self.name, self.member,
        )
    }
}

/// What the managers are told of a chat that no call started.
struct Uncalled<'a> {
    name: &'a str,
    ask: &'a UncalledAsk,
}

impl fmt::Display for Uncalled<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let UncalledAsk { member, since, why } = self.ask;
        write!(f, "The chat of {} ({member}) has no process", self.name)?;
        if let Some(since) = since {
            write!(f, " since {} UTC", Minute::from(*since))?;
        }
        match why {
            None => f.write_str(", and no call through another chat started it.")?,
            Some(Unstarted::Gone { opens }) => write!(
                f,
                ", and no call through another chat started it: it opens the conversation {opens}, of which no history lies \
                 on this machine."
            )?,
            Some(Unstarted::Elsewhere { opens, runs }) => write!(
                f,
                ", and nothing calls it: it opens the conversation {opens}, and its member goes on in {runs}."
            )?,
        }
        f.write_str(" Its messages wake it without a window until it runs again.")?;
        match why {
            None => {
                f.write_str(" Open it in the app: what it shows there is the reason.")
            }
            Some(_) => Ok(()),
        }
    }
}

/// What a member is told whose last turn its plan's usage limit ended, once the plan answers again.
const LIMITED: &str = "The plan's usage limit ended your last turn, and the plan answers again. Go on with what that turn \
                       left unfinished.";

/// What a sender is told of its messages to a member whose session was rung twice for them and sits idle.
struct Unheard<'a> {
    name: &'a str,
    ids: &'a [MessageId],
}

impl fmt::Display for Unheard<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} has not read {}: its session was rung twice and sits idle. Do not wait on it: ask its {:#} or \
             another member.",
            called(self.name),
            Ids(self.ids),
            called(TEAM_LEAD)
        )
    }
}

/// What the managers are told of a publish that stopped: publish.py's tells, the push's own words left in its log.
struct Stalled<'a> {
    stall: Stall,
    waiting: Unpublished,
    logs: &'a Logs,
}

impl fmt::Display for Stalled<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.stall {
            Stall::Refused => write!(
                f,
                "The tasks branch on origin has commits this store does not, so nothing is published: {}. Merge them \
                 by build/task-folder.md, \"A refused publish\".",
                self.waiting
            ),
            Stall::Failing => write!(
                f,
                "The task store is not published: {}. Its pushes fail; `co publish` logs why in {}.",
                self.waiting, self.logs
            ),
        }
    }
}

/// Ids joined by `, `.
struct Ids<'a>(&'a [MessageId]);

impl fmt::Display for Ids<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, id) in self.0.iter().enumerate() {
            if n > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{id}")?;
        }
        Ok(())
    }
}

/// A count with commas between groups of three digits.
struct Grouped(u64);

impl fmt::Display for Grouped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.0.to_string();
        for (n, digit) in digits.chars().enumerate() {
            if n > 0 && (digits.len() - n).is_multiple_of(3) {
                write!(f, ",")?;
            }
            write!(f, "{digit}")?;
        }
        Ok(())
    }
}
