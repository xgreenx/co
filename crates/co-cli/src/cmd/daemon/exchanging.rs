//! The chats whose conversation is exchanged, as the daemon knows them.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    sync::{
        Arc,
        mpsc,
    },
    time::{
        Duration,
        Instant,
        SystemTime,
    },
};

use super::{
    hearing::StoreHearing,
    pressing::LiveLooks,
    ringer::LiveRinger,
};
use crate::cmd::hook::longrun::{
    InBackground,
    LongRuns,
};
use co_core::{
    At,
    Home,
    Refusal,
    SessionRecord,
    SessionRecords,
};
use co_messages::{
    envelope::Received,
    messages::record::MessageId,
    msg::held::Present as _,
};
use co_store::{
    action::Action,
    assignments::{
        Assignments,
        Goes,
        Room,
    },
    exchanges::Exchanges,
    roster::Roster,
};
use co_watch::{
    calls::{
        CallBoard,
        Idle,
        KnowsIdle,
    },
    conversations::{
        exchange::{
            Chats,
            Exchange,
            Kept,
            Next,
        },
        research::Offers,
        stirs::Stirs,
    },
    duty::Duty as _,
    kernel::Kernel,
    watcher::Input,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use rustix::process::{
    Pid,
    Signal,
    kill_process,
};

/// How long after a person's words to a chat it keeps its conversation.
const TYPED: Duration = Duration::from_secs(10 * 60);
/// How long after its last call a chat keeps a conversation that its program is to shorten: a summary takes one to two minutes, and a
/// chat whose program makes none goes on all the same.
const SHORTENED: SignedDuration = SignedDuration::from_mins(3);
/// How long a process has to end.
const END: Duration = Duration::from_secs(20);

/// The members' chats of the app.
pub struct LiveChats {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The review seats, which tell whose chat goes on with a review.
    pub board: CallBoard,
    /// Their processes.
    pub processes: ChatProcesses,
    /// What tells the exchange that one of them rests or ended.
    pub stirs: Stirs,
    /// What wakes a member without a window; none where nothing does.
    pub ringer: Option<LiveRinger>,
}

/// The processes that run the members' chats.
pub struct ChatProcesses {
    /// What people typed and stopped.
    pub hearing: Arc<StoreHearing>,
    /// The home with the records of the running processes.
    pub home: Home,
}

impl ChatProcesses {
    /// The records of the processes that run for `session`.
    fn live(&self, session: &str) -> Result<Vec<SessionRecord>, Refusal> {
        let records = SessionRecords(self.home.claude_sessions()).all()?;
        let own = records.0.into_iter();
        Ok(own
            .filter(|record| record.runs_for(session) && record.alive())
            .collect())
    }

    /// Whether a turn runs in one of `live`, or may.
    fn work(live: &[SessionRecord]) -> bool {
        let mut states = live.iter().map(|record| record.status.as_deref());
        states.any(|state| state != Some("idle"))
    }

    /// What keeps the chat of `session` as it is now; none where nothing does.
    pub fn keeps(&self, session: &str) -> Result<Option<Kept>, Refusal> {
        self.keeps_of(session, &self.live(session)?)
    }

    /// The same of its processes `live`.
    fn keeps_of(
        &self,
        session: &str,
        live: &[SessionRecord],
    ) -> Result<Option<Kept>, Refusal> {
        match ChatProcesses::work(live) {
            true => Ok(Some(Kept::Turn)),
            false => self.keeps_past_turn(session, live),
        }
    }

    /// The same of what outlasts a turn of its processes `live`.
    fn keeps_past_turn(
        &self,
        session: &str,
        live: &[SessionRecord],
    ) -> Result<Option<Kept>, Refusal> {
        let other = |why: &str| Ok(Some(Kept::Other(why.to_owned())));
        if self.hearing.wakes()?.contains(session) {
            return other("its member was woken without a window");
        }
        let member = session.parse().map_err(Refusal::of)?;
        if let Some(stop) = self.hearing.newest_stop_line(&member) {
            return Ok(Some(Kept::Other(stop)));
        }
        let now = SystemTime::now();
        let typed = self.hearing.typed(session)?.into_iter().any(|prompt| {
            prompt.person
                && now
                    .duration_since(prompt.at)
                    .is_ok_and(|since| since < TYPED)
        });
        if typed {
            return other("a person typed in it a moment ago");
        }
        match self.behind_of(session, live)? {
            None => other("its process does not say what it runs"),
            Some(behind) => Ok((!behind.is_empty()).then_some(Kept::Background)),
        }
    }

    /// What runs in the background of the chat of `session`, but for its wait for messages; none where a process of it does
    /// not say what it runs.
    pub fn behind(&self, session: &str) -> Result<Option<Vec<InBackground>>, Refusal> {
        self.behind_of(session, &self.live(session)?)
    }

    /// The same of its processes `live`.
    fn behind_of(
        &self,
        session: &str,
        live: &[SessionRecord],
    ) -> Result<Option<Vec<InBackground>>, Refusal> {
        LongRuns::of_chat(&self.home, (session, live), &self.hearing.left(session)?)
    }

    /// The conversation that the processes of the chat run; none where none runs, or they do not name one and the same.
    pub fn conversation(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.same(session, |record| record.session_id.as_ref())
    }

    /// The folder that the processes of the chat were started in; none where none runs, or they do not name one and the same.
    pub fn folder(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.same(session, |record| record.cwd.as_ref())
    }

    /// What `field` is in the record of each process of the chat; none where none runs, or two differ.
    fn same(
        &self,
        session: &str,
        field: fn(&SessionRecord) -> Option<&String>,
    ) -> Result<Option<String>, Refusal> {
        let live = self.live(session)?;
        let first = live.first().and_then(field);
        let is_same = live.iter().all(|record| field(record) == first);
        Ok(first.filter(|_| is_same).cloned())
    }

    /// Whether a process of any chat, a member's or a person's own, names `conversation` as the one that it runs.
    pub fn is_live(&self, conversation: &str) -> Result<bool, Refusal> {
        let records = SessionRecords(self.home.claude_sessions()).all()?;
        let names = |record: &SessionRecord| {
            record.session_id.as_deref() == Some(conversation) && record.alive()
        };
        Ok(records.0.iter().any(names))
    }

    /// Whether a process of the chat runs.
    pub fn runs(&self, session: &str) -> Result<bool, Refusal> {
        Ok(!self.live(session)?.is_empty())
    }

    /// Ends the processes of the chat; refused where a turn began in one, or one still runs afterwards.
    pub fn end(&self, session: &str) -> Result<(), Refusal> {
        let stays = |why: &dyn std::fmt::Display| {
            Refusal::new(format!("the process of the chat does not end: {why}"))
        };
        let (heard, exits) = mpsc::channel();
        let kernel = Kernel::start(heard).map_err(|error| stays(&error))?;
        let mut left = 0;
        // Read again: a turn may have begun since.
        for record in self.live(session)? {
            if record.busy() {
                return Err(stays(&"a turn began in it"));
            }
            let pid = record.pid.and_then(Pid::from_raw);
            let pid = pid.ok_or_else(|| stays(&"its record names none"))?;
            let id = u32::try_from(pid.as_raw_nonzero().get())
                .map_err(|error| stays(&error))?;
            kernel.await_exit(id).map_err(|error| stays(&error))?;
            match kill_process(pid, Signal::TERM).map_err(io::Error::from) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    // One that ended by itself has no process to ask.
                    if record.alive() {
                        return Err(stays(&error));
                    }
                }
                _ => {}
            }
            left += 1;
        }
        let until = Instant::now() + END;
        while left > 0 {
            let time = until.saturating_duration_since(Instant::now());
            match exits.recv_timeout(time) {
                Ok(Input::Exited(_)) => left -= 1,
                Ok(_) => {}
                Err(_) => return Err(stays(&"it runs still")),
            }
        }
        match self.runs(session)? {
            true => Err(stays(&"another one came up")),
            false => Ok(()),
        }
    }
}

/// What members have beside their rows: their reviews, and the questions that wait at the researches they answer.
struct BesideRows<'r> {
    roster: &'r Roster,
    have: Assignments,
    asked: BTreeSet<Action>,
}

impl<'r> BesideRows<'r> {
    /// Those of the members of `roster`, by `looks`.
    fn of(looks: &LiveLooks, roster: &'r Roster) -> Result<BesideRows<'r>, Refusal> {
        Ok(BesideRows {
            roster,
            have: looks.assignments(roster)?,
            asked: looks.waited_at(),
        })
    }

    /// Whether the member of `session` has none.
    fn has_none(&self, session: &str) -> bool {
        let mut answers = self.roster.answers(session);
        !answers.any(|one| self.asked.contains(one)) && !self.have.reads(session)
    }
}

impl LiveLooks {
    /// The sessions of those of `roster` with no piece that they can go on with now, by the seats of `board` too.
    pub(crate) fn free(
        &self,
        board: &CallBoard,
        roster: &Roster,
    ) -> Result<BTreeSet<String>, Refusal> {
        // Before the first pass of the calls the log may lack a seat that an older version gave.
        if !board.is_filled() {
            return Ok(BTreeSet::new());
        }
        let set = self.settings();
        let hands = self.company(&set).in_hand(roster)?;
        let beside = BesideRows::of(self, roster)?;
        let free = hands.into_iter().filter(|(session, hand)| {
            hand.rows.is_empty() && hand.meant.is_empty() && beside.has_none(session)
        });
        Ok(free.map(|(session, _)| session).collect())
    }
}

/// The chats that a review is opened in, for the members with nothing in hand.
pub struct IdleChats {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// Their processes.
    pub processes: ChatProcesses,
    /// What has the calls look again once one of them rests.
    pub stirs: Stirs,
}

impl IdleChats {
    /// Those of `roster` whose members have nothing in hand, whatever keeps the chats, and with which an exchange can begin.
    fn unbusy(&self, roster: &Roster) -> Result<BTreeSet<String>, Refusal> {
        let set = self.looks.settings();
        let chats = Exchanges::chats(&set, roster).map_err(Refusal::of)?;
        let mut idle = self
            .looks
            .company(&set)
            .with_nothing_in_hand(roster)
            .map_err(Refusal::of)?;
        let beside = BesideRows::of(&self.looks, roster)?;
        idle.retain(|session| {
            chats.contains(session)
                && beside.has_none(session)
                && beside.have.next(session).is_none()
                && !roster.lent.contains_key(session)
        });
        // One whose processes name another conversation, or none, is not exchanged.
        idle.retain(|session| {
            let runs = IdleChats::read(session, self.processes.conversation(session));
            let running = roster.running.get(session).map(|one| &one.conversation);
            runs.flatten()
                .as_ref()
                .is_some_and(|runs| Some(runs) == running)
        });
        Ok(idle)
    }

    /// What was `read` of the chat of `session`; none where that failed, which holds up no other chat.
    fn read<T>(session: &str, read: Result<T, Refusal>) -> Option<T> {
        read.inspect_err(|error| {
            tracing::warn!(%error, session, "a chat does not read: no review is opened there");
        })
        .ok()
    }
}

impl KnowsIdle for IdleChats {
    fn idle(&self, roster: &Roster) -> Result<Idle, Refusal> {
        let mut idle = Idle::default();
        for session in self.unbusy(roster)? {
            // Awaited as they were judged: a turn may end between two reads.
            let live = self.processes.live(&session)?;
            let keeps = self.processes.keeps_of(&session, &live);
            let Some(keeps) = IdleChats::read(&session, keeps) else {
                continue;
            };
            if keeps.is_none() {
                idle.free.insert(session);
                continue;
            }
            idle.kept = true;
            for record in live {
                self.stirs.awaits(record);
            }
        }
        Ok(idle)
    }

    fn ends(&self, roster: &Roster, session: &str) -> Result<bool, Refusal> {
        if !self.unbusy(roster)?.contains(session) {
            return Ok(false);
        }
        let live = self.processes.live(session)?;
        Ok(self.processes.keeps_past_turn(session, &live)?.is_none())
    }
}

impl LiveChats {
    /// What keeps the chat of `session` while its program shortens the conversation that it is about to leave; none once that is
    /// done, or [`SHORTENED`] passed.
    fn is_shortened(&self, session: &str) -> Result<Option<Kept>, Refusal> {
        let roster = self.looks.reading().roster()?;
        let outgrown = self
            .looks
            .outgrown(&self.processes.home, &roster, session)?;
        let rests =
            outgrown.and_then(|call| Some(Timestamp::now().duration_since(call.at?)));
        let waits = rests.is_some_and(|rests| rests < SHORTENED);
        Ok(waits.then(|| {
            Kept::Other("its conversation is too long and is shortened first".to_owned())
        }))
    }
}

impl Chats for LiveChats {
    fn next(
        &self,
        going: &BTreeMap<String, Action>,
        begins: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal> {
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let roster = company.store.reading().roster()?;
        let mut next = Vec::new();
        let have = self.looks.assignments(&roster)?;
        for member in roster.members() {
            let session = &member.session;
            let Some(ahead) = have.next(session) else {
                continue;
            };
            let is_row = ahead.group.is_none();
            // Also while a turn runs there, which keeps the chat: the exchange looks again soon only for one that is named.
            next.push(Next {
                session: session.clone(),
                action: ahead.kept_by.clone(),
                room: match ahead.goes {
                    Some(Goes::Itself { room }) => room,
                    Some(Goes::Along) | None => Room::Any,
                },
                // What it read for a review stays with the conversation, which it goes back to.
                read: match is_row {
                    true => self.looks.read_since(session, ahead.took),
                    false => Vec::new(),
                },
            });
        }
        let waiting = self.looks.unrun_research();
        // Before the seats are read a chat may have one that nobody sees, and go off to a question.
        if !waiting.is_empty() && self.board.is_filled() {
            let mut free = self.looks.free(&self.board, &roster)?;
            let chats = Exchanges::chats(&set, &roster).map_err(Refusal::of)?;
            free.retain(|session| {
                chats.contains(session) && next.iter().all(|one| one.session != *session)
            });
            let offers = Offers {
                roster: &roster,
                waiting,
                able: &chats,
                free,
                going,
            };
            let keeps = |session: &str| self.processes.keeps(session);
            next.extend(offers.next(keeps, begins)?);
        }
        Ok(next)
    }

    fn keeps(&self, session: &str) -> Result<Option<Kept>, Refusal> {
        let live = self.processes.live(session)?;
        let why = match self.processes.keeps_of(session, &live)? {
            None if !live.is_empty() => self.is_shortened(session)?,
            why => why,
        };
        if why.is_some() {
            // Not read again: a turn that ended since would look as if it had rested all along.
            for record in live {
                self.stirs.awaits(record);
            }
        }
        Ok(why)
    }

    fn awaits(&self, session: &str) -> Result<(), Refusal> {
        for record in self.processes.live(session)? {
            self.stirs.awaits(record);
        }
        Ok(())
    }

    fn conversation(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.processes.conversation(session)
    }

    fn folder(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.processes.folder(session)
    }

    fn is_live(&self, conversation: &str) -> Result<bool, Refusal> {
        self.processes.is_live(conversation)
    }

    fn free(&self, roster: &Roster) -> Result<BTreeSet<String>, Refusal> {
        self.looks.free(&self.board, roster)
    }

    fn read_since(&self, session: &str, at: At) -> Result<Vec<MessageId>, Refusal> {
        self.looks
            .read_beside(Exchange::<LiveChats>::NAME, session, at)
    }

    fn messages(&self, ids: &[MessageId]) -> Result<Vec<Received>, Refusal> {
        self.looks.received(ids)
    }

    fn runs(&self, session: &str) -> Result<bool, Refusal> {
        self.processes.runs(session)
    }

    /// Refused, too, where the member may be being woken: the exchange has noted by now that it is under way, and no wake begins
    /// after that.
    fn end(&self, session: &str) -> Result<(), Refusal> {
        if self
            .ringer
            .as_ref()
            .is_some_and(|ringer| ringer.may_wake(session))
        {
            return Err(Refusal::new(
                "its member is woken without a window, or no ringer is open that could tell",
            ));
        }
        self.processes.end(session)
    }
}
