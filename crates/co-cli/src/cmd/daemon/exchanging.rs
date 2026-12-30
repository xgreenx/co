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
};
use crate::cmd::hook::longrun::{
    InBackground,
    LongRuns,
};
use co_core::{
    At,
    CompanyRoles,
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
use co_review::fresh::Over;
use co_store::{
    action::{
        Act,
        Action,
    },
    exchanges::Exchanges,
    roster::Roster,
};
use co_watch::{
    calls::CallBoard,
    conversations::{
        exchange::{
            Chats,
            Exchange,
            Next,
        },
        research::Offers,
        stirs::Stirs,
    },
    duty::Duty as _,
    kernel::Kernel,
    watcher::Input,
};
use rustix::process::{
    Pid,
    Signal,
    kill_process,
};

/// How long after a person's words to a chat it keeps its conversation.
const TYPED: Duration = Duration::from_secs(10 * 60);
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
    pub fn keeps(&self, session: &str) -> Result<Option<String>, Refusal> {
        let live = self.live(session)?;
        if ChatProcesses::work(&live) {
            return Ok(Some("a turn runs in it".to_owned()));
        }
        if self.hearing.wakes()?.contains(session) {
            return Ok(Some("its member was woken without a window".to_owned()));
        }
        let member = session.parse().map_err(Refusal::of)?;
        if let Some(stop) = self.hearing.newest_stop_line(&member) {
            return Ok(Some(stop));
        }
        let now = SystemTime::now();
        let typed = self.hearing.typed(session)?.into_iter().any(|prompt| {
            prompt.person
                && now
                    .duration_since(prompt.at)
                    .is_ok_and(|since| since < TYPED)
        });
        if typed {
            return Ok(Some("a person typed in it a moment ago".to_owned()));
        }
        let why = match self.behind_of(session, &live)? {
            None => "its process does not say what it runs",
            Some(behind) if !behind.is_empty() => "a command runs in its background",
            Some(_) => return Ok(None),
        };
        Ok(Some(why.to_owned()))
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

impl Chats for LiveChats {
    fn next(
        &self,
        going: &BTreeMap<String, Action>,
        begins: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal> {
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let roster = company.store.reading().roster()?;
        let due = company.due_fresh(&roster, None)?;
        let now = company.store.reading().now();
        let mut leaving = self.board.opens_left(&roster, now);
        // One that took a row goes on with that.
        leaving.retain(|session| {
            let due = due.get(session);
            due.is_none_or(|due| !matches!(due.over, Over::Took(_)))
        });
        let mut next = Vec::new();
        for (session, took) in self.board.moving(&set, &roster)? {
            // Also while a turn runs there, which keeps the chat: the exchange looks again soon only for one that is named.
            // A row that it took goes before any review: once another conversation began, nothing tells that the row was to
            // have its own.
            if !due.contains_key(&session) {
                next.push(Next {
                    session,
                    action: Some(took.action),
                    apart: took.apart,
                    // What it read stays with the conversation, which it goes back to.
                    read: Vec::new(),
                });
            }
        }
        let rows = due.into_iter().filter_map(|(session, due)| {
            let member = roster.by_session(&session)?;
            // The exchange starts the chat again, and nobody wakes a member at rest.
            if roster.rest_of(&member.name).is_some() {
                return None;
            }
            let role = CompanyRoles::position_of(&member.role);
            match &due.over {
                Over::Took(took) if due.is_summed() => Some(Next {
                    action: Some(Action::work(role, took.row.clone())),
                    apart: false,
                    read: self.looks.read_since(&session, due.unsaid_since()),
                    session,
                }),
                _ => None,
            }
        });
        next.extend(rows);
        let waiting = self.looks.unrun_research();
        // Before the seats are read a chat may have one that nobody sees, and go off to a question.
        if !waiting.is_empty() && self.board.taken().is_some() {
            let mut free = self.free(&roster)?;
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
            let keeps = |session: &str| Ok(self.keeps(session)?.is_some());
            next.extend(offers.next(keeps, begins)?);
        }
        leaving.retain(|session| next.iter().all(|one| one.session != *session));
        next.extend(leaving.into_iter().map(|session| Next {
            session,
            action: None,
            apart: false,
            read: Vec::new(),
        }));
        Ok(next)
    }

    fn keeps(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.processes.keeps(session)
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
        // Before the first pass of the calls nobody knows who reads.
        let Some(taken) = self.board.taken() else {
            return Ok(BTreeSet::new());
        };
        let seats = taken.iter().flat_map(|(_, one)| &one.seats);
        let readers: BTreeSet<&String> =
            seats.filter_map(|seat| seat.to.as_ref()).collect();
        let set = self.looks.settings();
        let hands = self.looks.company(&set).in_hand(roster)?;
        let asked = self.looks.waited_at();
        let free = hands.into_iter().filter(|(session, hand)| {
            let begun = roster.begun_for(session);
            hand.rows.is_empty()
                && hand.meant.is_empty()
                && !readers.contains(session)
                && begun.is_none_or(|begun| {
                    !matches!(begun.act, Act::Research(_)) || !asked.contains(begun)
                })
        });
        Ok(free.map(|(session, _)| session).collect())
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

    fn end(&self, session: &str) -> Result<(), Refusal> {
        self.processes.end(session)
    }
}
