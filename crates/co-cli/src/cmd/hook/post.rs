//! `hook prompt` and `hook post`: Claude Code's UserPromptSubmit and PostToolUse hooks. They add the member's unread
//! messages that this conversation holds no delivery of beside the prompt that starts a turn, or to the tool result the
//! working session reads next, so a message reaches a busy session with no wake of its own. A call that finds the
//! daemon's message log as the conversation's last ask left it reads one small file, stats the log and asks the daemon
//! nothing, unless that ask left a delivery on its way. A standing member's first call on a `.rs` file also adds the
//! Rust rules, once a conversation ([`Rules`]). While the curator's intake is live, a Write or Edit of a memory file
//! sends the file to the curator.

use std::fmt;
use std::fs::{self, DirBuilder, File};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::time::Duration;

use clap::Args;
use co_core::daemon::{Unanswered, ask};
use co_core::{Home, HookRoom, Refusal, Replace as _};
use co_memory::{MemoryFile, ToolUseId};
use co_messages::envelope::{PostAsk, PostRoute, Posted};
use co_messages::msg::shown::Shown;
use rustix::fs::{Mode, OFlags};
use serde::{Deserialize, Serialize};

use crate::Context;
use crate::cmd::hook::lines::Lines;
use crate::cmd::hook::mac::Mac;
use crate::cmd::hook::notes::{Brought, Showable};
use crate::cmd::hook::rules::{Rules, ToolCall};
use crate::cmd::memory::intake::Intake;
use crate::cmd::msg::Desk;

/// How long the ask of the daemon waits: a tool's result waits on it.
const DEADLINE: Duration = Duration::from_secs(2);
/// What separates the parts of one hook's text.
pub(crate) const GAP: &str = "\n\n";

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
    /// The words of the prompt; absent after a tool.
    #[serde(default)]
    prompt: Option<String>,
}

/// What Claude Code runs a hook for.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub(crate) enum Event {
    /// A tool returned: the text goes with its result.
    #[default]
    PostToolUse,
    /// A tool call failed: the text goes beside its error.
    PostToolUseFailure,
    /// A prompt came in, a person's or a mod's: the text goes beside it.
    UserPromptSubmit,
}

impl PostInput {
    /// The tool call's id.
    pub(crate) fn call(&self) -> Option<&ToolUseId> {
        self.tool_use_id.as_ref()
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
        if self.agent_id.is_some() || self.tool_use_id.as_ref().is_some_and(ToolUseId::is_mods) {
            return Ok(None);
        }
        let conversation = self.session_id.as_deref().ok_or(Skipped::Unnamed)?.parse()?;
        Ok(Some(conversation))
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

impl FromStr for Conversation {
    type Err = Skipped;

    fn from_str(id: &str) -> Result<Conversation, Skipped> {
        if (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            Ok(Conversation(id.to_owned()))
        } else {
            Err(Skipped::Named(id.chars().take(80).collect()))
        }
    }
}

/// How the daemon's message log stood at a conversation's last ask: a call that finds it so asks nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Cursor {
    /// The log.
    log: PathBuf,
    /// Its device: with its inode, a new log is another file.
    dev: u64,
    /// Its inode.
    ino: u64,
    /// Its length, which every record grows.
    len: u64,
}

impl Cursor {
    /// How `log` stands now.
    fn of(log: &Path) -> io::Result<Cursor> {
        let meta = fs::metadata(log)?;
        Ok(Cursor {
            log: log.to_owned(),
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
        })
    }

    /// The log `posted` names, as far as the daemon read it for its answer.
    fn read(posted: &Posted) -> io::Result<Cursor> {
        Ok(Cursor {
            len: posted.end,
            ..Cursor::of(&posted.log)?
        })
    }

    /// The cursor saved at `path`, opened never through a link; none while it is missing or does not parse.
    fn saved(path: &Path) -> Option<Cursor> {
        let fd = rustix::fs::open(path, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty()).ok()?;
        let mut text = Vec::new();
        File::from(fd).read_to_end(&mut text).ok()?;
        serde_json::from_slice(&text).ok()
    }

    /// Whether the log stands as it stood.
    fn holds(&self) -> bool {
        Cursor::of(&self.log).is_ok_and(|now| now == *self)
    }

    /// Saves the cursor at `path`.
    fn save(&self, path: &Path) -> io::Result<()> {
        Kept(path).replace(&serde_json::to_vec(self).map_err(io::Error::other)?)
    }
}

/// A small file the hooks of one conversation share.
pub(crate) struct Kept<'a>(pub(crate) &'a Path);

impl Kept<'_> {
    /// Writes `text` as a new `0600` file in the file's `0700` folder, renamed over the old one: a hook that runs beside
    /// this one reads the old text or the new.
    pub(crate) fn replace(&self, text: &[u8]) -> io::Result<()> {
        let folder = self.0.parent().unwrap_or(Path::new("."));
        DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        self.0.replace_with(text)
    }
}

/// Why a call added nothing, apart from finding nothing new.
#[derive(Debug)]
pub enum Skipped {
    /// Standard input did not read.
    Unread(io::Error),
    /// Standard input is no input of the hook's.
    Garbled(serde_json::Error),
    /// Standard input names no conversation.
    Unnamed,
    /// Standard input names a conversation no file may be named by: the name, cut short.
    Named(String),
    /// No store or session names the caller's daemon: why.
    Unplaced(String),
    /// The daemon did not answer.
    Unanswered(Unanswered),
}

impl fmt::Display for Skipped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Skipped::Unread(e) => write!(f, "standard input did not read: {e}"),
            Skipped::Garbled(e) => write!(f, "standard input is no input of this hook: {e}"),
            Skipped::Unnamed => write!(f, "standard input names no session_id"),
            Skipped::Named(name) => write!(f, "session_id {name:?} is no conversation id"),
            Skipped::Unplaced(why) => write!(f, "{why}"),
            Skipped::Unanswered(e) => write!(f, "the daemon did not say what is new: {e}"),
        }
    }
}

/// What Claude Code reads on standard output: text added beside the prompt or to the tool result.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Output {
    hook_specific_output: Added,
}

impl Output {
    /// `text` for the prompt or the tool call the hook event `event` reports.
    pub(crate) fn of(event: Event, text: String) -> Output {
        Output {
            hook_specific_output: Added {
                hook_event_name: event,
                additional_context: text,
            },
        }
    }

    /// Prints it as the hook's answer.
    pub(crate) fn print(&self, ctx: &mut Context<'_>) -> Result<(), Refusal> {
        let line = serde_json::to_string(self).map_err(|e| Refusal::new(format!("the output: {e}")))?;
        writeln!(ctx.out, "{line}").map_err(|e| Refusal::new(format!("the output did not print: {e}")))
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Added {
    hook_event_name: Event,
    additional_context: String,
}

impl PostHook {
    /// Answers the hook's input on standard input; one that does not read adds nothing, with one line on
    /// standard error.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        if let Err(e) = io::stdin().read_to_string(&mut text) {
            writeln!(io::stderr(), "co hook post: {}; nothing is added", Skipped::Unread(e)).ok();
            return Ok(ExitCode::SUCCESS);
        }
        self.answer(ctx, &text)
    }

    /// Sends a memory file the call wrote to the curator while the intake is live, then prints what to add to the
    /// prompt or tool result for the hook's input `text`: where the messages the call read are when its output went to a
    /// file, the Rust rules when the conversation is due them and the call touched a `.rs` file, the line of the
    /// trigger rule it fires, the messages with the line of the rule they fire, then the note the step needs; or
    /// nothing. A part that fails adds nothing, with one line on standard
    /// error, so the hook never holds a prompt or a tool's result.
    pub fn answer(self, ctx: &mut Context<'_>, text: &str) -> Result<ExitCode, Refusal> {
        let mut added = Vec::new();
        let mut event = Event::default();
        // The tool part reads apart from the input's routing fields, so a tool's own shape never holds the messages; a
        // call it does not fit adds no rules and leaves the mark for a later one.
        let call = serde_json::from_str::<ToolCall>(text).ok();
        if let Some(call) = &call {
            self.memory_file(ctx, call);
            added.extend(call.messages_in_file());
        }
        let placed = serde_json::from_str::<PostInput>(text)
            .map_err(Skipped::Garbled)
            .and_then(|input| {
                event = input.hook_event_name;
                Ok((input.conversation()?, input))
            })
            .and_then(|(conversation, input)| {
                let home = Home::of_env().map_err(|e| Skipped::Unplaced(e.to_string()))?;
                Ok(conversation.map(|conversation| (conversation, input, home)))
            });
        match placed {
            Ok(None) => {}
            Ok(Some((conversation, input, home))) => {
                let rules = Rules::of(&home);
                if rules.is_due(&conversation)
                    && let Some(call) = &call
                {
                    added.extend(rules.take(&conversation, call));
                }
                let lines = Lines::of(&home);
                let refused = lines.refused(&conversation, text);
                let calls: Vec<&ToolCall> = refused.iter().chain(&call).collect();
                added.extend(lines.added(
                    ctx.company.build(),
                    &conversation,
                    &calls,
                    &Mac::of(&ctx.company, &home),
                ));
                let mut room = HookRoom::hook();
                for part in &added {
                    room.take(&format!("{part}{GAP}"));
                }
                let mut steps: Vec<Brought<'_>> = input.step(call.as_ref()).into_iter().collect();
                steps.extend(refused.iter().map(Brought::refused));
                match self.post(ctx, &conversation, &home, room) {
                    Ok(shown) => {
                        steps.extend(
                            shown
                                .whole
                                .iter()
                                .map(|received| Brought::message(&received.message.text)),
                        );
                        if !shown.is_empty() {
                            let messages = shown.to_string();
                            room.take(&format!("{messages}{GAP}"));
                            let heard = lines.heard(ctx.company.build(), &conversation, &messages, room);
                            added.push(messages);
                            added.extend(heard);
                        }
                    }
                    Err(skipped) => {
                        writeln!(io::stderr(), "co hook post: {skipped}; nothing is added").ok();
                    }
                }
                let mut room = HookRoom::hook();
                room.take(&added.join(GAP));
                let showable = Showable {
                    company: &ctx.company,
                    home: &home,
                    conversation: &conversation,
                    call: input.call(),
                    room,
                };
                added.extend(showable.note(&steps));
            }
            Err(skipped) => {
                writeln!(io::stderr(), "co hook post: {skipped}; nothing is added").ok();
            }
        }
        if !added.is_empty() {
            Output::of(event, added.join(GAP)).print(ctx)?;
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Sends the memory file `call` wrote, a Write or Edit of a `.md` file in a Claude project's `memory` folder, to the
    /// curator while the intake is live; a send that fails is said on standard error, as the tool result never waits
    /// on it.
    fn memory_file(&self, ctx: &Context<'_>, call: &ToolCall) {
        let Some(path) = call.written() else {
            return;
        };
        let sent = ctx.company.home().and_then(|home| {
            let Some(file) = MemoryFile::at(home.path(), path) else {
                return Ok(None);
            };
            let Some(intake) = Intake::live(&ctx.company)? else {
                return Ok(None);
            };
            let who = ctx.company.reader().and_then(|store| ctx.company.caller(store)).ok();
            intake.memory_file(&file, who).map(Some)
        });
        Intake::said("hook post", sent);
    }

    /// The messages to add, within `room`; none when nothing is new. The cursor saves the log's
    /// length the daemon read for its answer, so a record appended since moves the log past it and the next call asks
    /// again; so it does while the answer says to, which saves no cursor.
    fn post(
        &self,
        ctx: &Context<'_>,
        conversation: &Conversation,
        home: &Home,
        room: HookRoom,
    ) -> Result<Shown, Skipped> {
        let unplaced = |e: &dyn fmt::Display| Skipped::Unplaced(e.to_string());
        let saved = home.post_cursors().join(&conversation.0);
        if Cursor::saved(&saved).is_some_and(|cursor| cursor.holds()) {
            return Ok(Shown::default());
        }
        let desk = Desk::of(ctx.company.env(), ctx.company.build()).map_err(|e| unplaced(&e))?;
        let daemon = desk
            .daemon()
            .map_err(|e| unplaced(&e))?
            .restarting_within(Duration::ZERO);
        let asked = PostAsk {
            conversation: conversation.0.parse().ok(),
            room,
        };
        let posted = ask::<PostRoute>(&daemon, &asked, DEADLINE).map_err(Skipped::Unanswered)?;
        if !posted.pending
            && let Err(error) = Cursor::read(&posted).and_then(|cursor| cursor.save(&saved))
        {
            writeln!(io::stderr(), "co hook post: the cursor {}: {error}", saved.display()).ok();
        }
        Ok(posted.shown)
    }
}
