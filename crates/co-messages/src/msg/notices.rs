//! The notices from `co-watch` that the ringer and the publisher have told. Beside them, the watcher's own messages, which
//! the daemon's timed duties send.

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
    StaffLimits,
    TEAM_LEAD,
    WATCHER,
    Whole as _,
    daemon::Serves,
};
use co_session::session::SessionId;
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
use thiserror::Error;

use crate::{
    envelope::{
        MergeAsk,
        Recipient,
        SentTo,
        UnpublishedAsk,
        UnpublishedRoute,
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

/// The most messages one hand-over names as its wake's.
pub const WOKEN_LIMIT: usize = 200;

/// A wake that ended while a session of its member ran beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedWake {
    /// The member whose wake ended.
    pub member: CompanySession,
    /// The messages that it was woken for.
    pub woken: Vec<MessageId>,
    /// When the wake's claude started.
    pub since: At,
}

/// What a member was told of its wake's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandedOver {
    /// The notice, and the member it reached.
    pub notice: SentTo,
    /// The messages the member sent since the wake's start, the wake's among them.
    pub sent: Vec<MessageId>,
}

/// A wake that read more in its last call than its conversation is compacted at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LargeWake {
    /// The member whose wake read it.
    pub member: CompanySession,
    /// The context its last call read, in tokens.
    pub tokens: u64,
    /// The context its conversation is compacted at.
    pub limit: u64,
}

/// Messages that a live session was rung twice for and sits idle on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnheardOf {
    /// The member that was rung.
    pub member: CompanySession,
    /// The messages it was rung for.
    pub ids: Vec<MessageId>,
}

/// A chat without a process that no call through another one started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UncalledChat {
    /// The member whose chat it is.
    pub member: CompanySession,
    /// Since when it has no process, as the ringer first found it; none where that is not known.
    pub since: Option<At>,
    /// Why, as far as the ringer sees it.
    pub why: Option<Unstarted>,
    /// The other members whose chats have no process and do not start for the same reason.
    pub beside: Vec<CompanySession>,
}

/// Why a member's chat does not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unstarted {
    /// The chat opens `opens`, of which no history lies on this machine.
    Gone {
        /// The conversation that the chat opens.
        opens: SessionId,
    },
    /// The chat opens `opens`, and its member goes on in `runs`: a call would start it in the one that the member left.
    Elsewhere {
        /// The conversation that the chat opens.
        opens: SessionId,
        /// The one that its member goes on in.
        runs: SessionId,
    },
    /// A call was lost through each chat that runs: the app hears none of them, as after it was away, or the chat itself does
    /// not start.
    Unheard {
        /// How many processes of chats run that pass a call on.
        processes: usize,
        /// The member in whose chat a person writes, so that the app hears it.
        write_in: CompanySession,
    },
    /// Nothing was called: chats run that do not say that they pass a call on, as each began before its mod could say so, and no
    /// other took it.
    Silent {
        /// How many processes of chats do not say it.
        processes: usize,
        /// The member in whose chat a person loads the mod anew.
        reload_in: CompanySession,
    },
}

/// Who is told what the ringer sees, each in a notice from `co-watch`.
pub trait TellsWakes: Send + Sync {
    /// Tells a member that its wake has ended, which messages it was woken for and which it sent since.
    fn handover(&self, ended: EndedWake) -> Result<HandedOver, NoticeError>;
    /// Tells the managers of a wake that grew too large.
    fn sized(&self, large: LargeWake) -> Result<SentTo, NoticeError>;
    /// Tells the team leads, or the managers of a company without one, that a wake of `member` failed.
    fn unwoken(&self, member: &CompanySession) -> Result<SentTo, NoticeError>;
    /// Tells the managers of a chat that no call started.
    fn uncalled(&self, chat: &UncalledChat) -> Result<SentTo, NoticeError>;
    /// Tells `member`, whose last turn its plan's limit ended, to go on: the plan answers again.
    fn limited(&self, member: &CompanySession) -> Result<SentTo, NoticeError>;
    /// Tells the sender of each message that the member still has not read, one notice a sender. A sender that is no member
    /// now, as the watcher itself, is told nothing.
    fn unheard(&self, unheard: UnheardOf) -> Result<Vec<SentTo>, NoticeError>;
}

/// The ringer's and the publisher's notices over the daemon's mailroom. The publisher runs as no member, so any peer of the
/// daemon's socket may have its one told.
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
    /// It is for a worker, and the daemon has not read yet who works on what.
    #[error("it is not known yet who works on what")]
    Unplaced,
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
    /// The staff could not be read, or names no manager.
    #[error(transparent)]
    Staff(#[from] Refusal),
    /// The notice could not be logged.
    #[error("the notice did not log: {0}")]
    Log(#[from] MailroomError),
}

impl Refuses for NoticeError {}

impl TellsWakes for WakeNotices {
    fn handover(&self, ended: EndedWake) -> Result<HandedOver, NoticeError> {
        let now: At = self.clock.now().into();
        let reach = self.member(&ended.member)?;
        let member = ended.member.as_str();
        let sent = self
            .room
            .read(|mailroom| mailroom.traffic().sent_since(member, ended.since));
        let text = Handover {
            woken: &ended.woken,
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

    fn sized(&self, large: LargeWake) -> Result<SentTo, NoticeError> {
        let now: At = self.clock.now().into();
        let reach = self.member(&large.member)?;
        let text = Large {
            name: reach.directory.label(large.member.as_str()),
            member: &large.member,
            tokens: large.tokens,
            limit: large.limit,
        }
        .to_string();
        let notice = WatcherNotice::to_managers(&reach.directory, text, now, Wake::Ride)?;
        self.post(&reach, notice)
    }

    fn unwoken(&self, member: &CompanySession) -> Result<SentTo, NoticeError> {
        let now: At = self.clock.now().into();
        let reach = self.member(member)?;
        let text = Unwoken {
            name: reach.directory.label(member.as_str()),
            member,
        }
        .to_string();
        let notice = WatcherNotice::to_leads(&reach.directory, text, now, Wake::Now)?;
        self.post(&reach, notice)
    }

    fn uncalled(&self, chat: &UncalledChat) -> Result<SentTo, NoticeError> {
        let now: At = self.clock.now().into();
        let reach = self.member(&chat.member)?;
        let text = Uncalled {
            directory: &reach.directory,
            chat,
        }
        .to_string();
        let notice = WatcherNotice::to_managers(&reach.directory, text, now, Wake::Now)?;
        self.post(&reach, notice)
    }

    fn limited(&self, member: &CompanySession) -> Result<SentTo, NoticeError> {
        let now: At = self.clock.now().into();
        let reach = self.member(member)?;
        self.post(
            &reach,
            WatcherNotice::to_member(member.as_str(), LIMITED.to_owned(), now, Wake::Now),
        )
    }

    fn unheard(&self, ask: UnheardOf) -> Result<Vec<SentTo>, NoticeError> {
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
}

impl WakeNotices {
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

impl Serves for WakeNotices {
    type Route = UnpublishedRoute;
    type Error = NoticeError;

    fn serve(&self, ask: UnpublishedAsk) -> Result<SentTo, NoticeError> {
        self.unpublished(ask)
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
    /// says. One that is for a worker and names no piece goes to a lead; one that names a piece waits until it is known who works on
    /// what.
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
        if to_worker && !is_bare && !self.room.read(Mailroom::knows_runners) {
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
        Ok(!self.workers(to)?.is_empty())
    }

    /// Those of `members` who are workers whose chats change their conversation: a word by their name that names no piece of
    /// work goes to a lead.
    pub fn workers<'m>(
        &self,
        members: &'m [String],
    ) -> Result<BTreeSet<&'m str>, NoticeError> {
        let directory = self.staff.reach()?.directory;
        let mut workers = members
            .iter()
            .filter(|member| !Action::is_named(member) && !directory.leads_work(member))
            .peekable();
        if workers.peek().is_none() {
            return Ok(BTreeSet::new());
        }
        let exchanged = self.staff.exchanged(&self.settings.now())?;
        let workers = workers.filter(|member| exchanged.contains(*member));
        Ok(workers.map(String::as_str).collect())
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

    /// Whether a word for `role` that names no piece of work reaches the managers, since nobody else can read it now.
    pub fn reaches_managers(&self, role: &str) -> Result<bool, NoticeError> {
        let GoesTo::Address(address) = self.goes_to(role, &About::default(), &[])? else {
            return Ok(false);
        };
        let reach = self.staff.reach()?;
        let limits = &self.settings.now().limits;
        // An address that nobody has is refused as the word goes out, where its sender finds another reader.
        let readers = WatcherSends::readers(&reach, &address, limits);
        Ok(readers.is_ok_and(|(address, _)| address == MANAGER))
    }

    /// Whether a word for the member `session` reaches that member now, and nobody in their place.
    pub fn reaches(&self, session: &str) -> Result<bool, NoticeError> {
        let reach = self.staff.reach()?;
        let limits = &self.settings.now().limits;
        let readers = WatcherSends::readers(&reach, session, limits);
        Ok(readers.is_ok_and(|(address, _)| address == session))
    }

    /// The address that a word for `address` goes to, with its members: the managers' own where a role of co's has nobody, and
    /// where all that it names rest or are off by `limits`.
    fn readers<'a>(
        reach: &Reach,
        address: &'a str,
        limits: &StaffLimits,
    ) -> Result<(&'a str, Vec<String>), Refusal> {
        let managers = || {
            let to = reach.directory.resolve(MANAGER)?;
            Ok::<_, Refusal>((MANAGER, to))
        };
        let to = match reach.directory.resolve(address) {
            Err(_) if CompanyRoles::known(address) => return managers(),
            to => to?,
        };
        // By its name a notice waits for who rests; by a role that rests whole it would reach nobody.
        let rests = |to: &[String]| {
            reach.directory.is_role(address)
                && !to.is_empty()
                && to
                    .iter()
                    .all(|member| reach.directory.resting(member).is_some())
        };
        match reach.but_off(to, limits) {
            Ok(to) if !rests(&to) => Ok((address, to)),
            _ => managers(),
        }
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
        let set = self.settings.now();
        // A role that nobody has: the managers hear it once where the duty tells them the same by their own role.
        let is_nobodys = reach.directory.resolve(address).is_err();
        let (address, to) = WatcherSends::readers(&reach, address, &set.limits)?;
        if is_nobodys {
            let told = |mailroom: &Mailroom| {
                let ids = to.iter().map(|manager| {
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
        }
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
                    comes: Vec::new(),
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
            "The wake of {} ({}) failed, so its messages wait. The daemon's log holds the reason, at `the wake failed`. \
             It is woken again every ten minutes. While wakes go on failing for that reason, no other is told.",
            self.name, self.member,
        )
    }
}

/// What the managers are told of a chat that no call started.
struct Uncalled<'a> {
    directory: &'a Directory,
    chat: &'a UncalledChat,
}

impl<'a> fmt::Display for Uncalled<'a> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let UncalledChat {
            member,
            since,
            why,
            beside,
        } = self.chat;
        let name = |member: &'a CompanySession| self.directory.label(member.as_str());
        write!(f, "The chat of {} ({member}) has no process", name(member))?;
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
            Some(Unstarted::Unheard {
                processes,
                write_in,
            }) => write!(
                f,
                ", and no call through another chat started it: the app hears none of the {processes} chats whose processes \
                 run and can call it, as after it was away, or this one does not start. Write in the chat of {} in the app, \
                 and it is called through that one at its next message. Where it still does not start, open it: what it \
                 shows is the reason.",
                name(write_in)
            )?,
            Some(Unstarted::Silent {
                processes,
                reload_in,
            }) => write!(
                f,
                ", and nothing calls it: {processes} of the chats that run keep a plugin from before it could say that it starts \
                 others, and no other chat took the call. Whoever sits at the app types `/reload-plugins` in the chat of {}, \
                 once, and any words after it: closed chats are called through that one from then on.",
                name(reload_in)
            )?,
        }
        f.write_str(" Its messages wake it without a window until it runs again.")?;
        if !beside.is_empty() {
            let names: Vec<&str> = beside.iter().map(name).collect();
            write!(f, " The same holds for {}.", names.join(", "))?;
        }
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
