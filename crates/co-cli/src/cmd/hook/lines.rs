//! The lines a conversation reads when it needs them: each rule of `build/triggers.toml` that says a line and
//! is live adds it to the tool result or company message that fires it, once per conversation, again after a
//! compaction; one result brings one line, the first in the table that was not said yet. A turn whose last
//! words, in a conversation the owner reads, name a pull request without its link is told at the next prompt or tool
//! result, each time.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use co_core::{Build, Home, HookRoom, MANAGER, Refusal};
use co_watch::power::PowerTold;
use serde::Deserialize;
use thiserror::Error;

use crate::cmd::hook::mac::Mac;
use crate::cmd::hook::post::Conversation;
use crate::cmd::hook::refused::Refusals;
use crate::cmd::hook::rules::ToolCall;
use crate::cmd::hook::triggers::Table;

/// The file that holds the role of the conversation's member: no rule's name, which holds no dot.
const ROLE: &str = "member.role";
/// The line a reply owes the conversation.
const OWED: &str = "owed.line";
/// How far the hooks read the conversation's transcript.
const READ: &str = "transcript.read";

/// Claude Code's hook input, the field that names the conversation's transcript.
#[derive(Debug, Deserialize)]
struct Recorded {
    /// The transcript.
    transcript_path: PathBuf,
}
/// The mark of a conversation asked for a note on a command that failed and then worked.
const ASKED: &str = "asked.note";
/// The mark of a conversation told that the Mac runs on its battery, until it is told that power is back.
const BATTERY: &str = "battery.told";

/// What each conversation was told: a folder per conversation, an empty file per rule.
pub struct Lines {
    /// The folder of conversations.
    told: PathBuf,
}

/// Why a mark did not read or write.
#[derive(Debug, Error)]
pub enum LinesError {
    /// The session names a conversation no folder may be named by.
    #[error("the session's conversation {0:?} names no folder")]
    Named(String),
    /// A file did not read or write.
    #[error("{path}: {error}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What failed.
        error: io::Error,
    },
}

impl From<LinesError> for Refusal {
    fn from(error: LinesError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

impl LinesError {
    /// `error` at `path`.
    fn at(path: &Path) -> impl FnOnce(io::Error) -> LinesError {
        let path = path.to_owned();
        move |error| LinesError::Io { path, error }
    }
}

impl Lines {
    /// The marks under `home`.
    pub fn of(home: &Home) -> Lines {
        Lines {
            told: home.lines_told(),
        }
    }

    /// Starts the conversation `claude` over, as when it opens or was compacted: every line can come again. `role` is
    /// its member's, none for a session off the staff. One told of the battery stays told, since the hold it was given
    /// outlives a compaction: it still hears that power is back.
    pub fn renew(&self, claude: &str, role: Option<&str>) -> Result<(), LinesError> {
        let conversation: Conversation = claude.parse().map_err(|_| LinesError::Named(claude.to_owned()))?;
        let on_battery = self.clear(&conversation, BATTERY)?;
        let folder = self.folder(&conversation);
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(LinesError::at(&folder)(error)),
            _ => {}
        }
        if let Some(role) = role {
            self.write(&conversation, ROLE, role)?;
        }
        if on_battery {
            self.mark(&conversation, BATTERY)?;
        }
        Ok(())
    }

    /// What to add for `calls`: the line the last reply owes `conversation`, the one `mac`'s power does, then
    /// the one of each call. A table that does not read adds nothing, logged.
    pub fn added(&self, build: &Build, conversation: &Conversation, calls: &[&ToolCall], mac: &Mac<'_>) -> Vec<String> {
        let mut added: Vec<String> = self.owed(conversation).into_iter().collect();
        if calls.is_empty() {
            return added;
        }
        if let Some(table) = self.table(build, conversation) {
            if let Some(power) = &mac.power {
                match self.power(&table, conversation, power) {
                    Ok(line) => added.extend(line),
                    Err(error) => tracing::warn!(%error, "co hook: the battery's mark did not write"),
                }
            }
            for call in calls {
                if let Some(line) = self.take(&table, conversation, call, mac.disk) {
                    added.push(line);
                    continue;
                }
                match self.tried(&table, conversation, call) {
                    Ok(line) => added.extend(line),
                    Err(error) => tracing::warn!(%error, "co hook: a failed command's mark did not write"),
                }
            }
        }
        added
    }

    /// The calls refused in `conversation` since its last hook, from the transcript the hook input `text` names. A
    /// transcript that does not read gives none, logged.
    pub fn refused(&self, conversation: &Conversation, text: &str) -> Vec<ToolCall> {
        let Ok(input) = serde_json::from_str::<Recorded>(text) else {
            return Vec::new();
        };
        let refusals = Refusals::of(input.transcript_path, self.folder(conversation).join(READ));
        refusals.take().unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook: the transcript did not read for refused calls");
            Vec::new()
        })
    }

    /// The line a company message in `text` fires, which reaches `conversation` with it, when it fits `room`.
    pub fn heard(&self, build: &Build, conversation: &Conversation, text: &str, room: HookRoom) -> Option<String> {
        let table = self.table(build, conversation)?;
        let fits = |(_, line): &(&str, &str)| {
            let mut room = room;
            room.take(line)
        };
        self.first(conversation, table.said_of(text).filter(fits))
    }

    /// The rules of `build` for the role of `conversation`'s member; none, logged, when the table does not read.
    fn table(&self, build: &Build, conversation: &Conversation) -> Option<Table> {
        let role = self.role(conversation);
        Table::of(build)
            .inspect_err(|error| tracing::warn!(%error, "co hook: the trigger rules did not read"))
            .ok()
            .map(|table| table.for_role(role.as_deref()))
    }

    /// The line of `table`'s first live rule that `call` fires and `conversation` was not told yet, now told. Free
    /// disk space is that of `disk`.
    pub fn take(&self, table: &Table, conversation: &Conversation, call: &ToolCall, disk: &Path) -> Option<String> {
        self.first(conversation, table.said_on(call, disk))
    }

    /// What `power` owes `conversation`: on the battery, the line of the step it is at, once each outage; with power,
    /// that it is back, once and only after a line about the battery.
    pub fn power(
        &self,
        table: &Table,
        conversation: &Conversation,
        power: &PowerTold,
    ) -> Result<Option<String>, LinesError> {
        let Some(outage) = &power.outage else {
            let told = self.clear(conversation, BATTERY)?;
            return Ok(table.power_back().filter(|_| told).map(str::to_owned));
        };
        let Some((step, line)) = table.at_battery(outage.percent) else {
            return Ok(None);
        };
        if !self.mark(conversation, &format!("battery.{}.{step}", outage.since.as_second()))? {
            return Ok(None);
        }
        self.mark(conversation, BATTERY)?;
        Ok(Some(format!("{line} {outage}")))
    }

    /// The first line of `said`, rules by name with their lines, that `conversation` was not told yet, now told. A mark
    /// that does not write adds nothing, logged with its path.
    fn first<'t>(&self, conversation: &Conversation, said: impl Iterator<Item = (&'t str, &'t str)>) -> Option<String> {
        for (rule, line) in said {
            match self.mark(conversation, rule) {
                Ok(true) => return Some(line.to_owned()),
                Ok(false) => {}
                Err(error) => tracing::warn!(%error, "co hook: a line's mark did not write"),
            }
        }
        None
    }

    /// Counts a failure of the command `call` ran, up to two in a row. The first one
    /// that works after two is asked for a
    /// note, once per conversation. A command that `table` names as one tried until it works does not count.
    pub fn tried(
        &self,
        table: &Table,
        conversation: &Conversation,
        call: &ToolCall,
    ) -> Result<Option<String>, LinesError> {
        let Some(command) = table.command_of(call) else {
            return Ok(None);
        };
        let once = format!("failed.{}", command.replace(' ', "."));
        let twice = format!("{once}.again");
        if call.error.is_some() {
            if !self.write(conversation, &once, "")? {
                self.write(conversation, &twice, "")?;
            }
            return Ok(None);
        }
        self.clear(conversation, &once)?;
        let ask = self.clear(conversation, &twice)? && self.write(conversation, ASKED, "")?;
        Ok(ask.then(|| {
            format!("`{command}` kept failing and now works. Would a line have saved you that? `co memory propose`")
        }))
    }

    /// Removes `conversation`'s file `name`: false when there was none.
    fn clear(&self, conversation: &Conversation, name: &str) -> Result<bool, LinesError> {
        let path = self.folder(conversation).join(name);
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(LinesError::at(&path)(error)),
        }
    }

    /// The role of `conversation`'s member; none for a session off the staff.
    fn role(&self, conversation: &Conversation) -> Option<String> {
        fs::read_to_string(self.folder(conversation).join(ROLE)).ok()
    }

    /// Keeps the line `reply`, the last words of a turn, owes `conversation`, a manager's, whose replies the owner
    /// reads.
    pub fn replied(&self, table: &Table, conversation: &Conversation, reply: &str) -> Result<(), LinesError> {
        if self.role(conversation).as_deref() != Some(MANAGER) {
            return Ok(());
        }
        match table.owed_on(reply) {
            Some(line) => self.write(conversation, OWED, &line).map(drop),
            None => Ok(()),
        }
    }

    /// The line the last reply owes `conversation`, taken once.
    pub fn owed(&self, conversation: &Conversation) -> Option<String> {
        let owed = self.folder(conversation).join(OWED);
        let line = fs::read_to_string(&owed).ok()?;
        fs::remove_file(&owed).ok()?;
        Some(line)
    }

    /// Marks that `conversation` was told `what`: false when it was told before.
    pub fn mark(&self, conversation: &Conversation, what: &str) -> Result<bool, LinesError> {
        self.write(conversation, what, "")
    }

    /// Writes `text` as `conversation`'s new file `name`, a `0600` file in its `0700` folder: false when it is there.
    fn write(&self, conversation: &Conversation, name: &str, text: &str) -> Result<bool, LinesError> {
        let folder = self.folder(conversation);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)
            .map_err(LinesError::at(&folder))?;
        let path = folder.join(name);
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(mut file) => file
                .write_all(text.as_bytes())
                .map(|()| true)
                .map_err(LinesError::at(&path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(LinesError::at(&path)(error)),
        }
    }

    /// The folder of `conversation`.
    fn folder(&self, conversation: &Conversation) -> PathBuf {
        self.told.join(conversation.as_str())
    }
}
