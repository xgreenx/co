//! `co msg ring`: the rings and wakes of the co daemon's messages. It waits on events: the daemon's answer once its
//! mailroom appends, a change of the staff log, a wake's end.
//! It rings each live member's socket or launcher and wakes each down member headless on a thread of its own.

use std::collections::BTreeSet;
use std::fmt::Display;
use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead, BufReader, Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::SystemTime;

use clap::Args;
use co_core::daemon::{Socket, StoreId, StoreKind};
use co_core::{
    At, Build, Clock, CompanySession, Config, Home, MANAGER, Pid, Refusal, SessionRecord, SessionRecords, Sessions,
    StaffLimits, System, SystemClock,
};
use co_messages::members::{KeptStaff, Members};
use co_session::conversation::Reads;
use co_session::cuts;
use co_session::session::SessionId;
use co_staff::doorbell::Doorbell;
use co_staff::wake::{Resume, WAKE_DEADLINE};
use co_store::roster::{self, Directory, Roster};
use co_store::store::{CURRENT, Store};
use co_watch::ring::{Cuts, Ports, Processes, RingState, Ringer, Staff, Staffed};
use co_watch::ringing::Ringing;
use co_watch::state::StateError;
use jiff::Timestamp;
use rustix::process::{Pid as RawPid, Signal, kill_process_group};
use serde::Deserialize;

use crate::wake::Resumer;

/// The file whose lock one ringer holds while it runs: a second ringer would take the first one's wakes for an
/// earlier ringer's.
const LOCK: &str = "ring.lock";

/// The model a wake runs on.
const WAKE_MODEL: &str = "claude-opus-5-6";

/// Where each wake prints its result, `<member>.json`, beside Python's wakes folder and apart from it, so neither
/// watcher reads the other's results as its own.
const WAKES: &str = "ring-wakes";

/// `co msg ring`: rings and wakes members for the co daemon's messages until stopped; launchd keeps it running.
#[derive(Debug, Args)]
pub struct Ring {
    /// The store whose staff it reads, such as a copy for a test; the company's `.tasks` by default.
    #[arg(long)]
    tasks: Option<PathBuf>,
}

impl Ring {
    /// Runs the ringer until the process is stopped; it returns only when it cannot start.
    pub fn run(self) -> Result<ExitCode, Refusal> {
        let refused = |e: &dyn Display| Refusal::new(format!("co msg ring: {e}"));
        let home = Home::of_env().map_err(|e| refused(&e))?;
        let store = Arc::new(self.store()?);
        let id = StoreId::of(store.root()).map_err(|e| refused(&e))?;
        let kind = match self.tasks {
            Some(_) => StoreKind::Copy(&home),
            None => StoreKind::Company,
        };
        let daemon = Arc::new(Socket::of(&id, kind).map_err(|e| refused(&e))?);
        // One ringer runs per home: the lock is held until the process ends.
        let lock = Ring::lock(&home)?;
        let clock = Arc::new(SystemClock);
        let resume = Resume {
            co: home.co().display().to_string(),
            model: WAKE_MODEL.to_owned(),
            folder: home.watcher().join(WAKES),
            home: home.clone(),
            env: std::env::vars_os().collect(),
            deadline: WAKE_DEADLINE,
        };
        // One kept read of the store's tasks and roster serves the staff's questions and the cuts', each pass
        // reading again only the logs that changed.
        let kept = Arc::new(KeptStaff::of(store.clone()));
        let limits = Build::compiled().limits().map_err(|e| refused(&e))?;
        let company = Company::of(store.clone(), kept.clone(), clock.clone(), limits);
        // The owner's hold is appended to the staff log and sends the daemon nothing, so the loop hears that file
        // itself.
        let follow = [company.log()];
        let ports = Ports {
            staff: Arc::new(company),
            processes: Arc::new(Machine::of(home.clone(), kept, clock.clone())),
            waker: Arc::new(Resumer::new(resume, store.clone())),
            doorbell: Arc::new(Doorbell::of(&home)),
            clock: clock.clone(),
            daemon: daemon.clone(),
        };
        let ringer = Ringer::open(&home, ports).map_err(|e| refused(&e))?;
        let mut ringing = Ringing::start(Arc::new(ringer), daemon, clock, &follow).map_err(|e| refused(&e))?;
        tracing::info!(
            store = %store.root().display(),
            "co msg ring: ringing for the store's daemon"
        );
        // The ringing turns until the process ends, so the lock is never let go: it ends with the process.
        std::mem::forget(lock);
        ringing.run()
    }

    /// The store in `--tasks`, else the company's, from the main checkout of the build this binary was compiled in.
    fn store(&self) -> Result<Store, Refusal> {
        if let Some(tasks) = &self.tasks {
            return Ok(Store::folder(tasks.clone()));
        }
        crate::Company::serves_one()?;
        let build = Build::compiled();
        let config = Config::load(&build).map_err(|e| Refusal::new(format!("co msg ring: {e}")))?;
        let main = build
            .main_checkout(&System::default())
            .map_err(|e| Refusal::new(format!("co msg ring: no main checkout: {e}")))?;
        Ok(Store::company(&main, &config.approvals, System::default()))
    }

    /// `home`'s ring lock, held while the returned file is open.
    fn lock(home: &Home) -> Result<File, Refusal> {
        let path = home.watcher().join(LOCK);
        let refused = |e: &dyn Display| Refusal::new(format!("co msg ring: {}: {e}", path.display()));
        fs::create_dir_all(home.watcher()).map_err(|e| refused(&e))?;
        let lock = File::create(&path).map_err(|e| refused(&e))?;
        match lock.try_lock() {
            Ok(()) => Ok(lock),
            Err(TryLockError::WouldBlock) => Err(refused(&"another `co msg ring` holds it")),
            Err(TryLockError::Error(e)) => Err(refused(&e)),
        }
    }
}

/// The staff as the store's roster and tasks say now, read again at each [`Staff::read`].
pub struct Company {
    store: Arc<Store>,
    kept: Arc<KeptStaff>,
    clock: Arc<dyn Clock + Send + Sync>,
    limits: StaffLimits,
}

impl Company {
    /// The staff of `store`, whose tasks and roster `kept` reads and whose members never take what `limits` list.
    pub fn of(
        store: Arc<Store>,
        kept: Arc<KeptStaff>,
        clock: Arc<dyn Clock + Send + Sync>,
        limits: StaffLimits,
    ) -> Company {
        Company {
            store,
            kept,
            clock,
            limits,
        }
    }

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
                let roster = Roster::of(&self.store)
                    .inspect_err(|error| tracing::warn!(%error, "co_cli::cmd::msg::ring: the roster did not read"))
                    .ok();
                (None, roster.map(Arc::new))
            }
        };
        Box::new(Read {
            directory,
            roster,
            limits: &self.limits,
            now: self.clock.now(),
        })
    }
}

/// The staff as one read of the store found it: none of each that did not read.
struct Read<'c> {
    directory: Option<Arc<Directory>>,
    roster: Option<Arc<Roster>>,
    limits: &'c StaffLimits,
    now: Timestamp,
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
            .is_some_and(|member| self.limits.off(&member.name).is_some())
    }

    fn paused(&self, session: &CompanySession) -> bool {
        self.roster
            .as_ref()
            .is_none_or(|roster| roster.pauses(self.now).contains_key(session.as_str()))
    }

    fn pause_ended(&self, session: &CompanySession) -> Option<At> {
        let roster = self.roster.as_ref()?;
        let member = roster.by_session(session.as_str())?;
        roster.resumed.get(&member.name).copied()
    }

    fn pause_ends(&self) -> Option<Timestamp> {
        self.roster
            .as_ref()?
            .pauses(self.now)
            .values()
            .map(|pause| Timestamp::from(pause.until))
            .min()
    }

    fn held(&self) -> Option<bool> {
        self.roster.as_ref().map(|roster| roster.hold.is_some())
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
    pub fn of(home: Home, kept: Arc<KeptStaff>, clock: Arc<dyn Clock + Send + Sync>) -> Machine {
        Machine {
            home,
            kept,
            reads: Reads::default(),
            clock,
        }
    }

    /// Claude Code's projects folder under `home`, which holds each conversation's transcript.
    fn projects(home: &Home) -> PathBuf {
        home.claude_sessions().with_file_name("projects")
    }

    /// The transcript files of `conversation`, one per project folder it is in.
    fn transcripts(&self, conversation: &SessionId) -> Vec<PathBuf> {
        let Ok(projects) = fs::read_dir(Self::projects(&self.home)) else {
            return Vec::new();
        };
        let name = conversation.file_name();
        projects
            .filter_map(Result::ok)
            .map(|project| project.path().join(&name))
            .filter(|path| path.is_file())
            .collect()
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
        let unread = |e: &dyn Display| Refusal::new(format!("co msg ring: the cuts did not read: {e}"));
        let Members { directory, roster } = self.kept.members().map_err(|e| unread(&e))?;
        Self::staff(&self.home, &directory, &roster).map_err(|e| unread(&e))
    }

    /// The cuts of `directory`'s staff on the machine `home` runs on, as Python's `cuts_of` reads them: counted over
    /// the standing members and the managers, each judged in its current conversation, with `roster`'s lifts.
    pub fn staff(home: &Home, directory: &Directory, roster: &Roster) -> Result<cuts::Staff, StateError> {
        let state = RingState::read(&RingState::file(home))?;
        let records = SessionRecords(home.claude_sessions()).all();
        let mut counted: BTreeSet<String> = directory.staff.clone();
        counted.extend(directory.roles.get(MANAGER).into_iter().flatten().cloned());
        let sessions = counted
            .iter()
            .filter_map(|member| Some((member.clone(), state.current(&records, directory, member)?)))
            .collect();
        Ok(cuts::Staff {
            projects: Self::projects(home),
            sessions,
            counted,
            lifted: roster
                .lifted
                .iter()
                .map(|(member, at)| (member.clone(), SystemTime::from(jiff::Timestamp::from(*at))))
                .collect(),
            co: home.co().display().to_string(),
        })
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
        self.staff.at(self.now, self.reads).stopped(session.as_str()).is_some()
    }
}

/// Cuts that did not read: every member counts as cut.
struct Unjudged;

impl Cuts for Unjudged {
    fn cut(&self, _: &CompanySession) -> bool {
        true
    }
}

impl Processes for Machine {
    fn records(&self) -> Sessions {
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

    /// Python's `transcript_cwd`: the first `cwd` of a transcript of `conversation`, in any project, that is a folder.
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
