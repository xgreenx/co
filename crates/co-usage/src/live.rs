//! What runs now: a harness launcher's turn, a session's subagents not finished.

use std::{
    collections::HashMap,
    fs,
    io::Read as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    LastChange as _,
    LauncherRecord,
};
use co_sys::PlainFile as _;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{
    document::RunningAgent,
    json::{
        Given,
        Raw,
        object,
    },
    ledger::{
        Member,
        Tasks,
    },
    refs::refs,
    spend::SPENDS,
};

/// The bytes of a launcher's `record.json` read: its last usage read is the longest field, a few kilobytes.
const RECORD_READ: u64 = 1024 * 1024;
/// A subagent whose transcript has not moved for this long is not running, whatever its meta says.
const STALE: SignedDuration = SignedDuration::from_mins(15);

/// A harness member's launcher folder, `~/.cache/co-harness/<name>`: the turns it recorded, Kimi Code's session logs,
/// and its record of the turn running.
#[derive(Clone, Debug)]
pub(crate) struct Launcher {
    folder: PathBuf,
}

impl Launcher {
    /// The launcher folder `folder`.
    pub(crate) fn at(folder: PathBuf) -> Launcher {
        Launcher { folder }
    }

    /// The launcher folder of the member named `name`, under the launchers' folder `harness`.
    pub(crate) fn of(harness: &Path, name: &str) -> Launcher {
        Launcher::at(harness.join(name))
    }

    /// The turns it recorded, `usage.jsonl`.
    pub(crate) fn spends(&self) -> PathBuf {
        self.folder.join(SPENDS)
    }

    /// Kimi Code's sessions under its member's sandbox.
    pub(crate) fn sessions(&self) -> PathBuf {
        self.folder
            .join("state")
            .join(".kimi-code")
            .join("sessions")
    }

    /// Whether `path` lies in it.
    pub(crate) fn holds(&self, path: &Path) -> bool {
        path.starts_with(&self.folder)
    }

    /// When the member's running turn began, read while `co staff list` reads it working. The launcher's `record.json`
    /// says `busy` through a turn, and is saved as the turn starts, again when the turn's first line names a new
    /// conversation, and at its end; the flag and the file's time come from one open file, so a turn that ends during
    /// the board's read reads ended.
    pub(crate) fn turn_start(&self) -> Option<Timestamp> {
        let file = self.folder.join(LauncherRecord::FILE).open_plain().ok()??;
        let saved = file.metadata().ok()?;
        let mut text = Vec::new();
        file.take(RECORD_READ).read_to_end(&mut text).ok()?;
        let record: LauncherRecord = object(&text)?;
        if !record.busy {
            return None;
        }
        saved.changed()
    }
}

/// A subagent's meta as a running agent shows it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunningMeta<'a> {
    #[serde(default, borrow)]
    description: Option<&'a RawValue>,
    #[serde(default, borrow)]
    agent_type: Option<&'a RawValue>,
    #[serde(default, borrow)]
    tool_use_id: Option<&'a RawValue>,
    #[serde(default, borrow)]
    finished: Option<&'a RawValue>,
}

/// A subagent's meta file, and when it or its transcript last changed.
#[derive(Clone, Debug)]
pub(crate) struct Meta {
    /// The meta file.
    pub path: PathBuf,
    /// When its transcript last changed, or it did when there is no transcript; none where the system keeps no time.
    pub changed: Option<Timestamp>,
}

impl Meta {
    /// Whether it or its transcript changed within the last 15 minutes before `now`: a subagent quiet longer is not
    /// running, whatever its meta says.
    pub(crate) fn fresh(&self, now: Timestamp) -> bool {
        self.changed
            .is_some_and(|changed| now.duration_since(changed) < STALE)
    }

    /// The subagent as it runs, unless its meta says it finished: what it was launched for, and its tasks, those the
    /// turn that launched it served in `launched`, else those its description names.
    pub(crate) fn running(
        &self,
        launched: &HashMap<String, Vec<String>>,
        tasks: &Tasks,
        member: &Member,
    ) -> Option<RunningAgent> {
        let text = fs::read(&self.path).ok()?;
        let read: RunningMeta<'_> = object(&text)?;
        if read.finished.is_some_and(|finished| !finished.falsy()) {
            return None;
        }
        let described = read.description.and_then(Raw::text).unwrap_or_default();
        let description = read
            .description
            .given()
            .or(read.agent_type.given())
            .and_then(Raw::text)
            .unwrap_or_else(|| "agent".to_owned());
        let owners = read
            .tool_use_id
            .and_then(Raw::text)
            .and_then(|call| launched.get(&call))
            .filter(|owners| !owners.is_empty())
            .cloned()
            .unwrap_or_else(|| tasks.resolve(&refs(&described), member));
        Some(RunningAgent {
            description,
            tasks: owners,
        })
    }
}
