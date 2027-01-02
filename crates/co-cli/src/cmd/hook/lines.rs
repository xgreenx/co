//! The lines a conversation reads when it needs them: each rule of `build/triggers.toml` that says a line and
//! is live adds it to the tool result or company message that fires it, once per conversation, again after a
//! compaction; one result brings one line, the first in the table that was not said yet. A rule that names files says
//! their texts after its line, whole; at a row it says them alone. A turn whose last
//! words, in a conversation the owner reads, name a pull request without its link is told at the next prompt or tool
//! result, each time.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        Write as _,
    },
    os::unix::fs::OpenOptionsExt,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    Headed as _,
    Home,
    HookRoom,
    IfThere as _,
    MANAGER,
    Refuses,
    RunRef,
};
use co_messages::{
    envelope::MessageId,
    msg::shown::Shown,
};
use co_session::shown::ShownCall;
use co_sys::OwnFolder as _;
use co_watch::power::PowerTold;
use jiff::Timestamp;
use serde::Deserialize;
use thiserror::Error;

use crate::cmd::hook::{
    call::ToolCall,
    mac::Mac,
    post::{
        Conversation,
        GAP,
    },
    refused::{
        Gained,
        Recorded,
    },
    triggers::{
        Said,
        Table,
    },
    unlisted::HeldOn,
};

/// The file that holds the role of the conversation's member: no rule's name, which holds no dot.
const ROLE: &str = "member.role";
/// The line a reply owes the conversation.
const OWED: &str = "owed.line";
/// What a conversation's turn was last held on: sentences of its own replies.
const HELD_ON: &str = "held.on";
/// How far the hooks read the conversation's transcript.
const READ: &str = "transcript.read";

/// Claude Code's hook input, the field that names the conversation's transcript.
#[derive(Debug, Deserialize)]
struct Named {
    /// The transcript.
    transcript_path: PathBuf,
}
/// The mark of a conversation asked for a note on a command that failed and then worked.
const ASKED: &str = "asked.note";
/// The mark of a conversation told that the Mac runs on its battery, until it is told that power is back.
const BATTERY: &str = "battery.told";
/// The mark of a conversation that holds the whole of what precedes company messages.
const HEADED: &str = "messages.headed";
/// The folder of the messages that `co msg` marked read in the conversation's calls, an empty file each until the hook of a
/// call takes it.
const READ_MAIL: &str = "messages.read";
/// The mark that a call of the conversation started a workflow by our gh, until the hook of a call takes it.
const STARTS: &str = "workflow.started";
/// The file that holds when the turn's last act went through, until the hook of its call takes it.
const LAST: &str = "last.act";
/// The file that holds when a command failed or left more to do, so that no last act behind it in its call ends the turn.
const GOES_ON: &str = "goes.on";
/// The file that holds when a turn ended with its last act.
const ENDED: &str = "turn.ended";
/// What the mark of a rule ends with whose files were only named.
const NAMED: &str = ".named";
/// The folder in the home's cache where the lines added to each conversation are marked: a folder per conversation.
pub(crate) const TOLD: &str = "co/lines";

/// What each conversation was told: a folder per conversation, an empty file per rule.
pub struct Lines {
    /// The folder of conversations.
    told: PathBuf,
    /// The home folder, which holds the files the rules say.
    home: PathBuf,
    /// What is left for them.
    rooms: Rooms,
}

/// The room for what a hook tells.
#[derive(Clone, Copy, Debug)]
pub struct Rooms {
    /// That of its own text.
    pub beside: HookRoom,
    /// That behind the command's output; none for a call that has none.
    pub behind: HookRoom,
}

/// What a hook tells, by where it stands.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// In its own text.
    pub beside: Vec<String>,
    /// Behind the command's output.
    pub behind: Vec<String>,
}

/// The line of a rule, by where it stands.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    /// In the hook's own text.
    Beside(String),
    /// Behind the command's output.
    Behind(String),
}

/// What a rule says.
struct Told {
    /// The line with the texts of its files.
    whole: String,
    /// The line with their names alone; none where it has no file that reads.
    named: Option<String>,
}

/// The files of a rule, as a command of the conversation prints them.
pub struct Reads {
    /// The rule.
    pub rule: String,
    /// The command, with what it prints.
    pub call: ShownCall,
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

impl Refuses for LinesError {}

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
            told: home.cache(TOLD),
            home: home.path().to_owned(),
            rooms: Rooms {
                beside: HookRoom::hook(),
                behind: HookRoom::none(),
            },
        }
    }

    /// Within `rooms`.
    pub fn within(self, rooms: Rooms) -> Lines {
        Lines { rooms, ..self }
    }

    /// Starts the conversation `claude` over, as when it opens or was compacted: every line can come again. `role` is
    /// its member's, none for a session off the staff. One told of the battery stays told, since the hold it was given
    /// outlives a compaction: it still hears that power is back. What its turn was held on stays too.
    pub fn renew(&self, claude: &str, role: Option<&str>) -> Result<(), LinesError> {
        let conversation: Conversation = claude
            .parse()
            .map_err(|_| LinesError::Named(claude.to_owned()))?;
        let on_battery = self.clear(&conversation, BATTERY)?;
        let held = self.held_on(&conversation)?;
        let folder = self.folder(&conversation);
        fs::remove_dir_all(&folder)
            .if_there()
            .map_err(LinesError::at(&folder))?;
        if let Some(role) = role {
            self.write(&conversation, ROLE, role)?;
        }
        if on_battery {
            self.mark(&conversation, BATTERY)?;
        }
        if held != HeldOn::default() {
            self.hold_on(&conversation, &held)?;
        }
        Ok(())
    }

    /// Takes the conversation `claude` up where it stood: it holds what it was told, so nothing of that comes again. `role`
    /// is its member's now.
    pub fn resume(&self, claude: &str, role: Option<&str>) -> Result<(), LinesError> {
        let conversation: Conversation = claude
            .parse()
            .map_err(|_| LinesError::Named(claude.to_owned()))?;
        self.clear(&conversation, ROLE)?;
        if let Some(role) = role {
            self.write(&conversation, ROLE, role)?;
        }
        Ok(())
    }

    /// The files of each rule of `table` that one of `calls` fires and `conversation` was not told yet, once a rule. Files
    /// that do not read are left to the hook of a later call, logged.
    pub fn reads(
        &self,
        table: &Table,
        conversation: &Conversation,
        calls: &[ToolCall],
    ) -> Vec<Reads> {
        let said = calls
            .iter()
            .flat_map(|call| table.said_on(call, &self.home));
        self.files(conversation, said)
    }

    /// The line of each rule without a file among `said` that `conversation` was not told yet, once a rule.
    pub fn untold<'t>(
        &self,
        conversation: &Conversation,
        said: impl IntoIterator<Item = Said<'t>>,
    ) -> Vec<Said<'t>> {
        let mut rules = BTreeSet::new();
        said.into_iter()
            .filter(|said| {
                said.files.is_empty()
                    && !self.is_marked(conversation, said.rule)
                    && rules.insert(said.rule)
            })
            .collect()
    }

    /// The files of each rule among `said` that `conversation` was not told yet, as [`Lines::reads`] gives them.
    pub fn files<'t>(
        &self,
        conversation: &Conversation,
        said: impl IntoIterator<Item = Said<'t>>,
    ) -> Vec<Reads> {
        let mut reads: Vec<Reads> = Vec::new();
        for said in said {
            if said.files.is_empty()
                || reads.iter().any(|read| read.rule == said.rule)
                || self.is_marked(conversation, said.rule)
            {
                continue;
            }
            let printed = said.files.iter().map(|file| {
                let file = self.home.join(file);
                fs::read_to_string(&file).map_err(LinesError::at(&file))
            });
            let printed = match printed.collect::<Result<String, _>>() {
                Ok(printed) => printed,
                Err(error) => {
                    tracing::warn!(%error, "a rule's file did not read");
                    continue;
                }
            };
            let named = said
                .files
                .iter()
                .map(|file| format!(" ~/{}", file.display()));
            reads.push(Reads {
                rule: said.rule.to_owned(),
                call: ShownCall {
                    command: format!("cat{}", named.collect::<String>()),
                    printed,
                },
            });
        }
        reads
    }

    /// What to add for `calls`: the line the last reply owes `conversation`, the one `mac`'s power does, then
    /// the one of each call, which waits for a later call when it does not fit the room left. A table that does
    /// not read adds nothing, logged.
    pub fn added(
        &self,
        build: &Build,
        conversation: &Conversation,
        calls: &[&ToolCall],
        mac: &Mac<'_>,
    ) -> Placed {
        let owed = self.owed(conversation).unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook: the line the last reply owes was not taken");
            None
        });
        let mut placed = Placed::default();
        let added = &mut placed.beside;
        added.extend(owed);
        if calls.is_empty() {
            return placed;
        }
        if let Some(table) = self.table(build, conversation) {
            if let Some(power) = &mac.power {
                match self.power(&table, conversation, power) {
                    Ok(line) => added.extend(line),
                    Err(error) => {
                        tracing::warn!(%error, "co hook: the battery's mark did not write")
                    }
                }
            }
            let mut rooms = self.rooms;
            for line in added.iter() {
                rooms.beside.take(&format!("{line}{GAP}"));
            }
            for call in calls {
                self.read(&table, conversation, call);
                match self.take(conversation, table.said_on(call, mac.disk), &mut rooms) {
                    Some(Line::Beside(line)) => {
                        added.push(line);
                        continue;
                    }
                    Some(Line::Behind(line)) => {
                        placed.behind.push(line);
                        continue;
                    }
                    None => {}
                }
                match self.tried(&table, conversation, call) {
                    Ok(line) => added.extend(line),
                    Err(error) => {
                        tracing::warn!(%error, "co hook: a failed command's mark did not write")
                    }
                }
            }
        }
        placed
    }

    /// What the transcript of `conversation`, which the hook input `text` names, gained since its last hook. One that
    /// does not read gives nothing, logged.
    pub fn gained(&self, conversation: &Conversation, text: &str) -> Gained {
        let Ok(input) = serde_json::from_str::<Named>(text) else {
            return Gained::default();
        };
        let recorded =
            Recorded::of(input.transcript_path, self.folder(conversation).join(READ));
        recorded.take().unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook: the transcript did not read");
            Gained::default()
        })
    }

    /// `shown` as `conversation` reads it: what precedes messages stands whole before the first ones since it opened or was
    /// compacted, and as one line before the others.
    pub fn messages(&self, conversation: &Conversation, shown: &Shown) -> String {
        let first = self.mark(conversation, HEADED).unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook: the mark of the first messages did not write");
            true
        });
        match first {
            true => shown.to_string(),
            false => shown.again(),
        }
    }

    /// The line a company message in `text` fires, which reaches `conversation` with it, when it fits `room`.
    pub fn heard(
        &self,
        build: &Build,
        conversation: &Conversation,
        text: &str,
        room: HookRoom,
    ) -> Option<String> {
        let table = self.table(build, conversation)?;
        let mut rooms = Rooms {
            beside: room,
            behind: HookRoom::none(),
        };
        match self.take(conversation, table.said_of(text), &mut rooms)? {
            Line::Beside(line) | Line::Behind(line) => Some(line),
        }
    }

    /// The rules of `build` for the role of `conversation`'s member, those for any role where it does not read; none when
    /// the table does not. Either is logged.
    fn table(&self, build: &Build, conversation: &Conversation) -> Option<Table> {
        let role = self.role(conversation).unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook: the member's role did not read");
            None
        });
        Table::of(build)
            .inspect_err(
                |error| tracing::warn!(%error, "co hook: the trigger rules did not read"),
            )
            .ok()
            .map(|table| table.for_role(role.as_deref()))
    }

    /// Counts each rule of `table` whose files `call` read itself as told, so `conversation` holds one copy.
    pub fn read(&self, table: &Table, conversation: &Conversation, call: &ToolCall) {
        let read = |said: &Said<'_>| said.files.iter().all(|file| call.reads_skill(file));
        if call.error.is_some() {
            return;
        }
        for said in table.said_files().filter(read) {
            if let Err(error) = self.mark(conversation, said.rule) {
                tracing::warn!(%error, "co hook: a line's mark did not write");
            }
        }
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
        if !self.mark(
            conversation,
            &format!("battery.{}.{step}", outage.since.as_second()),
        )? {
            return Ok(None);
        }
        self.mark(conversation, BATTERY)?;
        Ok(Some(format!("{line} {outage}")))
    }

    /// The first of `said` that `conversation` was not told yet and that fits `rooms`, now told. One whose files are too long for
    /// any hook's text stands behind the output. Without room there its files are named once, and it is told whole at a later
    /// call. A mark that does not write adds nothing, logged with its path.
    pub fn take<'t>(
        &self,
        conversation: &Conversation,
        said: impl Iterator<Item = Said<'t>>,
        rooms: &mut Rooms,
    ) -> Option<Line> {
        for said in said {
            if self.folder(conversation).join(said.rule).exists() {
                continue;
            }
            let Told { whole, named } = self.text(&said);
            let text = format!("{whole}{GAP}");
            let fits_a_hook = HookRoom::hook().take(&text);
            let named_mark = format!("{}{NAMED}", said.rule);
            let (line, mark) = if rooms.beside.take(&text) {
                (Line::Beside(whole), said.rule)
            } else if named.is_some() && rooms.behind.take(&text) {
                (Line::Behind(whole), said.rule)
            } else if let Some(named) = named.filter(|named| {
                !fits_a_hook
                    && !self.is_marked(conversation, &named_mark)
                    && rooms.beside.take(&format!("{named}{GAP}"))
            }) {
                (Line::Beside(named), &*named_mark)
            } else {
                continue;
            };
            match self.mark(conversation, mark) {
                Ok(true) => return Some(line),
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(%error, "co hook: a line's mark did not write")
                }
            }
        }
        None
    }

    /// What `said` tells. Behind either form stands each file that does not read.
    fn text(&self, said: &Said<'_>) -> Told {
        let line = said.line;
        let mut texts = String::new();
        let mut named = String::new();
        let mut unread = String::new();
        for file in said.files.iter().map(|file| self.home.join(file)) {
            match fs::read_to_string(&file) {
                Ok(text) => {
                    texts.push('\n');
                    texts.push_str(text.past_head());
                    named.push(' ');
                    named.push_str(&file.to_string_lossy());
                }
                Err(error) => {
                    tracing::warn!(file = %file.display(), %error, "co hook: a rule's file did not read");
                    unread.push_str(&format!(
                        "\nThe file {} did not read.",
                        file.display()
                    ));
                }
            }
        }
        if named.is_empty() {
            return Told {
                whole: format!("{line}{unread}"),
                named: None,
            };
        }
        Told {
            whole: format!("{line}\n{texts}{unread}"),
            named: Some(format!("{line} Read it whole:{named}{unread}")),
        }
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
        let ask =
            self.clear(conversation, &twice)? && self.write(conversation, ASKED, "")?;
        Ok(ask.then(|| {
            format!("`{command}` kept failing and now works. Would a line have saved you that? `co memory propose`")
        }))
    }

    /// Removes `conversation`'s file `name`: false when there was none.
    fn clear(&self, conversation: &Conversation, name: &str) -> Result<bool, LinesError> {
        let path = self.folder(conversation).join(name);
        let removed = fs::remove_file(&path)
            .if_there()
            .map_err(LinesError::at(&path))?;
        Ok(removed.is_some())
    }

    /// The role of `conversation`'s member; none for a session off the staff.
    pub(crate) fn role(
        &self,
        conversation: &Conversation,
    ) -> Result<Option<String>, LinesError> {
        let path = self.folder(conversation).join(ROLE);
        fs::read_to_string(&path)
            .if_there()
            .map_err(LinesError::at(&path))
    }

    /// Keeps the line `reply`, the last words of a turn, owes `conversation`, a manager's, whose replies the owner
    /// reads.
    pub fn replied(
        &self,
        table: &Table,
        conversation: &Conversation,
        reply: &str,
    ) -> Result<(), LinesError> {
        if self.role(conversation)?.as_deref() != Some(MANAGER) {
            return Ok(());
        }
        match table.owed_on(reply) {
            Some(line) => self.write(conversation, OWED, &line).map(drop),
            None => Ok(()),
        }
    }

    /// The line the last reply owes `conversation`, taken once.
    pub fn owed(
        &self,
        conversation: &Conversation,
    ) -> Result<Option<String>, LinesError> {
        self.taken(conversation, OWED)
    }

    /// The text of `conversation`'s file `name`, which goes; none where there is none.
    fn taken(
        &self,
        conversation: &Conversation,
        name: &str,
    ) -> Result<Option<String>, LinesError> {
        let path = self.folder(conversation).join(name);
        let text = fs::read_to_string(&path)
            .if_there()
            .map_err(LinesError::at(&path))?;
        if text.is_some() {
            fs::remove_file(&path).map_err(LinesError::at(&path))?;
        }
        Ok(text)
    }

    /// Notes that a call of `conversation` starts a workflow, for the hook that hears of the call's end.
    pub fn note_start(&self, conversation: &Conversation) -> Result<(), LinesError> {
        self.mark(conversation, STARTS).map(drop)
    }

    /// The runs that `call` of `conversation` started: those whose links it printed, where our gh started a workflow in it. Each
    /// link counts, also one that another command of the call printed: the output does not tell whose it is. A mark that does not
    /// read or go tells of none, logged.
    pub fn started(
        &self,
        conversation: &Conversation,
        call: &ToolCall,
    ) -> BTreeSet<RunRef> {
        let runs = call.runs();
        // A call beside the one that started it, which names no workflow or prints no link, does not take its mark.
        if runs.is_empty() || !call.names_workflow() {
            return BTreeSet::new();
        }
        let is_start = self.clear(conversation, STARTS).unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook: whether the call started a workflow is not known");
            false
        });
        match is_start {
            true => runs,
            false => BTreeSet::new(),
        }
    }

    /// Notes that the last act of `conversation`'s turn went through at `now`, for the hook that hears of the call's end.
    pub fn note_last(
        &self,
        conversation: &Conversation,
        now: Timestamp,
    ) -> Result<(), LinesError> {
        self.stamp(conversation, LAST, now)
    }

    /// Notes that a command of `conversation` failed at `now`, or left its caller more to do, for the hook that hears of the
    /// call's end.
    pub fn note_goes_on(
        &self,
        conversation: &Conversation,
        now: Timestamp,
    ) -> Result<(), LinesError> {
        self.stamp(conversation, GOES_ON, now)
    }

    /// Whether the last act of `conversation`'s turn went through since `began`, and no command beside it asks for more, taken
    /// once. The note of an earlier call, whose hook did not take it, goes too and tells nothing.
    pub fn take_last(
        &self,
        conversation: &Conversation,
        began: Timestamp,
    ) -> Result<bool, LinesError> {
        let is_since = |at: Option<String>| {
            at.is_some_and(|at| at.parse().is_ok_and(|at: Timestamp| at >= began))
        };
        let goes_on = is_since(self.taken(conversation, GOES_ON)?);
        let went_through = is_since(self.taken(conversation, LAST)?);
        Ok(went_through && !goes_on)
    }

    /// Notes that `conversation`'s turn ends with its last act at `now`.
    pub(crate) fn note_end(
        &self,
        conversation: &Conversation,
        now: Timestamp,
    ) -> Result<(), LinesError> {
        self.stamp(conversation, ENDED, now)
    }

    /// Notes that the turn goes on after all.
    pub(crate) fn end_no_turn(
        &self,
        conversation: &Conversation,
    ) -> Result<(), LinesError> {
        self.clear(conversation, ENDED).map(drop)
    }

    /// Whether `conversation`'s turn ended with its last act since `began`: the model reads nothing more of a call that began
    /// before that end.
    pub(crate) fn ended_since(
        &self,
        conversation: &Conversation,
        began: Timestamp,
    ) -> Result<bool, LinesError> {
        let path = self.folder(conversation).join(ENDED);
        let at = fs::read_to_string(&path)
            .if_there()
            .map_err(LinesError::at(&path))?;
        Ok(at.is_some_and(|at| at.parse().is_ok_and(|at: Timestamp| at >= began)))
    }

    /// Writes `now` as `conversation`'s file `name`, in place of an earlier one.
    fn stamp(
        &self,
        conversation: &Conversation,
        name: &str,
        now: Timestamp,
    ) -> Result<(), LinesError> {
        self.clear(conversation, name)?;
        self.write(conversation, name, &now.to_string()).map(drop)
    }

    /// Notes that a call of `conversation` marked `ids` read, for the hook that hears of the call's end.
    pub fn note_read(
        &self,
        conversation: &Conversation,
        ids: &[MessageId],
    ) -> Result<(), LinesError> {
        let folder = self.folder(conversation).join(READ_MAIL);
        folder.make_own().map_err(LinesError::at(&folder))?;
        for id in ids {
            let path = folder.join(id.to_string());
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&path)
                .map_err(LinesError::at(&path))?;
        }
        Ok(())
    }

    /// The messages that the calls of `conversation` marked read and that `is_own` tells to be the asking call's, each told
    /// once. The others stay for the calls beside it, and go with what else was said when the conversation is compacted. A note
    /// that does not read names none, logged.
    pub fn take_read(
        &self,
        conversation: &Conversation,
        is_own: impl Fn(&MessageId) -> bool,
    ) -> Vec<MessageId> {
        let folder = self.folder(conversation).join(READ_MAIL);
        self.noted(conversation)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "co hook: which messages the call read is not known");
                Vec::new()
            })
            .into_iter()
            .filter(|id| is_own(id))
            // Of two hooks that ask at once, the one that removes the file has the message.
            .filter(|id| fs::remove_file(folder.join(id.to_string())).is_ok())
            .collect()
    }

    /// The messages that calls of `conversation` marked read and no hook took yet, in the order of their ids.
    fn noted(&self, conversation: &Conversation) -> Result<Vec<MessageId>, LinesError> {
        let folder = self.folder(conversation).join(READ_MAIL);
        let Some(files) = fs::read_dir(&folder)
            .if_there()
            .map_err(LinesError::at(&folder))?
        else {
            return Ok(Vec::new());
        };
        let mut names = files
            .map(|file| Ok(file?.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<_>>>()
            .map_err(LinesError::at(&folder))?;
        names.sort();
        Ok(names.iter().filter_map(|name| name.parse().ok()).collect())
    }

    /// What `conversation`'s turn was last held on; nothing where it was never judged.
    pub(crate) fn held_on(
        &self,
        conversation: &Conversation,
    ) -> Result<HeldOn, LinesError> {
        let path = self.folder(conversation).join(HELD_ON);
        let text = fs::read_to_string(&path)
            .if_there()
            .map_err(LinesError::at(&path))?;
        // A file cut off half-way holds nothing: the next reply is judged anew.
        Ok(text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    /// Keeps `held` in place of what `conversation`'s turn was held on before.
    pub(crate) fn hold_on(
        &self,
        conversation: &Conversation,
        held: &HeldOn,
    ) -> Result<(), LinesError> {
        let path = self.folder(conversation).join(HELD_ON);
        let text =
            serde_json::to_string(held).map_err(|e| LinesError::at(&path)(e.into()))?;
        self.clear(conversation, HELD_ON)?;
        self.write(conversation, HELD_ON, &text).map(drop)
    }

    /// Marks that `conversation` was told `what`: false when it was told before.
    pub fn mark(
        &self,
        conversation: &Conversation,
        what: &str,
    ) -> Result<bool, LinesError> {
        self.write(conversation, what, "")
    }

    /// Whether `conversation` has the mark `what`.
    pub(crate) fn is_marked(&self, conversation: &Conversation, what: &str) -> bool {
        self.folder(conversation).join(what).exists()
    }

    /// Writes `text` as `conversation`'s new file `name`, a `0600` file in its `0700` folder: false when it is there.
    fn write(
        &self,
        conversation: &Conversation,
        name: &str,
        text: &str,
    ) -> Result<bool, LinesError> {
        let folder = self.folder(conversation);
        folder.make_own().map_err(LinesError::at(&folder))?;
        let path = folder.join(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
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
