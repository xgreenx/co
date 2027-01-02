//! What the daemon's `msg.wait` and `msg.prompt` read beyond the mailroom: the owner's hold from the
//! roster, a member's quiet window from its roles, a person's stop from the members' transcripts, and a watcher's wake
//! from the environment of the member's live claude.

use std::{
    cell::OnceCell,
    collections::{
        BTreeSet,
        HashMap,
    },
    fmt,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::{
        Duration,
        Instant,
        SystemTime,
    },
};

use co_core::{
    Clock,
    CompanySession,
    Home,
    MANAGER,
    Presence,
    Refusal,
    SessionRecord,
    SessionRecords,
    Sessions,
    SessionsError,
};
use co_messages::{
    door::Chats,
    members::{
        KeptStaff,
        Members,
    },
    messages::{
        HELD,
        WATCHER,
        record::Sent,
    },
    msg::{
        asleep::Sleepers,
        held::Present,
        prompt::SLOW_POST,
        stands::Stops,
        wait::{
            Heard,
            Hearing,
        },
    },
};
use co_session::{
    conversation::{
        Conversations,
        Reads,
    },
    cuts::{
        Cuts,
        Spent,
        Stopped,
    },
    prompt::Prompted,
    session::SessionId,
    transcript::Transcript,
    typed::Typed,
};
use co_staff::wakes::Wakes;
use co_watch::{
    cacheends::Idling,
    ring::RingState,
    state::StateError,
};
use thiserror::Error;

use super::chat::Chat;
use crate::cmd::counted::Counted;

/// A person's stop of a member, as one look judged it.
enum Stop {
    /// None stands.
    Free,
    /// One stands, with the company that names the members it names.
    Stands(Stopped, Arc<Members>),
    /// It cannot be told: a fact it is judged from does not read.
    Unread(Untold),
}

impl Stop {
    /// What it says of itself, each member named as the directory names it; none while none stands.
    fn line(self) -> Option<String> {
        match self {
            Stop::Free => None,
            Stop::Unread(why) => Some(Stopped::unread(why)),
            Stop::Stands(stopped, company) => {
                Some(stopped.line(|one| company.directory.label(one).to_owned()))
            }
        }
    }
}

/// Why a person's stop cannot be told.
#[derive(Debug, Error)]
enum Untold {
    /// The store in this folder does not read.
    #[error("the store {} does not read", .0.display())]
    Store(PathBuf),
    /// The ringer's state does not read.
    #[error(transparent)]
    Ringer(#[from] StateError),
    /// The session records do not read.
    #[error("{0}")]
    Sessions(String),
}

/// How long each part of one judgement of a person's stop took, so the daemon's log names the part that held a slow
/// one.
struct StopParts {
    /// When the judgement began.
    began: Instant,
    /// When the last part timed ended.
    mark: Instant,
    /// The ringer's state, and each counted member's current session in it.
    ring: Duration,
    /// The staff the cuts are judged over.
    staff: Duration,
    /// What the judgement read of the transcripts.
    spent: Spent,
}

impl StopParts {
    /// Parts timed from now.
    fn start() -> StopParts {
        let now = Instant::now();
        StopParts {
            began: now,
            mark: now,
            ring: Duration::ZERO,
            staff: Duration::ZERO,
            spent: Spent::default(),
        }
    }

    /// The time since the last part ended, which ends this part now.
    fn lap(&mut self) -> Duration {
        let now = Instant::now();
        let took = now.saturating_duration_since(self.mark);
        self.mark = now;
        took
    }

    /// One line for the judgement of `member`'s stop, with each part's time: at info when slower than [`SLOW_POST`],
    /// else at debug.
    fn log(&self, member: &CompanySession) {
        let took = self.began.elapsed();
        if took > SLOW_POST {
            tracing::info!(%member, ?took, parts = %self, "co daemon: a stop was judged slowly");
        } else {
            tracing::debug!(%member, ?took, parts = %self, "co daemon: judged a stop");
        }
    }
}

impl fmt::Display for StopParts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ring {:?}, staff {:?}, {}",
            self.ring, self.staff, self.spent
        )
    }
}

/// A wait's hearing over the company's store, Claude Code's session records and transcripts, and the watcher's
/// state. A fact it cannot read keeps the member from its mail, with a warning naming the file.
pub struct StoreHearing {
    staff: Arc<KeptStaff>,
    records: SessionRecords,
    /// Claude Code's projects folder, which holds every session's transcript.
    projects: PathBuf,
    /// The ringer's `ring.json`, which names the Claude conversation each member last ran in, and each wake it runs.
    ringer: PathBuf,
    /// The `co` command a summons names, by which a transcript's own lines are told apart.
    co: String,
    clock: Arc<dyn Clock + Send + Sync>,
    /// What earlier looks read of the transcripts, so a look reads only what grew since.
    reads: Reads,
    /// The wakes the session records' processes run, each process's environment read once.
    wakes: Wakes,
    /// Which members sleep; none outside the daemon, where nobody is told to.
    sleepers: Option<Sleepers>,
}

impl StoreHearing {
    /// The hearing of the company whose members `staff` keeps, for the user whose home is `home`.
    pub fn of(
        home: &Home,
        staff: Arc<KeptStaff>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> StoreHearing {
        StoreHearing {
            staff,
            records: SessionRecords(home.claude_sessions()),
            projects: home.claude_projects(),
            ringer: RingState::file(home),
            co: home.co().to_string_lossy().into_owned(),
            clock,
            reads: Reads::default(),
            wakes: Wakes::default(),
            sleepers: None,
        }
    }

    /// The hearing with `reads` as what earlier looks read of the transcripts, as [`StoreHearing::save`] left them, the
    /// read-state of transcripts long silent or gone let go at once, so a daemon does not carry it from the file.
    pub fn keeping(self, reads: Reads) -> StoreHearing {
        reads.forget_stale(SystemTime::from(self.clock.now()));
        StoreHearing { reads, ..self }
    }

    /// The hearing with `sleepers` to tell which members sleep.
    pub fn knowing(self, sleepers: Sleepers) -> StoreHearing {
        StoreHearing {
            sleepers: Some(sleepers),
            ..self
        }
    }

    /// Saves what its looks read of the transcripts to `file`, for the next daemon to keep, the read-state of
    /// transcripts long silent or gone let go first, so the file does not grow without bound.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        self.reads.forget_stale(SystemTime::from(self.clock.now()));
        self.reads.save(file)
    }

    /// The members and the roster as the store holds them now, so a hold reaches every wait at its next look; none,
    /// with a warning, when either does not read.
    fn company(&self) -> Option<Arc<Members>> {
        match self.staff.members() {
            Ok(members) => Some(Arc::new(members)),
            Err(why) => {
                tracing::warn!(
                    "co daemon: msg.wait hears nothing: the store {} does not read: {why}",
                    self.staff.root().display()
                );
                None
            }
        }
    }

    /// Whether a watcher's wake of `member` runs now, by the environment its claude started with, among `records`'
    /// processes.
    fn waking(&self, member: &CompanySession, records: &Sessions) -> bool {
        self.wakes.runs(member.as_str(), records)
    }

    /// What `msg.stands` says of a person's stop of `member`: the stop's line, each member named as the
    /// directory names it; a line saying so when the stop cannot be read; none while no stop stands.
    pub fn stop_line(&self, member: &CompanySession) -> Option<String> {
        self.stop(member).line()
    }

    /// The same line, also of a stop of this moment, of which nobody can tell yet whether the whole staff was cut with it.
    pub fn newest_stop_line(&self, member: &CompanySession) -> Option<String> {
        let settled = SystemTime::from(self.clock.now()) + Cuts::SETTLE;
        self.stop_in(self.company(), self.records.all().as_ref(), member, settled)
            .line()
    }

    /// When a person's stop of `member`, named `name`, began, or the prompt of unknown origin came that has it wait after
    /// a cut; none while neither holds it. Refused while it cannot be
    /// told, and while its conversations cannot be read at all, which no lift ends.
    pub fn stop_began(
        &self,
        member: &CompanySession,
        name: &str,
    ) -> Result<Option<SystemTime>, Refusal> {
        match self.stop(member) {
            Stop::Free => self.unknown_since(member, name),
            Stop::Stands(
                Stopped::By { at, .. } | Stopped::Unread { at: Some(at), .. },
                _,
            ) => Ok(Some(at)),
            Stop::Stands(Stopped::Unread { at: None, why }, _) => {
                Err(Refusal::new(format!(
                    "{name}'s conversations cannot be read ({why}): lift it once they read"
                )))
            }
            Stop::Unread(why) => Err(Self::untold(name, &why)),
        }
    }

    /// When the prompt of unknown origin came that has `member`, named `name`, wait after a cut.
    fn unknown_since(
        &self,
        member: &CompanySession,
        name: &str,
    ) -> Result<Option<SystemTime>, Refusal> {
        let now = SystemTime::from(self.clock.now());
        let since = |cuts: &Cuts<'_>| cuts.held_since(member.as_str());
        let found = self.judged_in(
            self.company(),
            self.records.all().as_ref(),
            member,
            now,
            since,
        );
        found
            .map(|(since, _)| since)
            .map_err(|why| Self::untold(name, &why))
    }

    /// The refusal where nobody can tell what holds the member `name`.
    fn untold(name: &str, why: &Untold) -> Refusal {
        Refusal::new(format!(
            "cannot tell whether a stop of {name} stands: {why}"
        ))
    }

    /// The conversations that the session of `member` left for an empty one.
    pub fn left(&self, member: &str) -> Result<BTreeSet<String>, Refusal> {
        let staff = self.staff.members()?;
        let running = staff.roster.running.get(member);
        Ok(running
            .map(|running| running.ended.clone())
            .unwrap_or_default())
    }

    /// What a person typed into `member`'s current Claude conversation, oldest first, each prompt once: the whole of
    /// its transcript and of those an app restart continued.
    pub fn typed(&self, member: &str) -> Result<Vec<Prompted>, Refusal> {
        let Some(conversations) = self.conversations(member)? else {
            return Ok(Vec::new());
        };
        let typed = Typed::past(conversations.transcripts(), &HashMap::new(), &self.co)
            .map_err(|error| {
            Refusal::new(format!("your conversation does not read: {error}"))
        })?;
        Ok(typed.prompts)
    }

    /// `member`'s chat: the conversation it is in and those it left for an empty one. None of a transcript that is gone.
    pub fn chat(&self, member: &str) -> Result<Chat, Refusal> {
        let unread = |e: &dyn fmt::Display| {
            Refusal::new(format!("your conversation does not read: {e}"))
        };
        let mut conversations = Vec::from_iter(self.conversations(member)?);
        for left in self.left(member)? {
            let session: SessionId = left.parse().map_err(|e| unread(&e))?;
            let transcript = Transcript::of_session(&self.projects, &session)
                .map_err(|e| unread(&e))?;
            if let Some(transcript) = transcript {
                let of = Conversations::of(
                    &transcript,
                    &self.reads,
                    SystemTime::from(self.clock.now()),
                );
                conversations.push(of.map_err(|e| unread(&e))?);
            }
        }
        Chat::read(conversations, &self.co)
    }

    /// `member`'s current Claude conversation with those an app restart continued; none where no transcript holds it.
    fn conversations(&self, member: &str) -> Result<Option<Conversations>, Refusal> {
        let company = self
            .company()
            .ok_or_else(|| Refusal::of(Untold::Store(self.staff.root().to_owned())))?;
        let state = RingState::read(&self.ringer)?;
        let Some(claude) =
            state.current(&self.records.all()?, &company.directory, member)
        else {
            return Ok(None);
        };
        let unread = |e: &dyn fmt::Display| {
            Refusal::new(format!("your conversation does not read: {e}"))
        };
        let Some(transcript) =
            Transcript::of_session(&self.projects, &claude).map_err(|e| unread(&e))?
        else {
            return Ok(None);
        };
        let conversations = Conversations::of(
            &transcript,
            &self.reads,
            SystemTime::from(self.clock.now()),
        )
        .map_err(|e| unread(&e))?;
        Ok(Some(conversations))
    }

    /// A person's stop of `member`, judged over the company as it stands now.
    fn stop(&self, member: &CompanySession) -> Stop {
        let now = SystemTime::from(self.clock.now());
        self.stop_in(self.company(), self.records.all().as_ref(), member, now)
    }

    /// A person's stop of `member` as it can be told at `now`, judged over `company`'s standing members and managers, each in its current Claude
    /// session as `records` name it; unread when either did not read.
    fn stop_in(
        &self,
        company: Option<Arc<Members>>,
        records: Result<&Sessions, &SessionsError>,
        member: &CompanySession,
        now: SystemTime,
    ) -> Stop {
        let stopped = |cuts: &Cuts<'_>| cuts.stopped(member.as_str());
        match self.judged_in(company, records, member, now, stopped) {
            Ok((Some(stopped), company)) => Stop::Stands(stopped, company),
            Ok((None, _)) => Stop::Free,
            Err(why) => Stop::Unread(why),
        }
    }

    /// What `judge` finds in the cuts at `now`, over `company`'s standing members and managers, each in its current Claude
    /// session as `records` name it, with that company.
    fn judged_in<T>(
        &self,
        company: Option<Arc<Members>>,
        records: Result<&Sessions, &SessionsError>,
        member: &CompanySession,
        now: SystemTime,
        judge: impl FnOnce(&Cuts<'_>) -> T,
    ) -> Result<(T, Arc<Members>), Untold> {
        let company =
            company.ok_or_else(|| Untold::Store(self.staff.root().to_owned()))?;
        let untold = |e: &dyn fmt::Display| {
            tracing::warn!("co daemon: a stop of {member} cannot be told: {e}")
        };
        let records = records.map_err(|e| {
            untold(e);
            Untold::Sessions(e.to_string())
        })?;
        let mut parts = StopParts::start();
        let state = RingState::read(&self.ringer).inspect_err(|e| untold(e))?;
        let counted =
            Counted::of(&state, records, &company.directory, &[member.as_str()]);
        parts.ring = parts.lap();
        let staff =
            counted.staff(&company.roster, self.projects.clone(), self.co.clone());
        parts.staff = parts.lap();
        let cuts = staff.at(now, &self.reads);
        let found = judge(&cuts);
        parts.spent = cuts.spent();
        parts.log(member);
        Ok((found, company))
    }

    /// The conversation the ringer's `state` keeps as `member`'s last, as text.
    fn resumed(state: &RingState, member: &str) -> Option<String> {
        let member: CompanySession = member.parse().ok()?;
        state.resumed.get(&member).map(ToString::to_string)
    }
}

impl Hearing for StoreHearing {
    /// The members and the roster as the store holds them now, read once for the look.
    fn look(&self) -> Box<dyn Heard + '_> {
        Box::new(Look {
            hearing: self,
            company: self.company(),
            records: OnceCell::new(),
        })
    }
}

/// One look's view: the company as one read found it, none when the store did not read, the session records read
/// once at the look's first need, and the hearing for the transcripts and the processes.
struct Look<'h> {
    hearing: &'h StoreHearing,
    company: Option<Arc<Members>>,
    records: OnceCell<Result<Sessions, SessionsError>>,
}

impl Look<'_> {
    /// The session records, read at the first ask of this look.
    fn records(&self) -> Result<&Sessions, &SessionsError> {
        self.records
            .get_or_init(|| self.hearing.records.all())
            .as_ref()
    }
}

impl Heard for Look<'_> {
    /// Every message, or while the owner's hold stands the owner's, the managers' and the watcher's word of the hold
    /// alone; of a chat with a lent conversation, what reaches that; none while the store does not read.
    fn heard(&self, member: &CompanySession, sent: &Sent) -> bool {
        let Some(company) = &self.company else {
            return false;
        };
        let lent = company.roster.lent.get(member.as_str());
        if lent.is_some_and(|lent| !sent.reaches_lent(lent.at)) {
            return false;
        }
        if company.roster.full_hold().is_none() || sent.word().is_some() {
            return true;
        }
        let managers = company.directory.roles.get(MANAGER);
        managers.is_some_and(|managers| managers.contains(&sent.sender))
            || sent.sender == WATCHER && sent.text == *HELD
    }

    fn quiet(&self, member: &CompanySession) -> Duration {
        self.company
            .as_ref()
            .map(|company| company.directory.quiet(member.as_str()))
            .unwrap_or_default()
    }

    fn rushes(&self, sent: &Sent) -> bool {
        self.company
            .as_ref()
            .is_some_and(|company| sent.rushes(&company.directory))
    }

    /// A stop that stands, or one that cannot be told: the member is kept from its mail either way.
    fn stopped(&self, member: &CompanySession) -> bool {
        let now = SystemTime::from(self.hearing.clock.now());
        let (company, records) = (self.company.clone(), self.records());
        let stop = self.hearing.stop_in(company, records, member, now);
        !matches!(stop, Stop::Free)
    }

    fn asleep(&self, member: &CompanySession) -> bool {
        let sleepers = self.hearing.sleepers.as_ref().zip(self.company.as_ref());
        sleepers.is_some_and(|(sleepers, company)| {
            let one = [member.as_str()];
            !sleepers.among(&company.directory, one).is_empty()
        })
    }

    /// A wake that runs, or one that cannot be told: the member is kept from its mail either way.
    fn in_wake(&self, member: &CompanySession) -> bool {
        match self.records() {
            Ok(records) => self.hearing.waking(member, records),
            Err(error) => {
                tracing::warn!(%member, %error, "co daemon: whether a wake runs is not told");
                true
            }
        }
    }
}

impl Present for StoreHearing {
    /// The members a live session record names: by its session id, as its host, or as the Claude conversation the
    /// ringer keeps as its last.
    fn live(&self, members: &BTreeSet<String>) -> Result<BTreeSet<String>, Refusal> {
        let state = RingState::read(&self.ringer)?;
        let records = self.records.all()?;
        let live = members
            .iter()
            .filter(|member| {
                let resumed = Self::resumed(&state, member);
                let (mine, _) = records.of(member, resumed.as_deref(), None);
                mine.iter().any(|record| record.alive())
            })
            .cloned()
            .collect();
        Ok(live)
    }

    /// The members the ringer's state names a running wake for.
    fn wakes(&self) -> Result<BTreeSet<String>, Refusal> {
        let state = RingState::read(&self.ringer)?;
        Ok(state.wakes.into_keys().map(String::from).collect())
    }
}

impl Idling for StoreHearing {
    fn idle(&self, sessions: &BTreeSet<&str>) -> Result<BTreeSet<String>, Refusal> {
        let records = self.records.all()?;
        let look = self.look();
        let idles = |session: &str| {
            let works = matches!(
                records.presence(session, SessionRecord::alive, false),
                Presence::Working | Presence::Stuck
            );
            let member = session.parse::<CompanySession>();
            !works && member.is_ok_and(|member| !look.kept(&member))
        };
        let idle = sessions.iter().filter(|session| idles(session));
        Ok(idle.map(|session| (*session).to_owned()).collect())
    }
}

impl Stops for StoreHearing {
    /// [`StoreHearing::stop_line`]: `msg.stands` reads a person's stop as a wait hears it.
    fn line(&self, member: &CompanySession) -> Option<String> {
        self.stop_line(member)
    }
}

impl Chats for StoreHearing {
    fn typed(&self, member: &str) -> Result<Vec<Prompted>, Refusal> {
        StoreHearing::typed(self, member)
    }
}
