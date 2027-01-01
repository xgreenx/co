//! `hook prompt` and `hook post`: Claude Code's UserPromptSubmit and PostToolUse hooks. They add the member's unread
//! messages that this conversation holds no delivery of beside the prompt that starts a turn, or to the tool result the
//! working session reads next, so a message reaches a busy session with no wake of its own. A call that finds the
//! daemon's message log as the conversation's last ask left it reads one small file, stats the log and asks the daemon
//! nothing, unless that ask left a delivery on its way. Every ten minutes such a call compares its session's settings
//! with the main checkout's too, and asks where they differ.

use std::{
    cell::LazyCell,
    fs,
    io::{
        self,
        Read as _,
        Write as _,
    },
    os::unix::fs::MetadataExt,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    str::FromStr,
    time::{
        Duration,
        Instant,
    },
};

use clap::Args;
use co_core::{
    Env,
    GitDir,
    Home,
    HookRoom,
    Lenient,
    Refusal,
    Refuses,
    Replace as _,
    SettingsStamp,
    ToolUseId,
    daemon::{
        Unanswered,
        ask,
    },
};
use co_github::Note;
use co_messages::{
    envelope::{
        PostAsk,
        PostRoute,
        Posted,
        Sender,
    },
    messages::Prompt,
    msg::{
        shown::{
            Shown,
            TooLongFor,
        },
        stamps::PATIENCE,
    },
    queue::{
        Item,
        OpenRoute,
    },
};
use co_review::{
    own_piece::GoesOn,
    reading::Printed,
};
use co_session::session::Thread;
use co_store::roster::Session;
use co_sys::{
    OwnFolder as _,
    PlainFile as _,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use crate::{
    Company,
    Context,
    cmd::{
        company::brief::Named,
        hook::{
            After,
            Behind,
            Block,
            StopHook,
            answers::Taker,
            call::ToolCall,
            lines::{
                Lines,
                Rooms,
            },
            long::{
                Answered,
                Long,
                Roomy,
            },
            longrun::{
                Ended,
                LongRuns,
            },
            mac::Mac,
            notes::{
                Brought,
                Showable,
            },
            refused::Gained,
            seen::{
                Seen,
                SeenPart,
            },
            settings::SETTINGS,
            step::Steps,
            triggers::PlainCode,
        },
        msg::Desk,
        staff::manager::{
            Fitted,
            Section,
        },
    },
};

/// How long the ask of the daemon waits: a tool's result waits on it.
const DEADLINE: Duration = Duration::from_secs(2);
/// How long the questions behind a turn's last act take at most, all together: Claude Code ends the hook after 10 s, and what
/// the daemon named by then would reach nobody.
const LAST_ACT: Duration = Duration::from_secs(6);
/// The folder in the home's cache of one file per Claude conversation: how the daemon's message log stood at its last ask.
const CURSORS: &str = "co/post";
/// What the mark of a clone begins with whose piece was looked at.
const PIECE: &str = "piece.of.";
/// What separates the parts of one hook's text.
pub(crate) const GAP: &str = "\n\n";

/// What a tool-result hook adds beside its output: trigger lines, long-run questions, and a live note.
pub(crate) struct HookAdditions<'a> {
    /// Whose company it is.
    pub(crate) company: &'a Company<'a>,
    /// The home that holds what each conversation was told.
    pub(crate) home: &'a Home,
    /// The conversation whose tool returned.
    pub(crate) conversation: &'a Conversation,
    /// The tool call's id, where the hook ran for one.
    pub(crate) call: Option<&'a ToolUseId>,
}

impl HookAdditions<'_> {
    /// Adds the trigger lines fired by `refused` and `call`, within the room left after `added`; one with a longer file goes behind
    /// the output, where `roomy` holds one.
    pub(crate) fn add_lines(
        &self,
        refused: &[ToolCall],
        call: Option<&ToolCall>,
        (added, roomy): (&mut Vec<String>, &mut Option<Roomy>),
    ) {
        let calls: Vec<&ToolCall> = refused.iter().chain(call).collect();
        let mut room = HookRoom::hook();
        for part in added.iter() {
            room.take(&format!("{part}{GAP}"));
        }
        let rooms = Rooms {
            beside: room,
            behind: roomy.as_ref().map_or(HookRoom::none(), Roomy::room),
        };
        let lines = Lines::of(self.home).within(rooms).added(
            self.company.build(),
            self.conversation,
            &calls,
            &Mac::of(self.company, self.home),
        );
        added.extend(lines.beside);
        if let Some(roomy) = roomy {
            for text in lines.behind {
                roomy.take(text);
            }
        }
    }

    /// Adds the line that names `co code` where `call`, from a shell in `cwd`, searches for a name that it prints, within the room
    /// left after `added`.
    pub(crate) fn add_code(
        &self,
        call: Option<&ToolCall>,
        cwd: Option<&str>,
        added: &mut Vec<String>,
    ) {
        let mut room = HookRoom::hook();
        room.take(&added.join(GAP));
        let lines = Lines::of(self.home);
        let line = call.and_then(|call| {
            let fits = |line: &str| room.take(&format!("{GAP}{line}"));
            lines.names_code(
                self.company,
                self.conversation,
                (call, cwd),
                (self.home, fits),
            )
        });
        added.extend(line);
    }

    /// Adds the questions of `runs` for `ended`, returning the room still free after them.
    pub(crate) fn add_questions(
        &self,
        runs: &LongRuns,
        ended: &[Ended],
        added: &mut Vec<String>,
    ) -> HookRoom {
        let mut room = HookRoom::hook();
        for part in added.iter() {
            room.take(&format!("{part}{GAP}"));
        }
        for question in runs.questions(self.company.build(), ended, room) {
            room.take(&format!("{question}{GAP}"));
            added.push(question);
        }
        room
    }

    /// Adds, once for each branch of a clone, that the file which `call` wrote is of another piece than the chat works on, within
    /// the room left after `added`. What the daemon did not answer or could not tell yet, as of a branch
    /// without an open request, or what found no room, is asked again at the next one.
    pub(crate) fn add_piece(&self, call: &ToolCall, added: &mut Vec<String>) {
        let clone = call.written().and_then(Path::parent).and_then(GitDir::of);
        let Some(clone) = clone else {
            return;
        };
        let head = fs::read_to_string(clone.own().join("HEAD")).unwrap_or_default();
        let Some(branch) = head.trim_end().strip_prefix("ref: refs/heads/") else {
            return;
        };
        // One name on the disk, short enough for it.
        let place = format!("{}\n{branch}", clone.checkout().display());
        let mark = format!("{PIECE}{}", hex::encode(Sha256::digest(place)));
        let lines = Lines::of(self.home);
        if lines.is_marked(self.conversation, &mark) {
            return;
        }
        let line = match self.company.edits_strange((&clone, branch), DEADLINE) {
            Ok(GoesOn::Unknown) => return,
            Ok(whose) => whose.elsewhere(),
            Err(error) => {
                tracing::debug!(%error, "whether an edit is of the piece that the chat works on is not known");
                return;
            }
        };
        let mut room = HookRoom::hook();
        room.take(&added.join(GAP));
        if line
            .as_ref()
            .is_some_and(|line| !room.take(&format!("{GAP}{line}")))
        {
            return;
        }
        added.extend(line);
        if let Err(error) = lines.mark(self.conversation, &mark) {
            tracing::warn!(%error, "co hook post: the look at a clone's piece is not marked");
        }
    }

    /// Adds a live note for `steps`, within the room left after `added`.
    pub(crate) fn add_note(&self, steps: &[Brought<'_>], added: &mut Vec<String>) {
        let mut room = HookRoom::hook();
        room.take(&added.join(GAP));
        let showable = Showable {
            company: self.company,
            home: self.home,
            conversation: self.conversation,
            call: self.call,
            room,
        };
        added.extend(showable.note(steps));
    }

    /// Whether the turn ended since a call `began`: what is told behind it then, nobody reads.
    pub(crate) fn is_over(&self, began: Option<Timestamp>) -> bool {
        began.is_some_and(|began| {
            Lines::of(self.home)
                .ended_since(self.conversation, began)
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "co hook: whether the turn ended is not known");
                    false
                })
        })
    }

    /// Adds the messages `shown`, the long ones behind the output, with the line of the rule they fire, then how the requests
    /// stand that they or `prompt` name, within `room`: the steps that the messages are.
    pub(crate) fn add_messages(
        &self,
        shown: &Shown,
        prompt: Option<&str>,
        mut room: HookRoom,
        (added, roomy): (&mut Vec<String>, &mut Option<Roomy>),
    ) -> Vec<Brought<'static>> {
        let brought = || shown.whole.iter().chain(&shown.behind);
        if !shown.is_empty() {
            let ours =
                brought().filter(|one| one.message.envelope.sender == Sender::Watcher);
            let headings = ours.flat_map(|one| Note::headings(&one.message.text));
            // Without it a review's hand-in tells them once more.
            if let Err(error) = Seen::of(self.home, self.conversation).told(headings) {
                tracing::warn!(%error, "co hook: what people wrote is not noted as told");
            }
            let lines = Lines::of(self.home);
            let behind = shown.text_behind();
            let is_behind = behind.as_ref().is_none_or(|text| {
                roomy.as_mut().is_some_and(|roomy| roomy.take(text.clone()))
            });
            let mut beside = shown.clone();
            if !is_behind {
                // It comes again, as the transcript shows none of it.
                tracing::warn!("co hook: a long message had no room behind the output");
                beside.behind.clear();
            }
            let messages = match beside.is_empty() {
                true => String::new(),
                false => lines.messages(self.conversation, &beside),
            };
            room.take(&format!("{messages}{GAP}"));
            let said = [messages.as_str(), behind.as_deref().unwrap_or_default()];
            let heard = lines.heard(
                self.company.build(),
                self.conversation,
                &said.join(GAP),
                room,
            );
            room.take(&format!("{}{GAP}", heard.as_deref().unwrap_or_default()));
            added.extend((!messages.is_empty()).then_some(messages));
            added.extend(heard);
        }
        let texts = || brought().map(|one| &*one.message.text);
        let named = Named::of(prompt.into_iter().chain(texts()));
        added.extend(self.stand(&named, room));
        texts().map(Brought::message).collect()
    }
}

/// `co hook prompt` and `co hook post`.
#[derive(Debug, Args)]
pub struct PostHook {}

/// Claude Code's hook input, the fields the hook reads. Its `session_id` names only the conversation's
/// cursor file: the daemon names whose messages it posts by its own walk of the caller's processes.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct PostInput {
    /// What the hook ran for.
    #[serde(default)]
    hook_event_name: Event,
    /// The Claude conversation whose tool returned.
    #[serde(default)]
    session_id: Option<String>,
    /// The subagent whose tool returned, absent on the main thread: a subagent's context ends with its task, so its
    /// tool results carry no messages.
    #[serde(default)]
    agent_id: Option<String>,
    /// The tool call's id, absent at a prompt. Claude Code runs the hook for a mod's own call too and drops what the
    /// hook adds there, so no model reads it.
    #[serde(default)]
    tool_use_id: Option<ToolUseId>,
    /// The folder the session stands in.
    #[serde(default)]
    cwd: Option<String>,
    /// How long the tool call took, in milliseconds.
    #[serde(default, deserialize_with = "Lenient::option")]
    duration_ms: Option<u64>,
    /// The words of the prompt; absent after a tool.
    #[serde(default)]
    prompt: Option<String>,
}

/// What Claude Code runs a hook for.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize,
)]
pub(crate) enum Event {
    /// A session starts, resumes, clears or compacts.
    SessionStart,
    /// A prompt came in, a person's or a mod's: the text goes beside it.
    UserPromptSubmit,
    /// A tool call is about to run.
    PreToolUse,
    /// A tool returned: the text goes with its result.
    #[default]
    PostToolUse,
    /// A tool call failed: the text goes beside its error.
    PostToolUseFailure,
    /// A turn would end.
    Stop,
    /// A conversation is about to be compacted.
    PreCompact,
}

impl Refuses for Skipped {}

impl PostInput {
    /// The tool call's id.
    pub(crate) fn call(&self) -> Option<&ToolUseId> {
        self.tool_use_id.as_ref()
    }

    /// The words of the prompt.
    pub(crate) fn prompt(&self) -> Option<&str> {
        self.prompt.as_deref()
    }

    /// When the call began, as far as its hook can tell at `now`; none where Claude Code does not say how long it took.
    pub(crate) fn began(&self, now: Timestamp) -> Option<Timestamp> {
        let took = Duration::from_millis(self.duration_ms?);
        now.checked_sub(took).ok()
    }

    /// The step the input is, `call` the tool call it holds: that call, or the prompt.
    pub(crate) fn step<'c>(&'c self, call: Option<&'c ToolCall>) -> Option<Brought<'c>> {
        match (call, self.prompt.as_deref()) {
            (Some(call), _) => Some(Brought::call(call, self.cwd.as_deref())),
            (None, Some(prompt)) => Some(Brought::message(prompt)),
            (None, None) => None,
        }
    }

    /// The conversation whose main thread called the tool; none for a subagent's call or a mod's.
    pub(crate) fn conversation(&self) -> Result<Option<Conversation>, Skipped> {
        if self.agent_id.is_some()
            || self.tool_use_id.as_ref().is_some_and(ToolUseId::is_mods)
        {
            return Ok(None);
        }
        let conversation = self
            .session_id
            .as_deref()
            .ok_or(Skipped::Unnamed)?
            .parse()?;
        Ok(Some(conversation))
    }

    /// What the hook ran for.
    pub(crate) fn event(&self) -> Event {
        self.hook_event_name
    }

    /// Who reads what the hook adds, and in which conversation; none for a mod's call.
    pub(crate) fn reader(&self) -> Option<(Conversation, Thread)> {
        if self.tool_use_id.as_ref().is_some_and(ToolUseId::is_mods) {
            return None;
        }
        let thread = self.agent_id.clone().map_or(Thread::Main, Thread::Sub);
        Some((self.session_id.as_deref()?.parse().ok()?, thread))
    }
}

/// A Claude conversation's id as a file name: letters, digits and `-`, at most 64 of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation(String);

impl Conversation {
    /// The id.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Conversation {
    /// The one that the command of `env` runs in; none outside of one.
    pub(crate) fn of_env(env: &Env) -> Option<Conversation> {
        let session = Session::from_env(env, None).ok()?;
        session.claude?.parse().ok()
    }
}

impl FromStr for Conversation {
    type Err = Skipped;

    fn from_str(id: &str) -> Result<Conversation, Skipped> {
        if (1..=64).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            Ok(Conversation(id.to_owned()))
        } else {
            Err(Skipped::Named(id.chars().take(80).collect()))
        }
    }
}

/// How the daemon's message log, the decisions log and the staff log stood at a conversation's last ask, and which settings
/// its session ran with: a call that finds all of them so asks nothing, but where the main checkout has other settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Cursor {
    messages: Stand,
    /// None while there was no decision.
    decisions: Option<Stand>,
    /// None where the daemon named none.
    #[serde(default)]
    staff: Option<Stand>,
    /// The stamp of the settings its session ran with; none where they had none.
    #[serde(default)]
    settings: Option<SettingsStamp>,
    /// When its session last asked, or found the main checkout's settings to be its own.
    #[serde(default)]
    compared: Option<Timestamp>,
}

/// How a log stood.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stand {
    /// The log.
    log: PathBuf,
    /// Its device: with its inode, a new log is another file.
    dev: u64,
    /// Its inode.
    ino: u64,
    /// Its length, which every record grows.
    len: u64,
}

impl Stand {
    /// How `log` stands now.
    fn of(log: &Path) -> io::Result<Stand> {
        let meta = fs::metadata(log)?;
        Ok(Stand {
            log: log.to_owned(),
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
        })
    }

    /// `log` as far as the daemon read it, `end` bytes.
    fn read(log: &Path, end: u64) -> io::Result<Stand> {
        Ok(Stand {
            len: end,
            ..Stand::of(log)?
        })
    }

    /// Whether the log stands as it stood.
    fn holds(&self) -> bool {
        Stand::of(&self.log).is_ok_and(|now| now == *self)
    }
}

impl Cursor {
    /// The logs `posted` names, as far as the daemon read them for its answer to `asked` at `now`.
    fn read(posted: &Posted, asked: &PostAsk, now: Timestamp) -> io::Result<Cursor> {
        let decisions = posted.decisions.as_ref();
        let staff = posted.staff.as_ref();
        Ok(Cursor {
            messages: Stand::read(&posted.log, posted.end)?,
            decisions: decisions
                .map(|log| Stand::read(&log.file, log.end))
                .transpose()?,
            staff: staff
                .map(|log| Stand::read(&log.file, log.end))
                .transpose()?,
            settings: asked.settings.clone(),
            compared: Some(now),
        })
    }

    /// The cursor saved at `path`, opened never through a link; none while it is missing or does not parse.
    fn saved(path: &Path) -> Option<Cursor> {
        let mut file = path.open_plain().ok()??;
        let mut text = Vec::new();
        file.read_to_end(&mut text).ok()?;
        serde_json::from_slice(&text).ok()
    }

    /// Whether the logs stand as they stood, and the session runs with the settings of its last ask.
    fn holds(&self, asked: &PostAsk) -> bool {
        self.settings == asked.settings
            && self.messages.holds()
            && self.decisions.as_ref().is_none_or(Stand::holds)
            && self.staff.as_ref().is_none_or(Stand::holds)
    }

    /// Whether the settings have to be compared again at `now`.
    fn is_due(&self, now: Timestamp) -> bool {
        self.compared
            .is_none_or(|compared| now.duration_since(compared) >= PATIENCE)
    }

    /// Saves the cursor at `path`, or says why not.
    fn save(&self, path: &Path) {
        let text = serde_json::to_vec(self).map_err(io::Error::other);
        if let Err(error) = text.and_then(|text| Kept(path).replace(&text)) {
            Cursor::unsaved(path, &error);
        }
    }

    /// Says that no cursor stands at `path`: the next call asks again.
    fn unsaved(path: &Path, error: &io::Error) {
        let path = path.display();
        writeln!(io::stderr(), "co hook: the cursor {path}: {error}").ok();
    }
}

/// A small file the hooks of one conversation share.
pub(crate) struct Kept<'a>(pub(crate) &'a Path);

impl Kept<'_> {
    /// Writes `text` as a new `0600` file in the file's `0700` folder, renamed over the
    /// old one: a hook that runs beside
    /// this one reads the old text or the new.
    pub(crate) fn replace(&self, text: &[u8]) -> io::Result<()> {
        let folder = self.0.parent().unwrap_or(Path::new("."));
        folder.make_own()?;
        self.0.replace_with(text)
    }

    /// Appends `record` to the file as one JSON line, in one write, making the `0600` file and its `0700` folder where
    /// they are missing.
    pub(crate) fn append(&self, record: &impl Serialize) -> io::Result<()> {
        self.0
            .append_line(serde_json::to_vec(record).map_err(io::Error::other)?)
    }
}

/// Why a call added nothing, apart from finding nothing new.
#[derive(Debug, Error)]
pub enum Skipped {
    /// Standard input did not read.
    #[error("standard input did not read: {0}")]
    Unread(#[source] io::Error),
    /// Standard input is no input of the hook's.
    #[error("standard input is no input of this hook: {0}")]
    Garbled(#[source] serde_json::Error),
    /// Standard input names no conversation.
    #[error("standard input names no session_id")]
    Unnamed,
    /// Standard input names a conversation no file may be named by: the name, cut short.
    #[error("session_id {0:?} is no conversation id")]
    Named(String),
    /// Neither the environment nor the user database names the caller's home.
    #[error(transparent)]
    Homeless(io::Error),
    /// No store or session names the caller's daemon.
    #[error(transparent)]
    Unplaced(#[from] Refusal),
    /// The daemon did not answer.
    #[error("the daemon did not say what is new: {0}")]
    Unanswered(#[source] Unanswered),
}

/// What Claude Code reads on standard output: text added beside the prompt or to the tool result.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Output {
    /// `false` where the turn ends with this call; Claude Code runs no Stop hook then.
    #[serde(rename = "continue", skip_serializing_if = "Option::is_none")]
    goes_on: Option<bool>,
    /// What the person reads of that end.
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_reason: Option<&'static str>,
    hook_specific_output: Added,
}

impl Output {
    /// `text` for the prompt or the tool call the hook event `event` reports.
    pub(crate) fn of(event: Event, text: String) -> Output {
        Output {
            goes_on: None,
            stop_reason: None,
            hook_specific_output: Added {
                hook_event_name: event,
                additional_context: Some(text).filter(|text| !text.is_empty()),
                updated_tool_output: None,
            },
        }
    }

    /// The same, where the conversation reads `answered` in place of what the tool answered.
    fn with(mut self, answered: Option<Answered>) -> Output {
        self.hook_specific_output.updated_tool_output = answered;
        self
    }

    /// The same, where `ends` says that the turn ends with this call.
    fn ending(mut self, ends: bool) -> Output {
        self.goes_on = ends.then_some(false);
        self.stop_reason = ends.then_some("The turn ends with its last act.");
        self
    }

    /// Whether it says nothing.
    fn is_empty(&self) -> bool {
        let Added {
            additional_context,
            updated_tool_output,
            ..
        } = &self.hook_specific_output;
        self.goes_on.is_none()
            && additional_context.is_none()
            && updated_tool_output.is_none()
    }

    /// Prints it as the hook's answer.
    pub(crate) fn print(&self, ctx: &mut Context<'_>) -> Result<(), Refusal> {
        let line = serde_json::to_string(self)
            .map_err(|e| Refusal::new(format!("the output: {e}")))?;
        writeln!(ctx.out, "{line}")
            .map_err(|e| Refusal::new(format!("the output did not print: {e}")))
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Added {
    hook_event_name: Event,
    #[serde(skip_serializing_if = "Option::is_none")]
    additional_context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    updated_tool_output: Option<Answered>,
}

impl PostHook {
    /// Answers the hook's input on standard input; one that does not read adds nothing, with one line on
    /// standard error.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        if let Err(e) = io::stdin().read_to_string(&mut text) {
            writeln!(
                io::stderr(),
                "co hook post: {}; nothing is added",
                Skipped::Unread(e)
            )
            .ok();
            return Ok(ExitCode::SUCCESS);
        }
        self.answer(ctx, &text)
    }

    /// Prints what to add to the prompt or tool result for the hook's input `text`: where the messages the call read
    /// are when its output went to a file, the line of the trigger rule it fires, the messages with the line of the rule
    /// they fire, then the note the step needs; or nothing. With them goes what the conversation reads in place of a long
    /// output. A turn whose last act this call was ends with it, where nothing was added and `co hook stop` would let it end;
    /// else what that would say is added. A part that fails adds nothing, with one line on standard
    /// error, so the hook never holds a prompt or a tool's result.
    pub fn answer(self, ctx: &mut Context<'_>, text: &str) -> Result<ExitCode, Refusal> {
        let started = Instant::now();
        let mut added = Vec::new();
        let mut event = Event::default();
        let mut ends = false;
        let mut taker = None;
        // The tool part reads apart from the input's routing fields, so a tool's own shape never holds the messages; a
        // call it does not fit fires no rule.
        let mut call = serde_json::from_str::<ToolCall>(text).ok();
        // As where Claude Code writes an output to a file, what follows reads it there.
        let mut reads = None;
        let mut roomy = None;
        let answered = Long::of(text).map(|Long { answered, file }| {
            // Its ends are read as any other output is.
            reads = call
                .as_ref()
                .zip(answered.printed())
                .map(|(call, ends)| call.reading(ends));
            let answer = call.as_mut().and_then(|call| call.tool_response.as_mut());
            if let Some(answer) = answer {
                answer.persisted_output_path = Some(file.display().to_string());
            }
            answered
        });
        let placed = serde_json::from_str::<PostInput>(text)
            .map_err(Skipped::Garbled)
            .and_then(|input| {
                event = input.hook_event_name;
                Ok((input.conversation()?, input))
            })
            .and_then(|(conversation, input)| {
                let home = Home::of_env().map_err(Skipped::Homeless)?;
                Ok(conversation.map(|conversation| (conversation, input, home)))
            });
        match placed {
            Ok(None) => {
                let input = serde_json::from_str::<PostInput>(text).ok();
                taker = input.zip(Home::of_env().ok()).and_then(|(input, home)| {
                    Taker::of((&input, call.as_ref()), &home, ctx.company.now())
                });
                if let Some(taker) = &mut taker {
                    let shown = Printed::of(ctx.company.env());
                    roomy = Roomy::of(text, answered.as_ref(), shown);
                    taker.takes(false, (&mut added, &mut roomy));
                }
                // A subagent's call.
                if let (Ok(input), Ok(home)) =
                    (serde_json::from_str::<PostInput>(text), Home::of_env())
                {
                    let steps = Steps::of(&ctx.company, &home);
                    steps.add_found(&input, &mut added);
                    steps.tell_input(&input, text);
                }
            }
            Ok(Some((_, input, _))) if self.is_stale(ctx, &input) => {
                Block::of("Every message that this prompt names is read.".to_owned())
                    .print(ctx)?;
                return Ok(ExitCode::SUCCESS);
            }
            Ok(Some((conversation, input, home))) => {
                let seen = Seen::of(&home, &conversation);
                for part in SeenPart::all(text) {
                    if let Err(error) = seen.add(&part) {
                        writeln!(
                            io::stderr(),
                            "co hook post: the part of a review is not noted, so it is printed again: {error}"
                        )
                        .ok();
                    }
                }
                let lines = Lines::of(&home);
                if let Some(call) = &call {
                    // A file that does not read is named with all.
                    let printed = LazyCell::new(|| call.printed());
                    let read = lines.take_read(&conversation, |id| {
                        let id = id.to_string();
                        printed.as_ref().is_none_or(|text| text.contains(&id))
                    });
                    added.extend(call.messages_in_file(&read));
                }
                let Gained { refused, ended } = lines.gained(&conversation, text);
                let runs = LongRuns::of(&home, &conversation);
                if let Some(call) = &call {
                    runs.stop(call);
                }
                if let (Some(id), Some(call), Some(folder)) =
                    (input.call(), &call, &input.cwd)
                {
                    runs.keep(
                        id,
                        call,
                        folder,
                        Duration::from_millis(input.duration_ms.unwrap_or_default()),
                    );
                }
                let additions = HookAdditions {
                    company: &ctx.company,
                    home: &home,
                    conversation: &conversation,
                    call: input.call(),
                };
                let shown = Printed::of(ctx.company.env());
                roomy = Roomy::of(text, answered.as_ref(), shown);
                let now = ctx.company.now();
                let is_over = additions.is_over(input.began(now));
                taker = Taker::of((&input, call.as_ref()), &home, now);
                if let Some(taker) = taker.as_mut().filter(|_| roomy.is_some()) {
                    taker.takes(is_over, (&mut added, &mut roomy));
                }
                additions.add_lines(&refused, call.as_ref(), (&mut added, &mut roomy));
                let reads = reads.as_ref().or(call.as_ref());
                let look = reads.and_then(|reads| Some((additions.look(reads)?, reads)));
                if let Some(call) = &call {
                    additions.add_piece(call, &mut added);
                }
                let room = additions.add_questions(&runs, &ended, &mut added);
                let mut steps: Vec<Brought<'_>> =
                    input.step(call.as_ref()).into_iter().collect();
                steps.extend(refused.iter().map(Brought::refused));
                let mut asked = PostAsk {
                    conversation: conversation.0.parse().ok(),
                    room,
                    runs: call
                        .as_ref()
                        .map(|call| lines.started(&conversation, call))
                        .unwrap_or_default(),
                    settings: SettingsStamp::in_env(ctx.company.env()),
                    long: match event {
                        Event::PostToolUse => roomy
                            .as_ref()
                            .and_then(Roomy::for_message)
                            .map_or(TooLongFor::Call, TooLongFor::Hook),
                        _ => TooLongFor::Turn,
                    },
                };
                let began = input.began(ctx.company.now());
                // Taken also where something was added: the note is of this call alone.
                let went_through = began.is_some_and(|began| {
                    call.as_ref().is_some_and(ToolCall::may_be_last)
                        && lines.take_last(&conversation, began).unwrap_or_else(|error| {
                            tracing::warn!(%error, "co hook post: whether the last act went through is not known");
                            false
                        })
                });
                let until = Instant::now() + LAST_ACT;
                let due = match went_through {
                    true => StopHook {}.due(ctx, text, until),
                    false => None,
                };
                let behind = Behind {
                    due: due.as_ref(),
                    until,
                };
                let moves = behind.moves();
                // The conversation that the chat moves to reads the messages.
                let is_left = is_over || moves;
                if is_left {
                    asked.room = HookRoom::none();
                }
                // Whoever started a run is known from this call alone.
                let posted = match is_left && asked.runs.is_empty() {
                    true => Ok(Shown::default()),
                    false => additions.post(&asked),
                };
                match posted {
                    Ok(shown) => steps.extend(additions.add_messages(
                        &shown,
                        input.prompt.as_deref(),
                        room,
                        (&mut added, &mut roomy),
                    )),
                    Err(skipped) => {
                        writeln!(
                            io::stderr(),
                            "co hook post: {skipped}; nothing is added"
                        )
                        .ok();
                    }
                }
                // Beside a call it takes the room of the messages, so they go first.
                if let Some(taker) = taker.as_mut().filter(|_| roomy.is_none()) {
                    taker.takes(is_over, (&mut added, &mut roomy));
                }
                // What was added waits for a chat that moves until it comes back.
                let is_said = call.as_ref().is_some_and(ToolCall::is_last);
                let is_bare =
                    added.is_empty() && roomy.as_ref().is_none_or(Roomy::is_bare);
                if went_through && (moves || is_said && is_bare) {
                    match self.ends(ctx, (&lines, &conversation), (behind, text)) {
                        Ok(After::Ends) => ends = true,
                        Ok(After::GoesOn(reason)) => added.extend(reason),
                        Err(why) => {
                            writeln!(
                                io::stderr(),
                                "co hook post: {why}; the turn goes on"
                            )
                            .ok();
                        }
                    }
                }
                if !ends {
                    if look.is_none() {
                        additions.add_code(
                            call.as_ref(),
                            input.cwd.as_deref(),
                            &mut added,
                        );
                    }
                    additions.add_note(&steps, &mut added);
                }
                // Last, so that it takes no message its room.
                if let Some((mut look, reads)) = look.filter(|_| !ends && !is_left) {
                    look.within = PlainCode::left(look.within, started.elapsed());
                    additions.add_beside(&look, (text, reads), &mut roomy, &mut added);
                }
                if !ends && !is_left {
                    let steps = Steps::of(&ctx.company, &home);
                    steps.add_found(&input, &mut added);
                    steps.tell_input(&input, text);
                }
            }
            Err(skipped) => {
                writeln!(io::stderr(), "co hook post: {skipped}; nothing is added").ok();
            }
        }
        let output = Output::of(event, added.join(GAP))
            .with(roomy.and_then(Roomy::answer).or(answered))
            .ending(ends);
        if !output.is_empty() {
            output.print(ctx)?;
        }
        if let Some(taker) = taker {
            taker.printed();
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Whether `input` is a prompt of the mod's that waited behind a turn which read all that it names, and nothing else that
    /// begins a turn came since. Where the daemon does not say, the prompt goes on.
    fn is_stale(&self, ctx: &Context<'_>, input: &PostInput) -> bool {
        let prompt = input.prompt.as_deref();
        let named = prompt.map(Prompt::named_in).unwrap_or_default();
        if input.hook_event_name != Event::UserPromptSubmit || named.is_empty() {
            return false;
        }
        let open = Desk::of(ctx.company.env(), ctx.company.build())
            .and_then(|desk| Ok(desk.daemon()?.restarting_within(Duration::ZERO)))
            .map_err(Skipped::from)
            .and_then(|daemon| {
                ask::<OpenRoute>(&daemon, &(), DEADLINE).map_err(Skipped::Unanswered)
            });
        match open {
            Ok(open) => !open.iter().any(|item| match item {
                Item::Unread { id, .. } => named.contains(id) || item.holds_a_turn(),
                Item::Ask { id, .. } => named.contains(id),
                Item::Learned { .. } => false,
            }),
            Err(error) => {
                tracing::warn!(%error, "co hook prompt: whether the messages it names are read is not known");
                false
            }
        }
    }

    /// What comes `behind` the last act of the turn whose hook input is `text`. From the first question on, a call beside the act
    /// is told no message, so that none comes between the questions and the end.
    fn ends(
        &self,
        ctx: &Context<'_>,
        (lines, conversation): (&Lines, &Conversation),
        (behind, text): (Behind<'_>, &str),
    ) -> Result<After, Refusal> {
        lines.note_end(conversation, ctx.company.now())?;
        let after = (StopHook {}).behind_last_act(ctx, text, behind);
        if !matches!(after, Ok(After::Ends)) {
            lines.end_no_turn(conversation)?;
        }
        after.map_err(Refusal::of)
    }
}

impl HookAdditions<'_> {
    /// How the requests `named` stand, as many as fit `room`; none where there is none, or the daemon keeps none of them. That
    /// it does not answer, or that some do not fit, is logged.
    fn stand(&self, named: &Named, mut room: HookRoom) -> Option<String> {
        if named.is_empty() {
            return None;
        }
        let ask = || -> Result<Section, Skipped> {
            let desk = Desk::of(self.company.env(), self.company.build())?;
            let daemon = desk.daemon()?.restarting_within(Duration::ZERO);
            named.stand(&daemon, DEADLINE).map_err(Skipped::Unanswered)
        };
        let section = ask()
            .inspect_err(|why| {
                tracing::warn!(%why, "co hook: how the requests stand is not told");
            })
            .ok()?;
        room.take(GAP);
        let Fitted { text, left_out } = section.fitted(room);
        if left_out > 0 {
            tracing::warn!(left_out, "co hook: how some requests stand does not fit");
        }
        (!text.is_empty()).then(|| text.trim_end().to_owned())
    }

    /// The messages `asked` for; none when nothing is new. A call that started a workflow's run asks the daemon even then,
    /// and so does one whose session took other settings over. One whose session kept its settings while the main checkout's changed asks every ten minutes,
    /// so that the daemon hears it goes on with older ones. The cursor saves the lengths of the logs the daemon read for
    /// its answer, so a line appended since moves a log past it and the next call asks again; so it does while the answer
    /// says to, which saves no cursor.
    pub(crate) fn post(&self, asked: &PostAsk) -> Result<Shown, Skipped> {
        let saved = self.home.cache(CURSORS).join(&self.conversation.0);
        let now = self.company.now();
        let quiet = asked.runs.is_empty();
        let cursor = quiet.then(|| Cursor::saved(&saved)).flatten();
        if let Some(cursor) = cursor.filter(|cursor| cursor.holds(asked)) {
            if !cursor.is_due(now) {
                return Ok(Shown::default());
            }
            let main = self.company.main_checkout().ok();
            let stamp =
                main.and_then(|main| SettingsStamp::in_file(&main.join(SETTINGS)));
            if stamp.is_none() || stamp == asked.settings {
                let compared = Some(now);
                Cursor { compared, ..cursor }.save(&saved);
                return Ok(Shown::default());
            }
        }
        let desk = Desk::of(self.company.env(), self.company.build())?;
        let daemon = desk.daemon()?.restarting_within(Duration::ZERO);
        let posted =
            ask::<PostRoute>(&daemon, asked, DEADLINE).map_err(Skipped::Unanswered)?;
        if !posted.pending {
            match Cursor::read(&posted, asked, now) {
                Ok(cursor) => cursor.save(&saved),
                Err(error) => Cursor::unsaved(&saved, &error),
            }
        }
        Ok(posted.shown)
    }
}
