//! The chats whose conversation is exchanged, as the daemon knows them.

use std::{
    collections::BTreeSet,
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
use crate::cmd::hook::longrun::LongRuns;
use co_core::{
    At,
    CompanyRoles,
    Home,
    Pid as OwnPid,
    Refusal,
    SessionRecord,
    SessionRecords,
};
use co_messages::{
    messages::record::MessageId,
    msg::held::Present as _,
};
use co_review::fresh::Over;
use co_session::transcript::Transcript;
use co_store::{
    action::Action,
    roster::Roster,
};
use co_watch::{
    calls::CallBoard,
    conversations::exchange::{
        Chats,
        Exchange,
        Next,
    },
    duty::Duty as _,
    kernel::Kernel,
    watcher::Input,
};
use jiff::Timestamp;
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

    /// Whether the chat of `session` is at rest: no turn runs in it.
    pub fn rests(&self, session: &str) -> Result<bool, Refusal> {
        Ok(!ChatProcesses::work(&self.live(session)?))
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
        for record in &live {
            let ran = record.session_id.as_deref();
            let since = record.pid.and_then(|pid| OwnPid(pid).read());
            let since = since.and_then(|own| Timestamp::from_second(own.since).ok());
            let (Some(conversation), Some(since)) = (ran, since) else {
                return Ok(Some("its process does not say what it runs".to_owned()));
            };
            let id = conversation.parse().map_err(Refusal::of)?;
            let found = Transcript::of_session(&self.home.claude_projects(), &id);
            let Some(transcript) = found.map_err(Refusal::of)? else {
                continue;
            };
            let path = transcript.path();
            if LongRuns::any_of(&self.home, conversation, path, since)
                .map_err(Refusal::of)?
            {
                return Ok(Some("a command runs in its background".to_owned()));
            }
        }
        Ok(None)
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
    fn next(&self) -> Result<Vec<Next>, Refusal> {
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let roster = company.store.reading().roster()?;
        let due = company.due_fresh(&roster, None)?;
        let mut next = Vec::new();
        for (session, took) in self.board.moving(&set, &roster)? {
            let row = due.get(&session).map(|due| &due.over);
            // A row that waits goes first: once another conversation began, nothing tells that it was to have its own. The turn
            // may give the review back still.
            if !matches!(row, Some(Over::Took(_))) && self.processes.rests(&session)? {
                next.push(Next {
                    session,
                    action: took.action,
                    apart: took.apart,
                    // What it read stays with the conversation, which it goes back to.
                    read: Vec::new(),
                });
            }
        }
        let rows = due.into_iter().filter_map(|(session, due)| {
            let member = roster.by_session(&session)?;
            let role = CompanyRoles::position_of(&member.role);
            match &due.over {
                Over::Took(took) if due.clears() => Some(Next {
                    action: Action::work(role, took.row.clone()),
                    apart: false,
                    read: self.looks.read_since(&session, due.unsaid_since()),
                    session,
                }),
                _ => None,
            }
        });
        next.extend(rows);
        Ok(next)
    }

    fn keeps(&self, session: &str) -> Result<Option<String>, Refusal> {
        self.processes.keeps(session)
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
        let free = hands.into_iter().filter(|(session, hand)| {
            hand.rows.is_empty() && hand.meant.is_empty() && !readers.contains(session)
        });
        Ok(free.map(|(session, _)| session).collect())
    }

    fn read_since(&self, session: &str, at: At) -> Result<Vec<MessageId>, Refusal> {
        self.looks
            .read_beside(Exchange::<LiveChats>::NAME, session, at)
    }

    fn runs(&self, session: &str) -> Result<bool, Refusal> {
        self.processes.runs(session)
    }

    fn end(&self, session: &str) -> Result<(), Refusal> {
        self.processes.end(session)
    }
}
