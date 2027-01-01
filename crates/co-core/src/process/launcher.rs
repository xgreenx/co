//! A harness member's launcher: the process launchd runs for the member's job, which runs its
//! vendor CLI and every command it starts, with no Claude Code process above them.

use std::{
    fmt,
    fs,
    io,
    io::ErrorKind,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use jiff::Timestamp;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    Serializer,
};
use sha2::{
    Digest,
    Sha256,
};

use super::{
    CommandRunner,
    Pid,
    Proc,
    ProcessStart,
};
use crate::{
    Home,
    LaunchdJob,
    MemberName,
    company::LAUNCHD_PREFIX,
    replace::Replace as _,
    whole::Whole as _,
};

/// What a launcher keeps beside its lock, `record.json`: the launcher and the vendor CLI it runs, each by its pid and
/// the start time the kernel gave it, whether a turn runs, the conversation the CLI resumes, the card it started on,
/// and the plan's limits as the CLI last reported them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherRecord {
    /// The vendor CLI; none while none runs.
    #[serde(
        flatten,
        serialize_with = "HarnessRow::write",
        deserialize_with = "HarnessRow::read"
    )]
    pub harness: Option<ProcessStart>,
    /// The launcher; none once it stopped.
    #[serde(
        flatten,
        serialize_with = "LauncherRow::write",
        deserialize_with = "LauncherRow::read"
    )]
    pub launcher: Option<ProcessStart>,
    /// Whether the vendor CLI runs a turn.
    pub busy: bool,
    /// The conversation the vendor CLI resumes at its next start; empty before its first.
    pub conversation: String,
    /// The sha256 of the card the conversation started on, in hex: a resumed conversation keeps the instructions it
    /// started with.
    pub bound: String,
    /// The plan's limits as the CLI reported them after its last turn; empty before its first read.
    pub limits: Vec<PlanLimit>,
    /// When the CLI reported `limits`.
    pub limits_at: Option<Timestamp>,
    /// When the launcher asks for a turn again after the plan's usage limit refused one; none once a turn was done.
    pub refused_until: Option<Timestamp>,
    /// What the whole conversation had used after its last turn, for a CLI that counts no turn alone; none where that
    /// is not known.
    pub counted: Option<CliTokens>,
}

/// Tokens as a vendor's CLI counts them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliTokens {
    /// Input that came from no cache.
    pub input: u64,
    /// Input read from the vendor's cache.
    pub cache_read: u64,
    /// Output, the model's thinking included.
    pub output: u64,
}

/// The vendor CLI as the record's file holds it, pid 0 for none.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct HarnessRow {
    pid: i32,
    started: String,
}

impl HarnessRow {
    fn write<S: Serializer>(
        harness: &Option<ProcessStart>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        let row = harness.as_ref().map(|harness| HarnessRow {
            pid: harness.pid.0,
            started: harness.started.clone(),
        });
        row.unwrap_or_default().serialize(to)
    }

    fn read<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Option<ProcessStart>, D::Error> {
        let HarnessRow { pid, started } = HarnessRow::deserialize(from)?;
        Ok((pid != 0).then_some(ProcessStart {
            pid: Pid(pid),
            started,
        }))
    }
}

/// The launcher as the record's file holds it, pid 0 for none.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LauncherRow {
    launcher: i32,
    launcher_started: String,
}

impl LauncherRow {
    fn write<S: Serializer>(
        launcher: &Option<ProcessStart>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        let row = launcher.as_ref().map(|launcher| LauncherRow {
            launcher: launcher.pid.0,
            launcher_started: launcher.started.clone(),
        });
        row.unwrap_or_default().serialize(to)
    }

    fn read<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Option<ProcessStart>, D::Error> {
        let LauncherRow {
            launcher,
            launcher_started,
        } = LauncherRow::deserialize(from)?;
        Ok((launcher != 0).then_some(ProcessStart {
            pid: Pid(launcher),
            started: launcher_started,
        }))
    }
}

/// The span a plan's limit counts its use over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LimitWindow {
    /// Five hours.
    #[serde(rename = "5h")]
    FiveHours,
    /// Seven days.
    #[serde(rename = "7d")]
    Week,
    /// The plan's billing month.
    #[serde(rename = "month")]
    Month,
}

impl fmt::Display for LimitWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LimitWindow::FiveHours => "5h",
            LimitWindow::Week => "7d",
            LimitWindow::Month => "month",
        })
    }
}

/// One limit of a harness member's plan: the models it covers, its window, the share of it used and when it resets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanLimit {
    /// The models it covers, as the vendor names them; empty where it covers the whole plan.
    pub group: String,
    /// Its window.
    pub window: LimitWindow,
    /// The share used, from 0 to 1.
    pub used: f64,
    /// When it resets, where the vendor names it.
    pub reset: Option<Timestamp>,
}

impl LauncherRecord {
    /// The record's file in a launcher's folder.
    pub const FILE: &'static str = "record.json";

    /// Binds the record to `card`, the text the member reads now: a conversation that started on another card is
    /// dropped, so the next start begins a new one on this card. Whether one was dropped.
    pub fn bind(&mut self, card: &str) -> bool {
        let digest = hex::encode(Sha256::digest(card));
        let dropped = !self.conversation.is_empty() && self.bound != digest;
        if dropped {
            self.conversation.clear();
        }
        self.bound = digest;
        dropped
    }

    /// The record in `folder`; the default, which names no process, where there is none: a file in the folder's
    /// place holds none either.
    pub fn read(folder: &Path) -> io::Result<LauncherRecord> {
        match fs::read(folder.join(LauncherRecord::FILE)) {
            Err(e)
                if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                Ok(LauncherRecord::default())
            }
            raw => Ok(serde_json::from_slice(&raw?)?),
        }
    }

    /// The record in `folder` for a caller that only looks; the default, with a warning, where it does not read.
    pub fn look(folder: &Path) -> LauncherRecord {
        LauncherRecord::read(folder).unwrap_or_else(|error| {
            tracing::warn!(folder = %folder.display(), %error, "co_core::process::LauncherRecord: the record does not read");
            LauncherRecord::default()
        })
    }

    /// Writes the record whole into `folder`, readable by this user alone, so a reader never sees half of it.
    pub fn save(&self, folder: &Path) -> io::Result<()> {
        folder
            .join(LauncherRecord::FILE)
            .replace_with(&serde_json::to_vec(self)?)
    }

    /// Whether the launcher runs as the record names it.
    pub fn launcher_runs(&self) -> bool {
        self.launcher.as_ref().is_some_and(ProcessStart::runs)
    }

    /// Whether the vendor CLI runs as the record names it.
    pub fn harness_runs(&self) -> bool {
        self.harness.as_ref().is_some_and(ProcessStart::runs)
    }

    /// The process in `chain` this record names as its launcher.
    fn launcher_in<'c>(&self, chain: &'c [Proc]) -> Option<&'c Proc> {
        let launcher = self.launcher.as_ref()?;
        chain.iter().find(|proc| proc.start() == *launcher)
    }
}

/// A launcher's record as the parts of its process share it: each change is written as it is made.
#[derive(Debug)]
pub struct SharedRecord {
    folder: PathBuf,
    record: Mutex<LauncherRecord>,
}

impl SharedRecord {
    /// The record of the launcher's `folder`, empty until it is opened.
    pub fn at(folder: PathBuf) -> SharedRecord {
        SharedRecord {
            folder,
            record: Mutex::default(),
        }
    }

    /// The launcher's folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Takes what stands in the folder with `change`, and writes it. Where either fails, nothing is taken.
    pub fn open(&self, change: impl FnOnce(&mut LauncherRecord)) -> io::Result<()> {
        let mut record = LauncherRecord::read(&self.folder)?;
        change(&mut record);
        record.save(&self.folder)?;
        *self.record.lock().whole() = record;
        Ok(())
    }

    /// It as it stands.
    pub fn now(&self) -> LauncherRecord {
        self.record.lock().whole().clone()
    }

    /// Makes `change` and writes the record; one that is not written is told in the log, and holds in this process.
    pub fn change<T>(&self, change: impl FnOnce(&mut LauncherRecord) -> T) -> T {
        let mut record = self.record.lock().whole();
        let made = change(&mut record);
        if let Err(error) = record.save(&self.folder) {
            tracing::warn!(
                folder = %self.folder.display(),
                %error,
                "co_core::process::SharedRecord::change: the record was not written"
            );
        }
        made
    }

    /// Notes that the vendor CLI runs as the process `pid`, for a turn or to answer a question.
    pub fn started(&self, pid: Pid) {
        let started = pid.read().map(|proc| proc.start());
        self.change(|record| record.harness = started);
    }

    /// Notes that no vendor CLI runs.
    pub fn ended(&self) {
        self.change(|record| record.harness = None);
    }
}

/// The launchers of the harness members, one folder each under `folder`, as launchd runs them.
#[derive(Clone)]
pub struct LauncherRoots {
    /// The launchers' folders, `~/.cache/co-harness`, one per member, named by it.
    pub folder: PathBuf,
    /// What asks launchd which process runs a job.
    pub launchd: Arc<dyn CommandRunner + Send + Sync>,
}

impl LauncherRoots {
    /// The launchers under `home`, asked of launchd through `launchd`.
    pub fn of(
        home: &Home,
        launchd: Arc<dyn CommandRunner + Send + Sync>,
    ) -> LauncherRoots {
        LauncherRoots {
            folder: home.launchers(),
            launchd,
        }
    }

    /// The launchd job of `member`'s launcher.
    pub fn label(member: &MemberName) -> String {
        format!("{LAUNCHD_PREFIX}.harness.{member}")
    }

    /// The session of the harness member whose launcher `chain` descends from, `local_<member>`: an ancestor that
    /// the member's record names by pid and start time, and that launchd runs for the member's job now. The record
    /// is a file the user can write; launchd's answer is what names the member.
    pub fn session(&self, chain: &[Proc]) -> Option<String> {
        let entries = fs::read_dir(&self.folder).ok()?;
        entries.filter_map(Result::ok).find_map(|entry| {
            let member: MemberName = entry.file_name().into_string().ok()?.parse().ok()?;
            let launcher = LauncherRecord::look(&entry.path()).launcher_in(chain)?.pid;
            let label = LauncherRoots::label(&member);
            match (LaunchdJob { label: &label }).pid(self.launchd.as_ref()) {
                Ok(Some(job)) if job == launcher => Some(format!("local_{member}")),
                Ok(_) => None,
                Err(error) => {
                    tracing::warn!(%label, %error, "co_core::process::LauncherRoots::session: launchd did not answer");
                    None
                }
            }
        })
    }
}
