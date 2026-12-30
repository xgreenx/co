//! What the session records say of the members: which Claude conversations are a member's, which one a wake
//! continues, and whether a member's session works, idles or runs only in the watcher's wakes.

use std::{
    fs,
    io,
    iter,
    path::PathBuf,
};

use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    Pid,
    SessionRecord,
    SessionRecords,
    lstart,
};
use crate::{
    At,
    Home,
    LastChange as _,
    Refuses,
    there::IfThere as _,
};

/// Claude Code's folder of session records does not list, so nobody can tell which sessions run.
#[derive(Debug, Error)]
#[error("the session records in {} do not read: {source}", folder.display())]
pub struct SessionsError {
    /// The folder.
    folder: PathBuf,
    /// Why.
    source: io::Error,
}

impl Refuses for SessionsError {}

/// The session records read at one moment, live or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sessions(pub Vec<SessionRecord>);

/// A standing member's state: by its session records and the watcher's wakes in Claude Code, by its launcher in another
/// harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Presence {
    /// A live session of the member runs a turn.
    Working,
    /// A live session of the member waits for input.
    Idle,
    /// A question in the window of a live session of the member holds its turn up until a person answers it there.
    Stuck,
    /// No live session, but the watcher's wakes run the member.
    Headless,
    /// No live session and no wake.
    Down,
    /// Its limits let nothing start it.
    Off,
}

/// What a member does, and since when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attendance {
    /// What it does.
    pub state: Presence,
    /// Since when a live session of it works or stands at a question, or all of them wait; none where no record says.
    pub since: Option<At>,
}

/// The result file a wake's claude prints, read for whether it failed.
#[derive(Debug, Default, Deserialize)]
struct WakeResult {
    #[serde(default)]
    is_error: bool,
}

/// The folder the watcher's wakes print their results into, one `<member>.json` each.
#[derive(Clone, Debug)]
pub struct Wakes(pub PathBuf);

impl SessionRecord {
    /// Whether the process it names still runs: the same pid, with the start time the kernel gives.
    pub fn alive(&self) -> bool {
        let Some(pid) = self.pid else {
            return false;
        };
        Pid(pid)
            .read()
            .is_some_and(|proc| self.started_at(proc.since))
    }

    /// Whether its process is the one that started at `since`, seconds since the epoch: claude records the start as
    /// `ps -o lstart` prints it.
    pub fn started_at(&self, since: i64) -> bool {
        let started = lstart(since);
        !started.is_empty() && self.proc_start.as_deref() == Some(started.as_str())
    }

    /// Whether its claude runs a turn.
    pub fn busy(&self) -> bool {
        self.status.as_deref() == Some("busy")
    }

    /// Whether a question in its window, such as one for a permission, holds its turn up.
    pub fn stuck(&self) -> bool {
        self.status.as_deref() == Some("waiting")
    }

    /// Since when its claude runs a turn, stands at a question, or waits for a turn.
    fn since(&self) -> Option<At> {
        Timestamp::from_millisecond(self.status_updated_at?)
            .ok()
            .map(At::from)
    }

    /// Whether its process runs for `member`: the app started it with the member's host session id, or the member is a
    /// headless session, whose id is the conversation it runs.
    pub fn runs_for(&self, member: &str) -> bool {
        [&self.host_session_id, &self.session_id]
            .iter()
            .any(|id| id.as_deref() == Some(member))
    }

    /// The session a member it runs for has: the app's, else the conversation of a session no app started.
    pub fn session(&self) -> Option<&str> {
        [&self.host_session_id, &self.session_id]
            .into_iter()
            .filter_map(|id| id.as_deref())
            .find(|id| !id.is_empty())
    }

    /// The Claude conversations it names: the one its process runs, then those its former names were given in. One that
    /// a `/clear` left is missing unless its session was renamed in it and again later.
    pub fn conversations(&self) -> impl Iterator<Item = &str> {
        iter::once(&self.session_id)
            .chain(self.former_names.iter().map(|name| &name.session_id))
            .filter_map(|id| id.as_deref())
            .filter(|id| !id.is_empty())
    }
}

impl SessionRecords {
    /// Every record in the folder, live or not; one that does not read is skipped, and a folder that is not there holds
    /// none.
    pub fn all(&self) -> Result<Sessions, SessionsError> {
        let files = self.files()?;
        Ok(Sessions(
            files
                .iter()
                .filter_map(|file| SessionRecord::read(file))
                .collect(),
        ))
    }

    /// The processes that a record is named after, one that does not read yet too: Claude Code makes the file, then
    /// writes it.
    pub fn pids(&self) -> Result<Vec<i32>, SessionsError> {
        let files = self.files()?;
        let named = files
            .iter()
            .filter_map(|file| file.file_stem()?.to_str()?.parse().ok());
        Ok(named.collect())
    }

    /// The records' files; a folder that is not there holds none.
    fn files(&self) -> Result<Vec<PathBuf>, SessionsError> {
        let unread = |source| SessionsError {
            folder: self.0.clone(),
            source,
        };
        let Some(entries) = fs::read_dir(&self.0).if_there().map_err(unread)? else {
            return Ok(Vec::new());
        };
        let mut files = Vec::new();
        for entry in entries {
            files.push(entry.map_err(unread)?.path());
        }
        files.retain(|file| {
            file.extension()
                .is_some_and(|extension| extension == "json")
        });
        Ok(files)
    }
}

impl Sessions {
    /// The conversations that the running processes of `member` are in.
    pub fn conversations<'s>(&'s self, member: &'s str) -> impl Iterator<Item = &'s str> {
        let live = self
            .0
            .iter()
            .filter(move |record| record.runs_for(member) && record.alive());
        live.filter_map(|record| record.session_id.as_deref())
    }

    /// A member's records, oldest first, and its current Claude conversation, which a wake continues: `resumed`,
    /// where its last wake or its live process last ran, else the newest record's, else `joined`, the one it joined
    /// with.
    pub fn of(
        &self,
        member: &str,
        resumed: Option<&str>,
        joined: Option<&str>,
    ) -> (Vec<&SessionRecord>, Option<String>) {
        let last = resumed.filter(|last| !last.is_empty());
        let mut mine: Vec<&SessionRecord> = self
            .0
            .iter()
            .filter(|r| {
                r.runs_for(member)
                    || last.is_some_and(|last| r.session_id.as_deref() == Some(last))
            })
            .collect();
        mine.sort_by_key(|r| r.updated_at.unwrap_or(0));
        let claude = match (last, mine.last()) {
            (Some(last), _) => Some(last.to_owned()),
            (None, Some(newest)) => newest.session_id.clone(),
            (None, None) => joined.map(str::to_owned),
        };
        (mine, claude)
    }

    /// The state of the member whose session is `member`: working, stuck or idle by its live records, which `alive`
    /// tells, else headless when it `woke`, else down.
    pub fn presence(
        &self,
        member: &str,
        alive: impl Fn(&SessionRecord) -> bool,
        woke: bool,
    ) -> Presence {
        self.attendance(member, alive, woke).state
    }

    /// The member's [`Sessions::presence`] and since when: it works since the first of its busy sessions began, is
    /// stuck since the first question came, and waits since the last of its sessions ended a turn.
    pub fn attendance(
        &self,
        member: &str,
        alive: impl Fn(&SessionRecord) -> bool,
        woke: bool,
    ) -> Attendance {
        let live: Vec<&SessionRecord> = self
            .0
            .iter()
            .filter(|r| r.runs_for(member) && alive(r))
            .collect();
        let first = |is: fn(&SessionRecord) -> bool| {
            let mut those = live.iter().copied().filter(|record| is(record)).peekable();
            those.peek()?;
            Some(those.filter_map(SessionRecord::since).min())
        };
        let (state, since) = if live.is_empty() {
            (
                if woke {
                    Presence::Headless
                } else {
                    Presence::Down
                },
                None,
            )
        } else if let Some(since) = first(SessionRecord::busy) {
            (Presence::Working, since)
        } else if let Some(since) = first(SessionRecord::stuck) {
            (Presence::Stuck, since)
        } else {
            (
                Presence::Idle,
                live.into_iter().filter_map(SessionRecord::since).max(),
            )
        };
        Attendance { state, since }
    }
}

crate::named!(Presence);

impl Wakes {
    /// The folder the wakes of the ringer under `home` print into, `ring-wakes` in the watcher's.
    pub fn of(home: &Home) -> Wakes {
        Wakes(home.watcher().join("ring-wakes"))
    }

    /// When the member's last wake ended, by its result file's time; none for one never woken or whose last wake
    /// failed, which answered none of its messages, or left a result that does not parse. An empty result is a wake
    /// still running.
    pub fn woken_at(&self, member: &str) -> Option<At> {
        let path = self.0.join(format!("{member}.json"));
        let ended = fs::metadata(&path).ok()?.changed()?;
        let raw = fs::read(&path).ok()?;
        let answered = raw.is_empty()
            || serde_json::from_slice(&raw)
                .is_ok_and(|result: WakeResult| !result.is_error);
        answered.then(|| At::from(ended))
    }
}
