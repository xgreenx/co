//! `co msg ring`: the rings and wakes of the co daemon's messages. It waits on events: the daemon's answer once its
//! mailroom appends, a change of the staff log, a wake's end.
//! It rings each live member's socket or launcher and wakes each down member headless on a thread of its own.

use std::{
    cell::OnceCell,
    collections::{
        BTreeSet,
        HashMap,
    },
    fmt::Display,
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufRead,
        BufReader,
        Read as _,
        Seek,
        SeekFrom,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    sync::Arc,
    time::SystemTime,
};

use clap::Args;
use co_core::{
    Build,
    Clock,
    CompanySession,
    Config,
    ForWhom,
    Home,
    IfThere as _,
    Pid,
    Presence,
    Refusal,
    SessionRecord,
    SessionRecords,
    Sessions,
    SessionsError,
    StaffLimits,
    System,
    SystemClock,
    TaskId,
    Wakes,
    company::WAKE_MODEL,
    daemon::{
        Socket,
        StoreId,
        StoreKind,
        ask,
    },
};
use co_ledger::stages::{
    self,
    Stages,
    StagesRoute,
};
use co_messages::{
    members::{
        KeptStaff,
        Members,
    },
    question::RaisedRoute,
};
use co_review::{
    allowance::Bounds,
    at_rest::{
        EachMoves,
        EachMovesRoute,
    },
    fresh::{
        FreshStart,
        Tells,
    },
    holds::{
        TellsMoves,
        TellsStages,
    },
};
use co_session::{
    conversation::Reads,
    cuts,
    session::SessionId,
    summon::WAKE_LIMIT,
    transcript::Transcript,
};
use co_staff::{
    doorbell::Doorbell,
    servers::WakeServers,
    wake::Resume,
};
use co_store::{
    exchanges::Exchanges,
    fresh_reviews::FreshReviews,
    raised::{
        TaskQuestions,
        TellsQuestions,
    },
    roster::{
        self,
        Directory,
        Roster,
    },
    store::{
        CURRENT,
        ReadStore,
        Store,
    },
};
use co_sys::FileLock;
use co_watch::{
    calls::KnowsSizes,
    ring::{
        Cuts,
        Ports,
        Processes,
        RingState,
        Ringer,
        Staff,
        Staffed,
    },
    ringing::Ringing,
};
use rustix::process::{
    Pid as RawPid,
    Signal,
    kill_process_group,
};
use serde::Deserialize;

use crate::{
    cmd::{
        counted::Counted,
        hook::settings::SETTINGS,
        msg::ANSWER,
        update::Job,
    },
    wake::Resumer,
};

/// The file whose lock one ringer holds while it runs: a second ringer would take the first one's wakes for an
/// earlier ringer's.
const LOCK: &str = "ring.lock";

/// `co msg ring`: rings and wakes members for the co daemon's messages until stopped; launchd keeps it running.
#[derive(Debug, Args)]
pub struct Ring {
    /// The store whose staff it reads, such as a copy for a test; the company's `.tasks` by default.
    #[arg(long)]
    tasks: Option<PathBuf>,
}

impl Ring {
    /// Runs the ringer until the process is stopped; it returns only when it cannot start.
    pub fn run(self, build: &Build) -> Result<ExitCode, Refusal> {
        let refused = |e: &dyn Display| Refusal::new(format!("co msg ring: {e}"));
        if self.tasks.is_none() {
            Job::Ring.begin(build);
        }
        let home = Home::of_env().map_err(|e| refused(&e))?;
        let main = crate::Company::main_checkout_of(build);
        let settings = main.as_ref().ok().map(|main| main.join(SETTINGS));
        let store = Arc::new(self.store(build, main)?);
        let id = StoreId::of(store.root()).map_err(|e| refused(&e))?;
        let kind = match self.tasks {
            Some(_) => StoreKind::Copy(&home),
            None => StoreKind::Company,
        };
        let daemon = Arc::new(Socket::of(&id, kind).map_err(|e| refused(&e))?);
        // One ringer runs per home: the lock is held until the process ends.
        let lock = Ring::lock(&home)?;
        let clock = Arc::new(SystemClock);
        let servers = WakeServers::of(build).map_err(|e| refused(&e))?;
        let resume = Resume {
            co: home.co().display().to_string(),
            model: WAKE_MODEL.to_string(),
            folder: Wakes::of(&home).0,
            home: home.clone(),
            build: build.clone(),
            settings,
            servers,
            env: std::env::vars_os().collect(),
            deadline: WAKE_LIMIT.unsigned_abs(),
        };
        let given = resume.settings.as_ref();
        let given = given.map(|settings| settings.display().to_string());
        // One kept read of the store's tasks and roster serves the staff's questions and the cuts', each pass
        // reading again only the logs that changed.
        let kept = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
        let limits = build.limits().map_err(|e| refused(&e))?;
        let routing = Config::load(build).map_err(|e| refused(&e))?.routing;
        let company = Company {
            store: Arc::clone(store.reading()),
            kept: kept.clone(),
            limits,
            fresh_start: routing.fresh_start,
            fresh_reviews: FreshReviews::of(build).map_err(|e| refused(&e))?,
            build: build.clone(),
            bounds: Bounds {
                allowance: routing.allowance,
            },
            questions: Box::new(Asked(daemon.clone())),
            stages: Box::new(Asked(daemon.clone())),
            moves: Box::new(Asked(daemon.clone())),
        };
        // The owner's hold is appended to the staff log and sends the daemon nothing, so the loop hears that file
        // itself.
        let follow = [company.log()];
        let ports = Ports {
            staff: Arc::new(company),
            processes: Arc::new(Machine::of(home.clone(), kept, clock.clone())),
            waker: Arc::new(Resumer::new(resume, Arc::clone(store.reading()))),
            doorbell: Arc::new(Doorbell::of(&home)),
            clock: clock.clone(),
            daemon: daemon.clone(),
        };
        let ringer = Ringer::open(&home, ports).map_err(|e| refused(&e))?;
        let mut ringing = Ringing::start(Arc::new(ringer), daemon, clock, &follow)
            .map_err(|e| refused(&e))?;
        tracing::info!(
            store = %store.root().display(),
            settings = given,
            "co msg ring: ringing for the store's daemon"
        );
        // The ringing turns until the process ends, so the lock is never let go: it ends with the process.
        std::mem::forget(lock);
        ringing.run()
    }

    /// The store in `--tasks`, else the company's, from `main`, the main checkout `build` lies in.
    fn store(
        &self,
        build: &Build,
        main: Result<PathBuf, Refusal>,
    ) -> Result<Store, Refusal> {
        if let Some(tasks) = &self.tasks {
            return Ok(Store::folder(tasks.clone()));
        }
        crate::Company::serves_one()?;
        let config =
            Config::load(build).map_err(|e| Refusal::new(format!("co msg ring: {e}")))?;
        Ok(Store::company(&main?, &config.approvals, System::default()))
    }

    /// `home`'s ring lock, held until the returned lock goes.
    fn lock(home: &Home) -> Result<FileLock, Refusal> {
        let path = home.watcher().join(LOCK);
        let refused = |e: &dyn Display| {
            Refusal::new(format!("co msg ring: {}: {e}", path.display()))
        };
        fs::create_dir_all(home.watcher()).map_err(|e| refused(&e))?;
        let lock = FileLock::try_open(&path).map_err(|e| refused(&e))?;
        lock.ok_or_else(|| refused(&"another `co msg ring` holds it"))
    }
}

/// The staff as the store's roster and tasks say now, read again at each [`Staff::read`].
pub struct Company {
    /// The store.
    pub store: Arc<ReadStore>,
    /// Its tasks and roster as last read.
    pub kept: Arc<KeptStaff>,
    /// What each member never takes.
    pub limits: StaffLimits,
    /// Whose sessions begin an empty conversation for a row that the present one does not know.
    pub fresh_start: ForWhom,
    /// For whom reviews end one too, and how many.
    pub fresh_reviews: Option<FreshReviews>,
    /// The settings that are read again at each look: whose chats change their conversation for the one that knows their row.
    pub build: Build,
    /// What a member may hold.
    pub bounds: Bounds,
    /// The questions that rows wait for.
    pub questions: Box<dyn TellsQuestions + Send + Sync>,
    /// How far the open rows are.
    pub stages: Box<dyn TellsStages + Send + Sync>,
    /// What moves the members' rows on beside their own work.
    pub moves: Box<dyn TellsMoves + Send + Sync>,
}

/// The questions, the stages and the moves as the daemon at the socket tells them.
struct Asked(Arc<Socket>);

impl TellsQuestions for Asked {
    fn of(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        let asked = ask::<RaisedRoute>(&*self.0, &tasks.to_vec(), ANSWER);
        asked.map_err(|error| {
            Refusal::new(format!("the open questions did not read: {error}"))
        })
    }
}

impl TellsStages for Asked {
    fn stages(&self) -> Option<Stages> {
        let asked = ask::<StagesRoute>(&*self.0, &stages::Ask { task: None }, ANSWER);
        asked
            .inspect_err(|error| tracing::warn!(%error, "co_cli::cmd::msg::ring: how far the rows are did not read"))
            .ok()
    }
}

impl TellsMoves for Asked {
    fn moves(&self) -> EachMoves {
        ask::<EachMovesRoute>(&*self.0, &(), ANSWER)
            .inspect_err(|error| tracing::warn!(%error, "co_cli::cmd::msg::ring: whose rows wait for an answer or a run did not read"))
            .unwrap_or_default()
    }
}

impl Company {
    /// The staff log: the file the roster reads, where `co hold` appends the owner's hold.
    pub fn log(&self) -> PathBuf {
        self.store.root().join(roster::FOLDER).join(CURRENT)
    }
}

impl Staff for Company {
    /// The tasks and the roster as they stand; with tasks that do not read, no member is found, and the roster is read
    /// alone, so the owner's hold still ends the wakes that run.
    fn read(&self) -> Box<dyn Staffed + '_> {
        let (directory, roster) = match self.kept.members() {
            Ok(Members { directory, roster }) => (Some(directory), Some(roster)),
            Err(error) => {
                tracing::warn!(%error, "co_cli::cmd::msg::ring: the tasks did not read; no member is found");
                let roster = Roster::of(&*self.store)
                    .inspect_err(|error| tracing::warn!(%error, "co_cli::cmd::msg::ring: the roster did not read"))
                    .ok();
                (None, roster.map(Arc::new))
            }
        };
        Box::new(Read {
            directory,
            roster,
            company: self,
            awaiting: OnceCell::new(),
        })
    }
}

/// The staff as one read of the store found it: none of each that did not read.
struct Read<'c> {
    directory: Option<Arc<Directory>>,
    roster: Option<Arc<Roster>>,
    company: &'c Company,
    /// The sessions that begin an empty conversation, read when the first is asked about.
    awaiting: OnceCell<BTreeSet<String>>,
}

impl Read<'_> {
    /// The sessions that begin an empty conversation before anything new; none where the roster, the tasks or
    /// `exchange.toml` do not read.
    fn awaiting(&self) -> BTreeSet<String> {
        let Some(roster) = &self.roster else {
            return BTreeSet::new();
        };
        let Company {
            store,
            questions,
            stages,
            moves,
            bounds,
            fresh_start: served,
            fresh_reviews: reviews,
            build,
            ..
        } = &self.company;
        let exchanges = match Exchanges::of(build) {
            Ok(exchanges) => exchanges,
            Err(error) => {
                tracing::warn!(%error, "co_cli::cmd::msg::ring: whose chats are exchanged did not read; nobody begins anew");
                return BTreeSet::new();
            }
        };
        let fresh = FreshStart {
            served,
            roster,
            reviews: reviews.as_ref(),
            exchanges: exchanges.as_ref(),
        };
        let tells = Tells {
            questions: &**questions,
            stages: &**stages,
            moves: &**moves,
        };
        let due = fresh.due(store, tells, *bounds, None);
        due.inspect_err(|error| tracing::warn!(%error, "co_cli::cmd::msg::ring: who begins anew did not read"))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(session, due)| due.is_summed().then_some(session))
            .collect()
    }
}

impl Staffed for Read<'_> {
    /// A member of an open or closed task, or a standing one; with tasks that do not read, none.
    fn is_member(&self, session: &CompanySession) -> bool {
        self.directory
            .as_ref()
            .is_some_and(|directory| directory.names.contains_key(session.as_str()))
    }

    /// A roster that does not read names no member a Claude one, so no wake starts on a guess.
    fn is_claude(&self, session: &CompanySession) -> bool {
        self.roster
            .as_ref()
            .is_some_and(|roster| roster.is_claude(session.as_str()))
    }

    fn off(&self, session: &CompanySession) -> bool {
        self.roster
            .as_ref()
            .and_then(|roster| roster.by_session(session.as_str()))
            .is_some_and(|member| self.company.limits.off(&member.name).is_some())
    }

    fn current(
        &self,
        session: &CompanySession,
        last: Option<&SessionId>,
    ) -> Option<SessionId> {
        let running = self
            .roster
            .as_ref()
            .and_then(|roster| roster.running.get(session.as_str()));
        let Some(running) = running else {
            return last.cloned();
        };
        let last = last.map(ToString::to_string);
        running.after(last.as_deref()).parse().ok()
    }

    fn takes_work(&self, session: &CompanySession) -> bool {
        self.roster.as_ref().is_some_and(|roster| {
            let member = roster.by_session(session.as_str());
            member.is_some_and(|member| roster.rest_of(&member.name).is_none())
        })
    }

    fn begins_empty(&self, session: &CompanySession) -> bool {
        self.awaiting
            .get_or_init(|| self.awaiting())
            .contains(session.as_str())
    }

    fn held(&self) -> Option<bool> {
        self.roster
            .as_ref()
            .map(|roster| roster.full_hold().is_some())
    }
}

/// This Mac's processes, Claude Code's records and transcripts of them, and the members' cuts they tell.
pub struct Machine {
    home: Home,
    kept: Arc<KeptStaff>,
    reads: Reads,
    /// The clock a cut is judged at.
    clock: Arc<dyn Clock + Send + Sync>,
}

/// A transcript line's working folder.
#[derive(Deserialize)]
struct Cwd {
    cwd: Option<String>,
}

/// How much of a transcript's end is read for its last turn's ending: the entries after the last answer are a few
/// small records.
const TAIL: u64 = 256 * 1024;

/// A transcript line as far as it says whether the plan's usage limit ended the turn.
#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "isApiErrorMessage", default)]
    api_error: bool,
    #[serde(default)]
    error: Option<String>,
}

impl Entry {
    /// The transcript's last assistant entry within its last [`TAIL`] bytes: the turn's last answer, or the API error
    /// that ended it.
    fn last_assistant(path: &Path) -> io::Result<Option<Entry>> {
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(TAIL);
        file.seek(SeekFrom::Start(start))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        // A tail cut inside a line starts with that line's rest, which parses as no entry.
        Ok(tail
            .split(|byte| *byte == b'\n')
            .rev()
            .filter_map(|line| serde_json::from_slice::<Entry>(line).ok())
            .find(|entry| entry.kind == "assistant"))
    }

    /// An API error of the plan's usage limit.
    fn limited(&self) -> bool {
        self.api_error && self.error.as_deref() == Some("rate_limit")
    }
}

impl Machine {
    /// The machine `home` runs on, its cuts judged over the staff `kept` reads, at `clock`'s time.
    pub fn of(
        home: Home,
        kept: Arc<KeptStaff>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Machine {
        Machine {
            home,
            kept,
            reads: Reads::default(),
            clock,
        }
    }

    /// What `member` does, by the records of `sessions` and its last wake here.
    pub fn presence(&self, member: &str, sessions: &Sessions) -> Presence {
        let woke = Wakes::of(&self.home).woken_at(member);
        sessions.presence(member, SessionRecord::alive, woke.is_some())
    }

    /// The transcript files of `conversation`, one per project folder it is in.
    fn transcripts(&self, conversation: &SessionId) -> Vec<PathBuf> {
        let folder = self.home.claude_projects();
        let name = conversation.file_name();
        let listed = fs::read_dir(&folder).if_there().and_then(|projects| {
            let projects = projects.into_iter().flatten();
            projects
                .map(|project| Ok(project?.path().join(&name)))
                .collect::<io::Result<Vec<PathBuf>>>()
        });
        let mut paths = listed.unwrap_or_else(|error| {
            tracing::warn!(path = %folder.display(), %error, "co_cli::cmd::msg::ring: the transcripts did not list");
            Vec::new()
        });
        paths.retain(|path| path.is_file());
        paths
    }

    /// The tokens that the longest live conversation of `member` holds by `sessions`; none where none is known.
    fn size(&self, member: &str, sessions: &Sessions) -> Option<u64> {
        let conversations = sessions.conversations(member);
        let ids = conversations.filter_map(|one| one.parse::<SessionId>().ok());
        let sizes = ids.map(|conversation| {
            let files = self.transcripts(&conversation).into_iter();
            let read = files.filter_map(|path| {
                Transcript::at(path.clone())
                    .context()
                    .inspect_err(|error| {
                        tracing::warn!(path = %path.display(), %error, "co_cli::cmd::msg::ring: how long a conversation is was not read");
                    })
                    .ok()
                    .flatten()
            });
            // One in which the model was not called yet is empty.
            read.max().unwrap_or_default()
        });
        sizes.max()
    }

    /// The first `cwd` the transcript at `path` records.
    fn first_cwd(path: &Path) -> io::Result<Option<String>> {
        for line in BufReader::new(File::open(path)?).lines() {
            let line = line?;
            if !line.contains("\"cwd\":") {
                continue;
            }
            if let Ok(Cwd { cwd: Some(cwd) }) = serde_json::from_str(&line) {
                return Ok(Some(cwd));
            }
        }
        Ok(None)
    }

    /// The cuts as they stand: over the standing members and the managers, as the ringer's kept staff last read them,
    /// each judged in its current conversation.
    fn kept_staff(&self) -> Result<cuts::Staff, Refusal> {
        let unread = |e: &dyn Display| {
            Refusal::new(format!("co msg ring: the cuts did not read: {e}"))
        };
        let Members { directory, roster } =
            self.kept.members().map_err(|e| unread(&e))?;
        Self::staff(&self.home, &directory, &roster).map_err(|e| unread(&e))
    }

    /// The cuts of `directory`'s staff on the machine `home` runs on: counted over
    /// the standing members and the managers, each judged in its current conversation, with `roster`'s lifts.
    pub fn staff(
        home: &Home,
        directory: &Directory,
        roster: &Roster,
    ) -> Result<cuts::Staff, Refusal> {
        let state = RingState::read(&RingState::file(home))?;
        let records = SessionRecords(home.claude_sessions()).all()?;
        let counted = Counted::of(&state, &records, directory, &[]);
        Ok(counted.staff(
            roster,
            home.claude_projects(),
            home.co().display().to_string(),
        ))
    }
}

/// The cuts as one read of the staff found them, each member's marks read when it is asked about.
struct Judged<'a> {
    staff: cuts::Staff,
    reads: &'a Reads,
    now: SystemTime,
}

impl Cuts for Judged<'_> {
    fn cut(&self, session: &CompanySession) -> bool {
        self.staff
            .at(self.now, self.reads)
            .stopped(session.as_str())
            .is_some()
    }
}

/// Cuts that did not read: every member counts as cut.
struct Unjudged;

impl Cuts for Unjudged {
    fn cut(&self, _: &CompanySession) -> bool {
        true
    }
}

impl KnowsSizes for Machine {
    fn sizes(&self, members: &BTreeSet<&str>) -> HashMap<String, u64> {
        let sessions = self
            .records()
            .inspect_err(|error| {
                tracing::warn!(%error, "co_cli::cmd::msg::ring: no conversation's length is known");
            })
            .unwrap_or_default();
        let sizes = members.iter().filter_map(|member| {
            Some(((*member).to_owned(), self.size(member, &sessions)?))
        });
        sizes.collect()
    }
}

impl Processes for Machine {
    fn records(&self) -> Result<Sessions, SessionsError> {
        SessionRecords(self.home.claude_sessions()).all()
    }

    fn alive(&self, record: &SessionRecord) -> bool {
        record.alive()
    }

    fn started(&self, pid: u32) -> Option<String> {
        Pid(i32::try_from(pid).ok()?)
            .read()
            .map(|process| process.start().started)
    }

    fn end(&self, pid: u32, hard: bool) -> io::Result<()> {
        let group = i32::try_from(pid)
            .ok()
            .and_then(RawPid::from_raw)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let signal = if hard { Signal::KILL } else { Signal::TERM };
        kill_process_group(group, signal).map_err(io::Error::from)
    }

    /// The first `cwd` of a transcript of `conversation`, in any project, that is a folder.
    fn folder(&self, conversation: &SessionId) -> Option<PathBuf> {
        self.transcripts(conversation)
            .into_iter()
            .filter_map(|path| {
                Self::first_cwd(&path)
                    .inspect_err(|error| {
                        tracing::warn!(path = %path.display(), %error, "co_cli::cmd::msg::ring: the transcript did not read");
                    })
                    .ok()?
            })
            .map(PathBuf::from)
            .find(|cwd| cwd.is_dir())
    }

    fn limited(&self, conversation: &SessionId) -> bool {
        self.transcripts(conversation).iter().any(|path| {
            Entry::last_assistant(path)
                .inspect_err(|error| {
                    tracing::warn!(path = %path.display(), %error, "co_cli::cmd::msg::ring: the transcript did not read");
                })
                .ok()
                .flatten()
                .is_some_and(|entry| entry.limited())
        })
    }

    /// A member counts as cut until its cuts read.
    fn cuts(&self) -> Box<dyn Cuts + '_> {
        match self.kept_staff() {
            Ok(staff) => Box::new(Judged {
                staff,
                reads: &self.reads,
                now: SystemTime::from(self.clock.now()),
            }),
            Err(error) => {
                tracing::warn!(%error, "co_cli::cmd::msg::ring: a member counts as cut until its cuts read");
                Box::new(Unjudged)
            }
        }
    }
}
