//! The ringer: it rings each member that has messages it was not yet rung for, and resumes a down member's session headless
//! through a [`Waker`], in the Claude conversation it keeps as that member's last. A member's chat whose process ended is
//! first called through a chat that runs ([`calls`]).

use std::{
    cell::OnceCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    ops::Not,
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        LazyLock,
        Mutex,
        MutexGuard,
    },
};

use co_core::{
    At,
    Clock,
    CompanySession,
    Home,
    MemberName,
    SessionRecord,
    Sessions,
    SessionsError,
    Whole as _,
    company::OWNER,
};
use co_messages::{
    envelope::MessageId,
    messages::Ring,
    msg::{
        due::{
            Due,
            DueSet,
            Overdue,
            Prompting,
        },
        notices::{
            TellsWakes,
            UnheardOf,
        },
    },
};
use co_session::{
    session::SessionId,
    summon::WAKE_LIMIT,
};
use co_store::roster::Directory;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::state::{
    StateError,
    StateFile,
};

use calls::{
    Called,
    Down,
    Heard,
    Lost,
    Passer,
    Silent,
};

pub mod calls;
mod notices;

/// How long a member whose wake failed waits before the next one, so a failure that repeats is not retried every tick.
pub const RETRY: SignedDuration = SignedDuration::from_secs(600);

/// How long a wake the owner's hold asked to end has to end before the ringer kills it.
pub const HOLD_GRACE: SignedDuration = SignedDuration::from_secs(5);

/// How long after its last failure a reason why wakes fail is over: a member that still fails for it does so again
/// within a wake's whole time and the wait before it.
pub const OVER: SignedDuration =
    SignedDuration::from_secs(WAKE_LIMIT.as_secs() + 2 * RETRY.as_secs());

/// How many wakes run at once; the next tick takes the rest, the one whose oldest message waits longest first.
pub const WAKES_AT_ONCE: usize = 4;

/// How long a live session sits idle on what should have moved it before the ringer acts: on the messages it was rung
/// for, or after a turn its plan's usage limit ended.
pub const IDLE_LIMIT: SignedDuration = SignedDuration::from_secs(660);

/// Why a claimed wake launched nothing: its member's session came up since the tick saw it down.
pub const LIVE: &str = "its session runs now";

/// The staff as the ringer reads it: each read is fresh, and a tick asks all its questions of one read, so a pass over
/// every due member reads the roster and the tasks once.
pub trait Staff: Send + Sync {
    /// The staff as it stands now.
    fn read(&self) -> Box<dyn Staffed + '_>;
}

/// The staff as one read of the roster and the tasks found it.
pub trait Staffed {
    /// Whether `session` is a member now: the tasks or the roster name it.
    fn is_member(&self, session: &CompanySession) -> bool;
    /// Whether `session` runs in Claude Code; any other runs under its harness's launcher.
    fn is_claude(&self, session: &CompanySession) -> bool;
    /// Whether `session`'s member is off: nothing rings or wakes it.
    fn off(&self, session: &CompanySession) -> bool;
    /// The conversation that `session` goes on in, `last` being the one its live process or its last wake ran in: that
    /// one, unless the member left it for an empty one.
    fn current(
        &self,
        session: &CompanySession,
        last: Option<&SessionId>,
    ) -> Option<SessionId>;
    /// The folder that `session`'s chat runs in, where the daemon laid a conversation there, which may name another member's;
    /// none where it did not, or the folder is gone.
    fn folder(&self, session: &CompanySession) -> Option<PathBuf>;
    /// Whether `session` is a standing member that nobody put to rest: a notice wakes no other.
    fn takes_work(&self, session: &CompanySession) -> bool;
    /// Whether the daemon exchanges the conversation of `session`'s chat right now: the message that starts the chat again comes
    /// once the next one lies there. A wake before that would keep the chat in the one that it leaves, or begin an empty one in
    /// the place of the next.
    fn is_exchanging(&self, session: &CompanySession) -> bool;
    /// Whether the owner's hold stands; none when the roster did not read, which the ringer takes for neither.
    fn held(&self) -> Option<bool>;
}

/// The machine's processes as the ringer reads and ends them.
pub trait Processes: Send + Sync {
    /// Claude Code's session records now, live or not.
    fn records(&self) -> Result<Sessions, SessionsError>;
    /// Whether the process `record` names still runs.
    fn alive(&self, record: &SessionRecord) -> bool;
    /// When `pid` started, as `ps -o lstart` prints it; none once it is gone.
    fn started(&self, pid: u32) -> Option<String>;
    /// Ends the process group `pid` leads: asked to end, or killed when `hard`.
    fn end(&self, pid: u32, hard: bool) -> io::Result<()>;
    /// The folder `conversation` started in, by the first `cwd` its transcript records; none without one.
    fn folder(&self, conversation: &SessionId) -> Option<PathBuf>;
    /// Whether `conversation`'s last turn ended on its plan's usage limit: its transcript's last assistant entry is
    /// an API error of kind `rate_limit`.
    fn limited(&self, conversation: &SessionId) -> bool;
    /// When a person last typed in `conversation`, at `since` or later; none where nobody did, or it did not read.
    fn last_typed(&self, conversation: &SessionId, since: Timestamp)
    -> Option<Timestamp>;
    /// The members' cuts as they stand now, read once for the members a tick asks about.
    fn cuts(&self) -> Box<dyn Cuts + '_>;
}

/// The members' cuts as one read found them.
pub trait Cuts {
    /// Whether the app cut `session`'s last turn, so it waits for `co cut`, not for a wake.
    fn cut(&self, session: &CompanySession) -> bool;
}

/// What one tick did: the wakes it claimed, which the caller runs, the sessions it rang, and the members no wake
/// can reach, each named once per ringer.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tick {
    /// The wakes claimed in `ring.json`, oldest message first; each runs through [`Ringer::run`].
    pub wakes: Vec<Wake>,
    /// The sessions rung.
    pub rung: Vec<CompanySession>,
    /// The members first found this tick with messages that no wake can reach, and why.
    pub stranded: Vec<(MemberName, &'static str)>,
}

/// How a wake [`Ringer::run`] ran ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran {
    /// It ran to its end.
    Woke,
    /// It launched nothing: its session came up, or the owner's hold stands.
    Left(&'static str),
    /// It ended without a result; its messages wake the member again, at once when cut, after [`RETRY`] when failed.
    Ended(WakeEnd),
}

/// The ringer: its ports, its state file, and what it keeps in memory only.
pub struct Ringer {
    staff: Arc<dyn Staff>,
    processes: Arc<dyn Processes>,
    waker: Arc<dyn Waker>,
    doorbell: Arc<dyn Ring + Send + Sync>,
    clock: Arc<dyn Clock + Send + Sync>,
    notices: Arc<dyn TellsWakes>,
    kept: Mutex<Kept>,
}

/// Why a tick did not run to its end.
#[derive(Debug, thiserror::Error)]
pub enum TickError {
    /// Its state did not save.
    #[error(transparent)]
    State(#[from] StateError),
    /// The log says where.
    #[error("the tick panicked")]
    Panicked,
}

/// The ringer's state, saved, and what it keeps for this run alone.
pub(crate) struct Kept {
    file: StateFile<RingState>,
    state: RingState,
    /// When each member's last wake failed.
    failed: BTreeMap<CompanySession, Timestamp>,
    /// Why wakes failed whose leads were told of it, each with its last failure.
    told: BTreeMap<String, Timestamp>,
    /// The members named stranded and not found wakeable since.
    stranded: BTreeSet<MemberName>,
    /// The members whose wake an earlier ringer left in `ring.json`, claimed or running, until it ends.
    inherited: BTreeSet<CompanySession>,
    /// A member's turn ended normally since the last tick: the plan answers.
    serves: bool,
    /// By member's session, since when it sat idle after the last turn its plan's limit ended that it was told to go
    /// on from: each such stop is told once.
    resumed: BTreeMap<CompanySession, Timestamp>,
    /// When the last tick began; none before the first. It did what every timed rule due by then asks.
    ticked: Option<Timestamp>,
}

/// A down member's session to run headless, in its folder, for its unread messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wake {
    /// The member's session.
    pub member: CompanySession,
    /// The Claude conversation it continues, or the member's last one when it begins an `empty` one.
    pub claude: SessionId,
    /// Whether it begins an empty conversation.
    pub empty: bool,
    /// The folder that conversation started in.
    pub cwd: PathBuf,
    /// The messages it is woken for.
    pub unread: Vec<MessageId>,
}

/// How a wake that answered no result ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeEnd {
    /// Something stopped its claude, as a restart of the Mac does: its member is woken again at once.
    Cut(String),
    /// Its claude failed: its member is woken again after the retry wait.
    Failed(String),
}

/// What resumes a member's session headless: the launch, and how an earlier wake ended.
pub trait Waker: Send + Sync {
    /// Runs the wake to its end, within the wake's time limit; `launched` hears the pid right after the spawn. The
    /// conversation the wake continued in, if it printed one. When `launched` fails, the waker stops the child it
    /// spawned and answers [`WakeEnd::Failed`], so no wake runs unrecorded.
    fn launch(
        &self,
        wake: &Wake,
        launched: &mut dyn FnMut(u32) -> io::Result<()>,
    ) -> Result<Option<SessionId>, WakeEnd>;

    /// How a wake whose process is gone ended, by what it printed.
    fn ended(&self, member: &CompanySession) -> Result<Option<SessionId>, WakeEnd>;

    /// Its last call's context in tokens.
    fn context(&self, member: &CompanySession) -> Option<u64>;

    /// The context in tokens at which its conversation is compacted; none where no setting says so.
    fn compacted_at(&self, member: &CompanySession) -> Option<u64>;
}

/// What the ringer keeps between ticks: the messages each member was woken for, each wake not ended yet, and the
/// messages each member in another harness was last rung for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingState {
    /// By member's session, the messages its wakes were started for.
    #[serde(default)]
    pub woken: BTreeMap<CompanySession, Vec<MessageId>>,
    /// By member's session, each wake not ended yet.
    #[serde(default)]
    pub wakes: BTreeMap<CompanySession, Waking>,
    /// By member's session, the ring its launcher last heard.
    #[serde(default)]
    pub rung: BTreeMap<CompanySession, Rung>,
    /// By member's session, the Claude conversation it last ran in, which its next wake resumes: its newest live
    /// session record's at each tick, else the one its last wake continued in. Claude Code drops a record when its
    /// process ends, so this is all that names a down member's conversation.
    #[serde(default)]
    pub resumed: BTreeMap<CompanySession, SessionId>,
    /// By member's session, the context in tokens its wake read in its last call past the size it is
    /// compacted at, which the managers were told of: they are told again only after a
    /// wake of the member read no more.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub large: BTreeMap<CompanySession, u64>,
    /// By member's session, the Claude conversation its chat in the app last ran, which the app starts it in again. A
    /// headless wake that went on in another leaves it as it is.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chats: BTreeMap<CompanySession, SessionId>,
    /// By member's session, the calls of its chat since that last ran.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub called: BTreeMap<CompanySession, Called>,
    /// By member's session, its chat that has no process.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub down: BTreeMap<CompanySession, Down>,
    /// The processes that run through which the last call started nothing, the one it was longest ago for first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<Lost>,
    /// The processes that run whose mod does not say that it passes a ring on. No call goes through them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silent: Vec<Silent>,
    /// Whether the managers were told that none of the chats that run passes a call on, since that is so.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub silence_told: bool,
    /// Whether each call that is counted went through a chat that said before that it passes one on. A state of a ringer that
    /// did not ask holds calls which nobody may have made.
    #[serde(default)]
    pub asks: bool,
    /// The process that the app was last seen to hear, also once it ended or a call through it was lost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heard: Option<Heard>,
}

/// A wake not ended yet, as the ringer claimed it, and once its claude started, that process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waking {
    /// The messages it was woken for.
    pub unread: Vec<MessageId>,
    /// The Claude conversation it resumes, or the member's last one when it begins an `empty` one.
    pub claude: SessionId,
    /// Whether it begins an empty conversation.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub empty: bool,
    /// The folder it runs in.
    pub cwd: PathBuf,
    /// Whether the owner's hold asked it to end.
    #[serde(default)]
    pub held: bool,
    /// When the owner's hold asked it to end: its claude is killed [`HOLD_GRACE`] later if it still runs.
    #[serde(default, rename = "heldAt", skip_serializing_if = "Option::is_none")]
    pub held_at: Option<At>,
    /// Its claude's pid, once it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// When that process started, as `ps -o lstart` prints it, so a reused pid is no wake of its.
    #[serde(default, rename = "procStart", skip_serializing_if = "Option::is_none")]
    pub proc_start: Option<String>,
    /// When its claude started, once it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<At>,
    /// Whether a ringer killed its claude for running past [`WAKE_LIMIT`].
    #[serde(default)]
    pub stopped: bool,
}

/// The messages a member's session or launcher was rung for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rung {
    /// The messages it was rung for.
    pub ids: Vec<MessageId>,
    /// When it was rung; none in a ring saved without it, which is not rung a second time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<At>,
    /// How far the ringer went for messages it did not read.
    #[serde(default)]
    pub step: Step,
    /// Whether nothing listened for the last ring, so the next tick rings it again.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub missed: bool,
    /// Those of the messages whose senders were told already, while others wait for that.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<MessageId>,
}

impl Rung {
    /// A first ring for `ids` at `now`, which `heard` says whether anything listened for.
    fn first(ids: Vec<MessageId>, now: At, heard: bool) -> Rung {
        Rung {
            ids,
            at: Some(now),
            step: Step::Rung,
            missed: !heard,
            told: Vec::new(),
        }
    }

    /// Notes at `now` that the senders of `ids` were told. Messages it was rung for since the word was asked for wait
    /// for the next one.
    pub(crate) fn told_of(&mut self, ids: &[MessageId], now: At) {
        self.told.extend(ids);
        if self.ids.iter().all(|id| self.told.contains(id)) {
            (self.step, self.told) = (Step::Told, Vec::new());
        } else {
            self.at = Some(now);
        }
    }

    /// The ring for `ids`, all that is due, at `now`. The steps go on while its member read none of the messages of the
    /// ring before, so a member that is written to often is found deaf as soon as any other. After its senders were
    /// told, the messages that came since have a word of their own.
    fn more(self, ids: Vec<MessageId>, now: At, heard: bool) -> Rung {
        if !self.ids.iter().all(|id| ids.contains(id)) {
            return Rung::first(ids, now, heard);
        }
        let (at, step, told) = match self.step {
            Step::Told if self.ids.len() < ids.len() => {
                (Some(now), Step::Again, self.ids)
            }
            step if self.missed && heard => (Some(now), step, self.told),
            step => (self.at, step, self.told),
        };
        Rung {
            ids,
            at,
            step,
            missed: !heard,
            told,
        }
    }
}

/// How far the ringer went for a live session that sits idle on messages it was rung for: one step each [`IDLE_LIMIT`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// It was rung once.
    #[default]
    Rung,
    /// It was rung a second time.
    Again,
    /// The messages' senders were told it did not read them.
    Told,
}

/// A member's live session between turns.
struct Idle {
    /// Since when, as its records say; none when one of them does not.
    since: Option<Timestamp>,
    /// The conversations its live processes run.
    conversations: Vec<SessionId>,
}

impl Idle {
    /// Whether it has been idle for [`IDLE_LIMIT`] at `now`.
    fn too_long(&self, now: Timestamp) -> bool {
        self.since
            .is_some_and(|since| now.duration_since(since) >= IDLE_LIMIT)
    }
}

impl Waking {
    /// The wake of `member` this records.
    fn wake(&self, member: CompanySession) -> Wake {
        Wake {
            member,
            claude: self.claude.clone(),
            empty: self.empty,
            cwd: self.cwd.clone(),
            unread: self.unread.clone(),
        }
    }
}

impl RingState {
    /// The ringer's state file in `home`.
    pub fn file(home: &Home) -> PathBuf {
        home.watcher().join("ring.json")
    }

    /// The state saved at `path`; none where no ringer saved one yet.
    pub fn read(path: &Path) -> Result<RingState, StateError> {
        Ok(StateFile::<RingState>::open(path.to_owned())?
            .state()
            .clone())
    }

    /// `member`'s current Claude conversation, where a stop of it is judged and its next wake continues, as
    /// [`Sessions::of`] names it: the one this state keeps as its last, else its newest record's in `records`, else
    /// the one `directory` says it joined with.
    pub fn current(
        &self,
        records: &Sessions,
        directory: &Directory,
        member: &str,
    ) -> Option<SessionId> {
        let resumed = member
            .parse::<CompanySession>()
            .ok()
            .and_then(|member| self.resumed.get(&member))
            .map(ToString::to_string);
        let joined = directory
            .aliases
            .iter()
            .rev()
            .find(|(_, one)| one.as_str() == member)
            .map(|(claude, _)| claude.as_str());
        records
            .of(member, resumed.as_deref(), joined)
            .1?
            .parse()
            .ok()
    }

    /// Forgets that `member`'s chat was down, and its calls, as it runs: what the last one went through passes calls on.
    fn came_up(&mut self, member: &CompanySession) {
        self.down.remove(member);
        let called = self.called.remove(member);
        if let Some(Called {
            by: Some(by), at, ..
        }) = called
        {
            self.lost.retain(|one| one.by != by);
            self.heard = Some(Heard { by, at });
        }
    }

    /// Notes each Claude member's conversation its newest live record in `records` names, `alive` telling which
    /// records live and `claude` which sessions are Claude members. Where no wake runs it, its chat does: that is
    /// noted too, and the calls of the chat are forgotten. Every other chat is down, since `now` where it was not before.
    fn note(
        &mut self,
        records: &Sessions,
        now: Timestamp,
        alive: impl Fn(&SessionRecord) -> bool,
        claude: impl Fn(&CompanySession) -> bool,
    ) {
        let mut newest: BTreeMap<CompanySession, &SessionRecord> = BTreeMap::new();
        let live: Vec<&SessionRecord> =
            records.0.iter().filter(|record| alive(record)).collect();
        let runs = |by: &Passer| live.iter().any(|record| record.pid == Some(by.pid));
        self.lost.retain(|one| runs(&one.by));
        self.silent.retain(|one| runs(&one.by));
        for record in live {
            let Some(member) = record.session().and_then(|session| session.parse().ok())
            else {
                continue;
            };
            let newer = newest.get(&member).is_none_or(|kept| {
                kept.updated_at.unwrap_or(0) < record.updated_at.unwrap_or(0)
            });
            if newer && claude(&member) {
                newest.insert(member, record);
            }
        }
        let mut up = BTreeSet::new();
        for (member, record) in newest {
            if let Some(conversation) = record
                .session_id
                .as_deref()
                .and_then(|id| id.parse::<SessionId>().ok())
            {
                let chat = record.host_session_id.as_deref() == Some(member.as_str());
                if chat && !self.wakes.contains_key(&member) {
                    self.chats.insert(member.clone(), conversation.clone());
                    self.came_up(&member);
                    up.insert(member.clone());
                }
                self.resumed.insert(member, conversation);
            }
        }
        for member in self.chats.keys().filter(|member| !up.contains(*member)) {
            self.down
                .entry(member.clone())
                .or_insert_with(|| Down::since(now));
        }
    }

    /// Forgets the messages `member` was woken for that are no longer due to it, `due` being all that are.
    fn prune(&mut self, member: &CompanySession, due: &[MessageId]) {
        let Some(woken) = self.woken.get_mut(member) else {
            return;
        };
        let due: BTreeSet<&MessageId> = due.iter().collect();
        woken.retain(|id| due.contains(id));
        if woken.is_empty() {
            self.woken.remove(member);
        }
    }
}

/// One ring a tick may make: the member, the messages it is rung for, and whether to ring it `again`, as if it heard
/// none of them: its session's last turn ended on its plan's limit, and the plan answers now.
struct Call<'m> {
    member: &'m CompanySession,
    ids: Vec<MessageId>,
    again: bool,
}

/// The ports a [`Ringer`] reads, rings and wakes through.
pub struct Ports {
    /// The staff.
    pub staff: Arc<dyn Staff>,
    /// The machine's processes.
    pub processes: Arc<dyn Processes>,
    /// The headless launch.
    pub waker: Arc<dyn Waker>,
    /// The sessions' doorbell.
    pub doorbell: Arc<dyn Ring + Send + Sync>,
    /// Now.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// Who is told what the ringer sees.
    pub notices: Arc<dyn TellsWakes>,
}

/// How a wake whose claude a ringer killed past [`WAKE_LIMIT`] ended.
const STOPPED: &str = "claude ran past the wake's time limit and was stopped";

/// How a wake an earlier ringer claimed and never launched ended.
const UNLAUNCHED: &str = "the ringer stopped before it launched the wake";

/// Why a claimed wake launched nothing: the owner's hold stands.
pub static HELD: LazyLock<String> = LazyLock::new(|| format!("{OWNER}'s hold stands"));

/// Why a claimed wake launched nothing: the roster did not read, so whether the owner's hold stands is unknown.
pub const UNREAD: &str = "the roster did not read";

/// Why a claimed wake launched nothing: the session records did not read, so whether its member's session runs is
/// unknown.
pub const UNLISTED: &str = "the session records did not read";

/// A wake a tick found due, with what orders the wakes: the late ones last, then the oldest message.
struct Found {
    /// Whether it is for overdue notices alone.
    late: bool,
    oldest: MessageId,
    /// Whether its member's chat, once called, goes on in the wake's conversation.
    chat: bool,
    wake: Wake,
}

/// What one member of a due set owes a look: the messages that prompt it, and its overdue notices.
struct Owed<'d> {
    name: &'d MemberName,
    session: &'d CompanySession,
    ids: &'d [Prompting],
    overdue: &'d [MessageId],
}

impl<'d> Owed<'d> {
    /// Each member of `set`, once. The overdue notices are left out of one that takes no work.
    fn all(set: &'d DueSet, staff: &dyn Staffed) -> Vec<Owed<'d>> {
        let working = set
            .overdue
            .iter()
            .filter(|late| staff.takes_work(&late.session));
        let mut late: BTreeMap<&CompanySession, &Overdue> =
            working.map(|late| (&late.session, late)).collect();
        let mut owed: Vec<Owed<'d>> = set
            .due
            .iter()
            .map(|due| Owed {
                name: &due.name,
                session: &due.session,
                ids: &due.ids,
                overdue: late.remove(&due.session).map_or(&[], |late| &late.ids),
            })
            .collect();
        owed.extend(late.into_values().map(|late| Owed {
            name: &late.name,
            session: &late.session,
            ids: &[],
            overdue: &late.ids,
        }));
        owed
    }
}

impl Ringer {
    /// The ringer of `home`, with the state its last run saved in `ring.json`.
    pub fn open(home: &Home, ports: Ports) -> Result<Ringer, StateError> {
        let file: StateFile<RingState> = StateFile::open(RingState::file(home))?;
        let mut state = file.state().clone();
        state.begins_to_ask();
        let inherited = state.wakes.keys().cloned().collect();
        Ok(Ringer {
            staff: ports.staff,
            processes: ports.processes,
            waker: ports.waker,
            doorbell: ports.doorbell,
            clock: ports.clock,
            notices: ports.notices,
            kept: Mutex::new(Kept {
                file,
                state,
                failed: BTreeMap::new(),
                told: BTreeMap::new(),
                stranded: BTreeSet::new(),
                inherited,
                serves: false,
                resumed: BTreeMap::new(),
                ticked: None,
            }),
        })
    }

    /// What comes before anybody is served: under the owner's hold each wake that an earlier ringer left is asked to end, and one
    /// that runs past [`WAKE_LIMIT`] is killed. It tells nobody: the first tick does, and ends the records of those that are gone.
    pub fn begin(&self) -> Result<(), StateError> {
        self.stop_left(&mut self.kept());
        match self.staff.read().held() {
            Some(true) => self.end_wakes(),
            Some(false) | None => Ok(()),
        }
    }

    /// Whether a wake of `member` is claimed or runs. A tick that claims one meanwhile is waited for: who wrote down before
    /// that the chat is exchanged knows by the answer that no wake comes any more.
    pub fn wakes(&self, member: &str) -> bool {
        let kept = self.kept();
        kept.state.wakes.keys().any(|one| one.as_str() == member)
    }

    /// One tick over `due`, the last answer on what is due, none when there was none. It first ends the record of
    /// each wake an earlier ringer left whose claude no longer runs. Under the owner's hold it then ends the wakes that
    /// run and does nothing else. With no roster read it does nothing else either, so it neither wakes a member a hold
    /// may cover nor ends a wake no hold covers, and with no session records read it wakes no member whose session may
    /// run. Otherwise it rings each due member's live session or launcher for the
    /// messages it was not yet rung for, and claims a wake for each down Claude member with messages it was not yet
    /// woken for, while fewer than [`WAKES_AT_ONCE`] run. One whose chat goes on in the wake's conversation is called
    /// in place of the wake, as long as a call can start it. An overdue notice wakes a down member that takes work, and
    /// rings no live session. A live session that sits idle on what it was rung for is rung a second time, and then the
    /// messages' senders are told; one idle after a turn its plan's limit ended is told to go on once the plan answers.
    /// Both wait [`IDLE_LIMIT`], which the loop's minute tick finds past. It reads the staff once, and the cuts once a
    /// member it would wake is down, however many members are due. One that panics leaves the state as it was saved last, so
    /// the next one claims anew what it had claimed.
    pub fn tick(&self, due: Option<&DueSet>) -> Result<Tick, TickError> {
        let ticked = panic::catch_unwind(AssertUnwindSafe(|| self.ticks(due)));
        match ticked {
            Ok(tick) => Ok(tick?),
            Err(_) => {
                let mut kept = self.kept();
                kept.state = kept.file.state().clone();
                Err(TickError::Panicked)
            }
        }
    }

    fn ticks(&self, due: Option<&DueSet>) -> Result<Tick, StateError> {
        self.kept().ticked = Some(self.clock.now());
        self.settle();
        let staff = self.staff.read();
        match staff.held() {
            Some(false) => {}
            Some(true) => {
                self.end_wakes()?;
                return Ok(Tick::default());
            }
            None => return Ok(Tick::default()),
        }
        let Some(set) = due else {
            return Ok(Tick::default());
        };
        let records = match self.processes.records() {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(%error, "co_watch::ring: nobody is rung or woken");
                return Ok(Tick::default());
            }
        };
        let cuts = OnceCell::new();
        let mut tick = Tick::default();
        let mut found = Vec::new();
        let mut unheard = Vec::new();
        let mut kept = self.kept();
        let serves = std::mem::take(&mut kept.serves);
        kept.state.note(
            &records,
            self.clock.now(),
            |record| self.processes.alive(record),
            |member| staff.is_member(member) && staff.is_claude(member),
        );
        self.expire_calls(&mut kept);
        for Owed {
            name,
            session,
            ids,
            overdue,
        } in Owed::all(set, &*staff)
        {
            let name = name.clone();
            if !staff.is_member(session) {
                kept.strand(&mut tick, name, "it has no session on the staff");
                continue;
            }
            if staff.off(session) {
                continue;
            }
            let member = session.clone();
            if kept.state.wakes.contains_key(&member) {
                continue;
            }
            if !staff.is_claude(&member) {
                let summons = ids.iter().filter(|p| p.summons).map(|p| p.id).collect();
                let call = Call {
                    member: &member,
                    ids: summons,
                    again: false,
                };
                self.ring(&mut kept, &mut tick, call);
                continue;
            }
            let ids: Vec<MessageId> = ids.iter().map(|p| p.id).collect();
            let mut wakes = ids.clone();
            wakes.extend(overdue);
            kept.state.prune(&member, &wakes);
            let last = kept.state.resumed.get(&member).cloned();
            let resumed = staff.current(&member, last.as_ref());
            // One without a transcript has no folder yet, which its wakes take from the last one's until it has.
            let has_folder = |current: &SessionId| {
                resumed != last && self.processes.folder(current).is_some()
            };
            if let Some(current) = resumed.clone().filter(has_folder) {
                kept.state.resumed.insert(member.clone(), current);
            }
            if self.live(&records, &member, resumed.as_ref()) {
                let idle = self.idle(&records, &member, resumed.as_ref());
                let limited = idle.as_ref().is_some_and(|idle| self.limited(idle));
                let too_long = idle.is_some_and(|idle| idle.too_long(self.clock.now()));
                if too_long && !limited {
                    unheard.extend(self.unheard(&mut kept, &mut tick, &member, &ids));
                }
                let call = Call {
                    member: &member,
                    ids,
                    again: serves && limited,
                };
                self.ring(&mut kept, &mut tick, call);
                continue;
            }
            if staff.is_exchanging(&member) {
                continue;
            }
            let woken: BTreeSet<MessageId> = kept
                .state
                .woken
                .get(&member)
                .into_iter()
                .flatten()
                .copied()
                .collect();
            wakes.sort_unstable();
            let fresh: Vec<MessageId> =
                wakes.into_iter().filter(|id| !woken.contains(id)).collect();
            let failed = kept.failed.get(&member);
            let called = kept.state.called.get(&member);
            if fresh.is_empty()
                || called.is_some_and(|called| called.waits(self.clock.now()))
                || cuts.get_or_init(|| self.processes.cuts()).cut(&member)
                || failed.is_some_and(|at| self.clock.now().duration_since(*at) < RETRY)
            {
                continue;
            }
            let Some(claude) = resumed else {
                kept.strand(&mut tick, name, "no conversation of it is known");
                continue;
            };
            // A conversation that ended before its first turn has no transcript to resume.
            let begun = self.processes.folder(&claude);
            let empty = begun.is_none();
            let left = last.as_ref().filter(|last| **last != claude);
            let named = || begun.or_else(|| self.processes.folder(left?));
            let Some(cwd) = staff.folder(&member).or_else(named) else {
                kept.strand(&mut tick, name, "its conversation has no folder");
                continue;
            };
            kept.stranded.remove(&name);
            found.push(Found {
                late: !fresh.iter().any(|id| ids.contains(id)),
                oldest: fresh[0],
                chat: !empty && kept.state.chats.get(&member) == Some(&claude),
                wake: Wake {
                    member,
                    claude,
                    empty,
                    cwd,
                    unread: fresh,
                },
            });
        }
        found.sort_by_key(|f| (f.late, f.oldest));
        for Found { wake, chat, .. } in found {
            let now = self.clock.now();
            let starting = kept.state.called.values().filter(|one| one.starts(now));
            if kept.state.wakes.len() + starting.count() >= WAKES_AT_ONCE {
                break;
            }
            if chat && self.call(&mut kept, &records, &*staff, &wake.member) {
                continue;
            }
            kept.state.leaves(&wake);
            kept.state.wakes.insert(
                wake.member.clone(),
                Waking {
                    unread: wake.unread.clone(),
                    claude: wake.claude.clone(),
                    empty: wake.empty,
                    cwd: wake.cwd.clone(),
                    held: false,
                    held_at: None,
                    pid: None,
                    proc_start: None,
                    at: None,
                    stopped: false,
                },
            );
            let woken = kept.state.woken.entry(wake.member.clone()).or_default();
            woken.extend(wake.unread.iter().copied());
            tick.wakes.push(wake);
        }
        let stopped = if serves {
            self.stopped(&*staff, &kept, &records, &set.due)
        } else {
            Vec::new()
        };
        let uncalled = self.uncalled(&mut kept, &records, &*staff);
        if let Err(error) = kept.save() {
            for wake in &tick.wakes {
                kept.forget(wake);
                kept.release(&wake.member);
            }
            return Err(error);
        }
        drop(kept);
        let tells = || {
            for ask in unheard {
                self.tell_senders(&ask);
            }
            for (member, since) in stopped {
                self.go_on(&member, since);
            }
            for chat in uncalled {
                self.tell_uncalled(&chat);
            }
        };
        // The wakes are claimed and saved: they start whatever becomes of a word to others.
        if panic::catch_unwind(AssertUnwindSafe(tells)).is_err() {
            tracing::error!(
                "co_watch::ring: a notice panicked; a later tick tells what is left"
            );
        }
        Ok(tick)
    }

    /// Takes the next step for `member`, whose live session sits idle with `ids` unread, once [`IDLE_LIMIT`] passed
    /// since the last one: rings it a second time, and then names the messages whose senders are to be told. Only
    /// messages it was rung for count; [`Ringer::ring`] rings it for any other.
    fn unheard(
        &self,
        kept: &mut Kept,
        tick: &mut Tick,
        member: &CompanySession,
        ids: &[MessageId],
    ) -> Option<UnheardOf> {
        let now = self.clock.now();
        let rung = kept.state.rung.get_mut(member)?;
        let untold = |id: &&MessageId| rung.ids.contains(id) && !rung.told.contains(id);
        let waiting: Vec<MessageId> = ids.iter().filter(untold).copied().collect();
        if waiting.is_empty()
            || now.duration_since(Timestamp::from(rung.at?)) < IDLE_LIMIT
        {
            return None;
        }
        match rung.step {
            Step::Rung => {
                (rung.at, rung.step) = (Some(At::from(now)), Step::Again);
                rung.missed = !self.doorbell.ring(member);
                if !rung.missed {
                    tick.rung.push(member.clone());
                    tracing::info!(
                        member = member.as_str(),
                        "co_watch::ring: rung a second time: it sits idle on what it was rung for"
                    );
                }
                None
            }
            Step::Again => Some(UnheardOf {
                member: member.clone(),
                ids: waiting,
            }),
            Step::Told => None,
        }
    }

    /// The members with nothing due whose live session sat idle for [`IDLE_LIMIT`] after a turn their plan's limit
    /// ended, each with since when, but for the stops told already. One with a message due is rung for it instead.
    fn stopped(
        &self,
        staff: &dyn Staffed,
        kept: &Kept,
        records: &Sessions,
        due: &[Due],
    ) -> Vec<(CompanySession, Timestamp)> {
        let owed: BTreeSet<&CompanySession> =
            due.iter().map(|due| &due.session).collect();
        kept.state
            .resumed
            .iter()
            .filter(|(member, _)| {
                !owed.contains(member)
                    && !kept.state.wakes.contains_key(*member)
                    && staff.is_member(member)
                    && staff.is_claude(member)
            })
            .filter_map(|(member, conversation)| {
                let idle = self.idle(records, member, Some(conversation))?;
                let since = idle
                    .since
                    .filter(|since| kept.resumed.get(member) != Some(since))?;
                (idle.too_long(self.clock.now()) && self.limited(&idle))
                    .then(|| (member.clone(), since))
            })
            .collect()
    }

    /// Runs a wake [`Ringer::tick`] claimed, to its end, and records how it ended. Right before the launch it reads
    /// again whether the member's session came up and whether the owner's hold stands, and launches nothing if so. A
    /// failed wake forgets its messages, which wake the member again after [`RETRY`]; a cut one, or one that launched
    /// nothing, at once, unless its session runs and is rung for them. A wake that launched is handed over to its
    /// member's session that runs now, if one does, however it ended; one that answered tells the managers of a
    /// context past the size it is compacted at. `saved` is called once the launched claude's pid is saved: a tick from then on
    /// finds it, so one must follow for a hold that came before.
    pub fn run(&self, wake: &Wake, saved: &dyn Fn()) -> Result<Ran, StateError> {
        if let Some(why) = self.left(wake) {
            let mut kept = self.kept();
            kept.forget(wake);
            kept.release(&wake.member);
            kept.save()?;
            return Ok(Ran::Left(why));
        }
        let mut launched = |pid: u32| -> io::Result<()> {
            let started = self.processes.started(pid);
            let mut kept = self.kept();
            if let Some(waking) = kept.state.wakes.get_mut(&wake.member) {
                (waking.pid, waking.proc_start) = (Some(pid), started);
                waking.at = Some(At::from(self.clock.now()));
            }
            kept.save().map_err(io::Error::other)?;
            drop(kept);
            saved();
            Ok(())
        };
        let ended = self.waker.launch(wake, &mut launched);
        let since = self
            .kept()
            .state
            .wakes
            .get(&wake.member)
            .and_then(|waking| waking.at);
        self.ended(wake, since, ended)
    }

    /// Records that `wake`, claimed or launched at `since`, `ended`: hands it over before its record ends, and tells of
    /// its size or its failure after. One whose end is not saved ends all the same.
    fn ended(
        &self,
        wake: &Wake,
        since: Option<At>,
        ended: Result<Option<SessionId>, WakeEnd>,
    ) -> Result<Ran, StateError> {
        self.hand_over(wake, since);
        let continued = matches!(ended, Ok(Some(_)));
        let mut kept = self.kept();
        let (held, now) = (kept.held(&wake.member), self.clock.now());
        let ran = kept.end(wake, ended, now);
        let news = match &ran {
            Ran::Ended(WakeEnd::Failed(why)) if !held && kept.tells(why, now) => {
                Some(why.clone())
            }
            _ => None,
        };
        let saved = kept.save();
        drop(kept);
        if continued {
            self.sized(&wake.member);
        }
        if let Some(why) = news {
            self.unwoken(&wake.member, &why);
        }
        saved.map(|_| ran)
    }

    /// The next time a timed rule changes what a tick does: a failed wake's retry, a running wake's time limit, the end
    /// of a called chat's time to start and of the wait after its call, the kill of a wake the owner's hold asked to end.
    /// One that came since the last tick began is due now; one before it was answered by that tick. None while no such
    /// time is left.
    pub fn next(&self) -> Option<Timestamp> {
        let (ticked, timed): (Option<Timestamp>, Vec<Timestamp>) = {
            let kept = self.kept();
            let retries = kept
                .failed
                .values()
                .filter_map(|at| at.checked_add(RETRY).ok());
            let limits = kept.state.wakes.values().filter_map(|waking| {
                Timestamp::from(waking.at?).checked_add(WAKE_LIMIT).ok()
            });
            let kills = kept.state.wakes.values().filter_map(|waking| {
                Timestamp::from(waking.held_at?)
                    .checked_add(HOLD_GRACE)
                    .ok()
            });
            let calls = kept.state.called.values().flat_map(Called::ends);
            (
                kept.ticked,
                retries.chain(limits).chain(kills).chain(calls).collect(),
            )
        };
        timed
            .into_iter()
            .filter(|at| ticked.is_none_or(|ticked| *at > ticked))
            .min()
    }

    /// The claude of each wake an earlier ringer left that still runs, by pid and start time: its exit settles the
    /// wake.
    pub fn adopted(&self) -> Vec<(u32, String)> {
        let kept = self.kept();
        kept.state
            .wakes
            .iter()
            .filter(|(member, waking)| {
                kept.inherited.contains(*member) && self.runs(waking)
            })
            .filter_map(|(_, waking)| Some((waking.pid?, waking.proc_start.clone()?)))
            .collect()
    }

    /// Ends the record of each wake an earlier ringer claimed or launched before it stopped, once
    /// its claude does not run, and kills one whose claude runs past [`WAKE_LIMIT`]. One never launched wakes its
    /// member again at once; one killed fails; any other ends as its transcript says ([`Waker::ended`]). Each is
    /// handed over and sized as [`Ringer::run`] does, before its record ends, so a ringer that stops between them
    /// hands it over again rather than never.
    fn settle(&self) {
        let gone = self.stop_left(&mut self.kept());
        for (member, waking) in gone {
            let wake = waking.wake(member);
            let ended = if waking.pid.is_none() {
                Err(WakeEnd::Cut(UNLAUNCHED.to_owned()))
            } else if waking.stopped {
                Err(WakeEnd::Failed(STOPPED.to_owned()))
            } else {
                self.waker.ended(&wake.member)
            };
            let member = wake.member.as_str();
            // Saved here, as the tick may end before its own save.
            match self.ended(&wake, waking.at, ended) {
                Ok(ran) => tracing::info!(
                    member,
                    ?ran,
                    "co_watch::ring: an earlier ringer's wake ended"
                ),
                Err(error) => {
                    tracing::warn!(member, %error, "co_watch::ring: the earlier wake's end was not saved");
                }
            }
        }
    }

    /// Kills each claude an earlier ringer left that runs past [`WAKE_LIMIT`], once its stop is saved, and answers
    /// the wakes that ringer left whose claude no longer runs.
    fn stop_left(&self, kept: &mut Kept) -> Vec<(CompanySession, Waking)> {
        let now = self.clock.now();
        let mut gone = Vec::new();
        let mut stopping = Vec::new();
        for (member, waking) in &mut kept.state.wakes {
            if !kept.inherited.contains(member) {
                continue;
            }
            if !self.runs(waking) {
                gone.push((member.clone(), waking.clone()));
                continue;
            }
            let past = waking
                .at
                .is_some_and(|at| now.duration_since(Timestamp::from(at)) >= WAKE_LIMIT);
            if let Some(pid) = waking.pid.filter(|_| past) {
                waking.stopped = true;
                stopping.push((member.clone(), pid));
            }
        }
        // The stop is saved before the kill, so a ringer that ends between them still fails the wake.
        if !stopping.is_empty()
            && let Err(error) = kept.save()
        {
            tracing::warn!(%error, "co_watch::ring: no wake past its time limit is killed until its stop is saved");
            stopping.clear();
        }
        for (member, pid) in stopping {
            tracing::warn!(
                member = member.as_str(),
                pid,
                "co_watch::ring: killing a wake past its time limit"
            );
            if let Err(error) = self.processes.end(pid, true) {
                tracing::warn!(member = member.as_str(), pid, %error, "co_watch::ring: the wake did not end");
            }
        }
        gone
    }

    /// Whether `waking`'s claude runs: its pid is alive and started when the wake recorded.
    fn runs(&self, waking: &Waking) -> bool {
        let (Some(pid), Some(started)) = (waking.pid, waking.proc_start.as_deref())
        else {
            return false;
        };
        self.processes.started(pid).as_deref() == Some(started)
    }

    /// Why a claimed wake must launch nothing now, if it must not.
    fn left(&self, wake: &Wake) -> Option<&'static str> {
        match self.processes.records() {
            Ok(records) if self.live(&records, &wake.member, Some(&wake.claude)) => {
                return Some(LIVE)
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(member = wake.member.as_str(), %error, "co_watch::ring: the wake launches nothing");
                return Some(UNLISTED);
            }
        }
        match self.staff.read().held() {
            Some(false) => None,
            Some(true) => Some(&HELD),
            None => Some(UNREAD),
        }
    }

    /// Under the owner's hold, ends each wake whose claude still runs: asked to end at the first tick, killed at the
    /// first one [`HOLD_GRACE`] or more after the ask. The lift wakes the member again.
    fn end_wakes(&self) -> Result<(), StateError> {
        let now = self.clock.now();
        let mut kept = self.kept();
        let mut ending = Vec::new();
        for (member, waking) in &mut kept.state.wakes {
            let Some(pid) = waking.pid.filter(|_| self.runs(waking)) else {
                continue;
            };
            if !waking.held {
                (waking.held, waking.held_at) = (true, Some(At::from(now)));
                ending.push((member.clone(), pid, false));
            } else if waking
                .held_at
                .is_none_or(|at| now.duration_since(Timestamp::from(at)) >= HOLD_GRACE)
            {
                ending.push((member.clone(), pid, true));
            }
        }
        kept.save()?;
        drop(kept);
        for (member, pid, hard) in ending {
            tracing::warn!(
                member = member.as_str(),
                pid,
                hard,
                "co_watch::ring: ending a wake, the owner's hold stands"
            );
            if let Err(error) = self.processes.end(pid, hard) {
                tracing::warn!(member = member.as_str(), pid, %error, "co_watch::ring: the wake did not end");
            }
        }
        Ok(())
    }

    /// Rings the call's member for its messages unless it already heard every one of them. A ring that nothing listened
    /// for is written down too, and made again at each tick.
    fn ring(&self, kept: &mut Kept, tick: &mut Tick, call: Call<'_>) {
        let Call { member, ids, again } = call;
        if ids.is_empty() {
            return;
        }
        let last = kept.state.rung.get(member).filter(|_| !again);
        if last.is_some_and(|rung| {
            !rung.missed && ids.iter().all(|id| rung.ids.contains(id))
        }) {
            return;
        }
        if again {
            tracing::info!(
                member = member.as_str(),
                "co_watch::ring: rung again: its last turn ended on the plan's limit, and the plan answers now"
            );
        }
        let heard = self.doorbell.ring(member);
        if !heard && last.is_none_or(|rung| !rung.missed) {
            tracing::info!(
                member = member.as_str(),
                "co_watch::ring: nothing listens for the ring: each tick rings again until it is heard"
            );
        }
        let now = At::from(self.clock.now());
        let rung = match kept.state.rung.remove(member).filter(|_| !again) {
            Some(last) => last.more(ids, now, heard),
            None => Rung::first(ids, now, heard),
        };
        kept.state.rung.insert(member.clone(), rung);
        if heard {
            tick.rung.push(member.clone());
        }
    }

    /// `member`'s live session between turns; none while one of its live processes runs a turn, or none lives.
    fn idle(
        &self,
        records: &Sessions,
        member: &CompanySession,
        resumed: Option<&SessionId>,
    ) -> Option<Idle> {
        let live = self.living(records, member, resumed);
        if live.is_empty() || live.iter().any(|record| record.busy()) {
            return None;
        }
        let since: Option<Vec<Timestamp>> = live
            .iter()
            .map(|record| Timestamp::from_millisecond(record.updated_at?).ok())
            .collect();
        Some(Idle {
            since: since.and_then(|since| since.into_iter().max()),
            conversations: live
                .iter()
                .filter_map(|record| record.session_id.as_deref()?.parse().ok())
                .collect(),
        })
    }

    /// Whether the last turn of a session now `idle` ended on its plan's usage limit.
    fn limited(&self, idle: &Idle) -> bool {
        idle.conversations
            .iter()
            .any(|conversation| self.processes.limited(conversation))
    }

    /// Whether a live process runs `member`'s session.
    fn live(
        &self,
        records: &Sessions,
        member: &CompanySession,
        resumed: Option<&SessionId>,
    ) -> bool {
        !self.living(records, member, resumed).is_empty()
    }

    /// The live processes that run `member`'s session: under its own id, or in `resumed`, the conversation the ringer
    /// keeps as its last.
    fn living<'r>(
        &self,
        records: &'r Sessions,
        member: &CompanySession,
        resumed: Option<&SessionId>,
    ) -> Vec<&'r SessionRecord> {
        let resumed = resumed.map(SessionId::to_string);
        let (mut mine, _) = records.of(member.as_str(), resumed.as_deref(), None);
        mine.retain(|record| self.processes.alive(record));
        mine
    }

    /// Notes that a member's turn ended normally since the last tick: the next
    /// tick rings again each live session idle after a turn its plan's limit ended.
    pub fn serves(&self) {
        self.kept().serves = true;
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().whole()
    }
}

impl Kept {
    /// Names `name` stranded the first time this ringer finds it so since it was last found wakeable.
    fn strand(&mut self, tick: &mut Tick, name: MemberName, why: &'static str) {
        if self.stranded.insert(name.clone()) {
            tracing::warn!(
                member = name.as_str(),
                why,
                "co_watch::ring: no wake reaches this member"
            );
            tick.stranded.push((name, why));
        }
    }

    /// Whether the owner's hold asked the member's wake to end.
    fn held(&self, member: &CompanySession) -> bool {
        self.state
            .wakes
            .get(member)
            .is_some_and(|waking| waking.held)
    }

    /// Whether a wake that failed at `now` because of `why` is news to the leads: the first one, or the first after
    /// [`OVER`] without one. It counts as told from here on, so of wakes that fail together one is told.
    fn tells(&mut self, why: &str, now: Timestamp) -> bool {
        self.told.retain(|_, last| now.duration_since(*last) < OVER);
        self.told.insert(why.to_owned(), now).is_none()
    }

    /// Records how `wake` ended and drops its claim. One that answered counts its messages woken; one that ended
    /// otherwise forgets them, and its member waits [`RETRY`] after a failure the owner's hold did not cause.
    fn end(
        &mut self,
        wake: &Wake,
        ended: Result<Option<SessionId>, WakeEnd>,
        now: Timestamp,
    ) -> Ran {
        let held = self.held(&wake.member);
        let is_elsewhere =
            matches!(&ended, Ok(Some(continued)) if *continued != wake.claude);
        // However it ended, the history that the chat opens may lie there again. The chat is called only where it does.
        if wake.empty
            && !is_elsewhere
            && self.state.chats.get(&wake.member) == Some(&wake.claude)
        {
            self.state.called.remove(&wake.member);
        }
        let ran = match ended {
            Ok(continued) => {
                self.failed.remove(&wake.member);
                if let Some(continued) = continued.filter(|c| *c != wake.claude) {
                    tracing::info!(
                        member = wake.member.as_str(),
                        resumed = %wake.claude,
                        continued = %continued,
                        "co_watch::ring: the wake continued in another conversation, which its member's next wake resumes"
                    );
                    self.state.resumed.insert(wake.member.clone(), continued);
                }
                Ran::Woke
            }
            Err(end) => {
                self.forget(wake);
                if let WakeEnd::Failed(why) = &end
                    && !held
                {
                    tracing::warn!(
                        member = wake.member.as_str(),
                        why,
                        "co_watch::ring: the wake failed; the member's messages wake it again after a wait"
                    );
                    self.failed.insert(wake.member.clone(), now);
                }
                Ran::Ended(end)
            }
        };
        self.release(&wake.member);
        ran
    }

    /// Drops `member`'s claim: no wake of it runs any more.
    fn release(&mut self, member: &CompanySession) {
        self.state.wakes.remove(member);
        self.inherited.remove(member);
    }

    /// Unrecords the messages `wake` was claimed for, so they wake its member again.
    fn forget(&mut self, wake: &Wake) {
        if let Some(woken) = self.state.woken.get_mut(&wake.member) {
            let claimed: BTreeSet<&MessageId> = wake.unread.iter().collect();
            woken.retain(|id| !claimed.contains(id));
        }
    }

    /// Saves the state, as a whole-file replace, when it changed.
    fn save(&mut self) -> Result<bool, StateError> {
        self.file.save(&self.state)
    }
}
