//! `hook`: Claude Code's hooks into co. `hook stop` keeps a member's turn from ending, once, while its queue holds an
//! unread message that asks for something, an ask it owes or a closed task's answer it owes, and lets the turn end at
//! once under the owner's hold or a person's stop. Its block carries the unread messages' text. A notice or an offer
//! waits for the next wake on its own. A member whom `next_piece` in `routing.toml` names reads there which piece of work
//! it starts next, and the turn goes on with it. Before that it hears, once, of a row it took that no request, run or
//! wait moves on. `hook prompt` adds the member's unread messages beside its next prompt, `hook post` to its next tool
//! result, and `hook failed` to that of a call that failed, where it also says when a command's output lost its end.
//! A call with `--last` that went through ends the turn there: `hook post` asks what `hook stop` would.
//! `hook compact` puts a compaction off until the conversation has the size of its member's role, or of the review that it holds.
//! `hook write` refuses a write into Claude Code's own memory folders.
//! `hook triggers` prints where the plain trigger rules of `build/triggers.toml` fire in a conversation's transcript.
//! `hook settings` prints the settings that call them, and `hook clones` git's settings for the clones of the
//! repositories strangers read.

pub(crate) mod answers;
mod bare;
pub mod call;
pub mod compact;
pub mod failed;
pub mod heard;
mod last;
pub mod lines;
pub mod long;
pub mod longrun;
pub mod mac;
pub mod notes;
pub mod post;
pub mod refused;
pub mod searched;
pub mod seen;
pub mod settings;
pub mod shelltoml;
pub(crate) mod step;
pub mod triggers;
pub mod unlisted;
pub mod workplace;
pub mod write;

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Home,
    HookRoom,
    Lenient,
    Pid,
    Refusal,
    SettingsStamp,
    daemon::{
        Daemon,
        Unanswered,
        ask,
    },
};
use co_memory::finder::{
    About,
    FOUND,
};
use co_messages::{
    envelope::{
        EndedRoute,
        LentRoute,
        PostAsk,
        PostRoute,
        StandsRoute,
    },
    msg::shown::{
        Shown,
        TooLongFor,
    },
    queue::{
        Item,
        OpenRoute,
        QueueCheck,
    },
};
use co_review::{
    at_rest::RestRoute,
    fresh::{
        FreshAsk,
        FreshRoute,
        Over,
    },
    news::NewsRoute,
    next_piece::{
        PieceAsk,
        PieceRoute,
    },
};
use co_session::session::Thread;
use co_watch::calls::HearRoute;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::BTreeSet,
    io::{
        self,
        Read as _,
        Write as _,
    },
    path::PathBuf,
    process::ExitCode,
    time::{
        Duration,
        Instant,
    },
};
use thiserror::Error;

use crate::{
    Checked,
    Command,
    Context,
    Open,
    cmd::{
        hook::{
            answers::{
                BringHook,
                BroughtHook,
            },
            compact::{
                CompactHook,
                Fullness,
            },
            failed::FailedHook,
            lines::Lines,
            longrun::{
                InFlight,
                KeepsChat,
            },
            post::{
                Conversation,
                GAP,
                PostHook,
            },
            settings::{
                ClonesHook,
                SettingsHook,
            },
            step::Steps,
            triggers::{
                Table,
                TriggersHook,
            },
            unlisted::Unlisted,
            write::WriteHook,
        },
        msg::Desk,
    },
};

/// The folders in the home's cache that hold what is known of each conversation, under its name: each goes where the conversation
/// goes. The looks are first: a stop behind them leaves a new conversation without a look, never with one that it did not read.
pub const NOTED: [&str; 5] = [
    seen::LOOKS,
    seen::SEEN,
    lines::TOLD,
    answers::ANSWERS,
    FOUND,
];

/// How long each ask of the daemon waits: they answer at once or not at all, so the hook, its judge included, ends in the
/// 30 s `.claude/settings.json` gives it, and a headless wake's 4 h limit holds it many times over.
const DEADLINE: Duration = Duration::from_secs(5);

/// `hook`: Claude Code's hooks into co.
#[derive(Debug, Subcommand)]
pub enum HookArgs {
    /// Claude Code's hooks into co.
    #[command(subcommand, name = "hook")]
    Hook(Hook),
}

/// `co hook`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum Hook {
    /// Claude Code's Stop hook: reads its input on standard input and, while an unread message that asks for
    /// something, an owed ask or an owed answer on what it learned holds the turn, prints a block with the unread
    /// messages and each other open item; else nothing.
    Stop(StopHook),
    /// Claude Code's PostToolUse hook: reads its input on standard input and prints, as text added to the tool result,
    /// the caller's unread messages that this conversation holds no delivery of, each recorded as posted to it. In place of
    /// a command's long output it gives its two ends and the path of a file with all of it; a review that `co pr take`
    /// printed in the call stays whole. Where the call was the turn's last act, `--last`, and went through, it ends the turn,
    /// or adds what the Stop hook would hold it for. The answer that `co code` kept in the call goes whole behind its output, a
    /// subagent's too, where the session's mod did not bring it before. Else nothing.
    Post(PostHook),
    /// For the session's mod, behind a command and at the start of a turn: reads the call on standard input, as `hook post` does,
    /// with the files that the mod holds and the tokens that the conversation has left, and prints as a list of `file` and `text`
    /// each answer of `co code` that waits for its reader, whole.
    Bring(BringHook),
    /// For the session's mod, once a request of the model carried answers: reads their `files` on standard input and notes that
    /// the conversation holds them.
    Brought(BroughtHook),
    /// Claude Code's PostToolUseFailure hook: reads its input on standard input and, when a failed command's output
    /// may have lost its end to what Claude Code keeps of one, says so beside it, and adds the caller's unread messages as
    /// `hook post` does; else nothing.
    Failed(FailedHook),
    /// Claude Code's PreCompact hook: reads its input on standard input and, while the conversation is under the size
    /// that `build/roles.toml` names for its member's role, or for a review that it holds, prints a block that puts the compaction off; else nothing.
    Compact(CompactHook),
    /// Claude Code's UserPromptSubmit hook: `hook post`'s answer, as text added beside the prompt. A co without this
    /// name records no message as posted: Claude Code refuses a prompt's text that names a tool's event.
    Prompt(PostHook),
    /// Claude Code's PreToolUse hook: reads its input on standard input. While `build/memory.toml` has `only_way = true`,
    /// it refuses a file tool's write into Claude Code's own memory folders. Else nothing.
    Write(WriteHook),
    /// Reads a Claude Code transcript and prints, one JSON line each, where each rule of `build/triggers.toml` first
    /// fires in the lines asked: the line that fired it, the line its facts reach the conversation at, and the facts.
    Triggers(TriggersHook),
    /// Prints what `.claude/settings.json` holds so that Claude Code calls co: each hook, and git's settings as
    /// variables.
    Settings(SettingsHook),
    /// Prints `build/git-hooks/public.config`, git's settings for the company's checkout, from
    /// `build/git-hooks/company/config`, and for a clone of each repository strangers read: its commits' address and its
    /// hooks, from `build/git-hooks/program/config`.
    Clones(ClonesHook),
}

impl Command for HookArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match self {
            HookArgs::Hook(Hook::Stop(stop)) => stop.run(ctx),
            HookArgs::Hook(Hook::Post(post) | Hook::Prompt(post)) => post.run(ctx),
            HookArgs::Hook(Hook::Bring(bring)) => bring.run(ctx),
            HookArgs::Hook(Hook::Brought(brought)) => brought.run(ctx),
            HookArgs::Hook(Hook::Failed(failed)) => failed.run(ctx),
            HookArgs::Hook(Hook::Compact(compact)) => compact.run(ctx),
            HookArgs::Hook(Hook::Write(write)) => write.run(ctx),
            HookArgs::Hook(Hook::Triggers(triggers)) => triggers.run(ctx),
            HookArgs::Hook(Hook::Settings(settings)) => settings.run(ctx),
            HookArgs::Hook(Hook::Clones(clones)) => clones.run(ctx),
        }
    }
}

/// `co hook stop`.
#[derive(Debug, Args)]
pub struct StopHook {}

/// Claude Code's Stop hook input, the fields the hook reads. Its `session_id` only checks that the input belongs to
/// the conversation the process walk finds: the daemon names whose queue it reads by its own walk.
#[derive(Debug, Default, Deserialize)]
pub struct StopInput {
    /// The Claude conversation whose turn would end.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Whether the turn goes on from this hook's own block: then it ends, so the hook blocks a turn once.
    #[serde(default)]
    pub stop_hook_active: bool,
    /// The turn's last words.
    #[serde(default)]
    pub last_assistant_message: Option<String>,
    /// The conversation's transcript.
    #[serde(default)]
    pub transcript_path: Option<PathBuf>,
    /// What runs in the background of the chat. None where Claude Code writes it in a shape that co does not read.
    #[serde(default, deserialize_with = "Lenient::option")]
    pub background_tasks: Option<Vec<InFlight>>,
}

/// The block Claude Code reads on standard output: a turn that would end goes on, with `reason` as its next
/// instruction, and a compaction does not happen.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Block {
    decision: Decides,
    /// What the session reads.
    pub(crate) reason: String,
}

/// The one thing that a block decides.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Decides {
    Block,
}

impl Block {
    /// The block for `reason`.
    pub(crate) fn of(reason: String) -> Block {
        Block {
            decision: Decides::Block,
            reason,
        }
    }

    /// The one that a hook `printed`; none where it let the turn end.
    pub(crate) fn read(printed: &[u8]) -> Option<Block> {
        serde_json::from_slice(printed).ok()
    }

    /// Prints it.
    pub(crate) fn print(&self, ctx: &mut Context<'_>) -> Result<(), Refusal> {
        let line = serde_json::to_string(self)
            .map_err(|e| Refusal::new(format!("the block: {e}")))?;
        writeln!(ctx.out, "{line}")
            .map_err(|e| Refusal::new(format!("the block did not print: {e}")))
    }
}

/// Why the hook let a turn end without the caller's queue.
#[derive(Debug, Error)]
pub enum Allowed {
    /// Standard input did not read.
    #[error("standard input did not read: {0}")]
    Unread(#[source] io::Error),
    /// Standard input is no Stop hook input.
    #[error("standard input is no Stop hook input: {0}")]
    Garbled(#[source] serde_json::Error),
    /// Standard input names another conversation than the one the process walk finds.
    #[error(
        "standard input names conversation {given}, but this process runs in {walked}"
    )]
    Elsewhere {
        /// The conversation standard input names.
        given: String,
        /// The conversation the walk finds.
        walked: String,
    },
    /// No store or session names the caller's daemon.
    #[error(transparent)]
    Unplaced(#[from] Refusal),
    /// The daemon did not answer.
    #[error("the daemon did not say what your queue holds: {0}")]
    Unanswered(#[source] Unanswered),
}

/// What ends a turn.
#[derive(Clone, Copy, Debug)]
enum EndsBy<'a> {
    /// The model's last words.
    Words,
    /// The turn's last act.
    Act(Behind<'a>),
}

/// What is known behind the last act of a turn.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Behind<'a> {
    /// What leaves the conversation to nobody.
    pub(crate) due: Option<&'a Over>,
    /// No question of the daemon waits longer.
    pub(crate) until: Instant,
}

impl Behind<'_> {
    /// Whether the chat goes on in another conversation, which reads every message that comes from now on.
    pub(crate) fn moves(&self) -> bool {
        self.due.is_some()
    }

    /// How long the next ask of the daemon waits.
    fn deadline(&self) -> Duration {
        DEADLINE.min(self.until.saturating_duration_since(Instant::now()))
    }
}

impl EndsBy<'_> {
    /// How long the next ask of the daemon waits.
    fn deadline(self) -> Duration {
        match self {
            EndsBy::Words => DEADLINE,
            EndsBy::Act(behind) => behind.deadline(),
        }
    }
}

/// What a chat that is due another conversation leaves to that one.
trait TakesAlong {
    /// Whether `item` holds no turn here: the next conversation reads it, or it asks for the review that the chat goes on with.
    fn takes_along(&self, item: &Item) -> bool;
}

impl TakesAlong for Over {
    fn takes_along(&self, item: &Item) -> bool {
        match (item, self) {
            (Item::Unread { .. }, _) => true,
            (
                Item::Ask {
                    review: Some(asked),
                    ..
                },
                Over::Seat(seat),
            ) => seat.change.pull_request() == Some(&asked.pr),
            (Item::Ask { .. } | Item::Learned { .. }, _) => false,
        }
    }
}

/// What comes behind the last act of a turn.
#[derive(Debug)]
pub(crate) enum After {
    /// The turn ends.
    Ends,
    /// It goes on, with what the member reads of why, where the results of its calls do not tell.
    GoesOn(Option<String>),
}

impl StopHook {
    /// Prints the block, or nothing. Every failure lets the turn end, with one line on standard error, so the hook
    /// never traps a session.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        let decided = io::stdin()
            .read_to_string(&mut text)
            .map_err(Allowed::Unread)
            .and_then(|_| {
                self.replied(ctx, &text);
                self.told(ctx, &text);
                self.decide(ctx, &text, EndsBy::Words)
            });
        match decided {
            Ok(None) => {}
            Ok(Some(reason)) => Block::of(reason).print(ctx)?,
            Err(allowed) => {
                writeln!(io::stderr(), "co hook stop: {allowed}; the turn ends").ok();
            }
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Keeps the line the turn's last words owe the conversation; a step that fails is logged, as the turn ends
    /// either way.
    fn replied(&self, ctx: &Context<'_>, text: &str) {
        let Ok(input) = serde_json::from_str::<StopInput>(text) else {
            return;
        };
        let conversation = input
            .session_id
            .as_deref()
            .and_then(|id| id.parse::<Conversation>().ok());
        let (Some(conversation), Some(reply)) =
            (conversation, input.last_assistant_message)
        else {
            return;
        };
        let kept = Home::of_env()
            .map_err(|error| Refusal::new(format!("the home folder: {error}")))
            .and_then(|home| {
                let table = Table::of(ctx.company.build())?;
                let kept = Lines::of(&home).replied(&table, &conversation, &reply);
                kept.map_err(Refusal::from)
            });
        if let Err(error) = kept {
            tracing::warn!(%error, "co hook stop: the reply's line was not kept");
        }
    }

    /// Tells the daemon of the words that end the turn: what a look finds for them waits for the next prompt and wakes nobody.
    fn told(&self, ctx: &Context<'_>, text: &str) {
        let input = serde_json::from_str::<StopInput>(text).ok();
        let step =
            input.and_then(|input| input.session_id.zip(input.last_assistant_message));
        if let (Some((conversation, words)), Ok(home)) = (step, Home::of_env()) {
            let steps = Steps::of(&ctx.company, &home);
            steps.tell(&conversation, Thread::Main, About::Words(words));
        }
    }

    /// What the caller reads when its turn goes on; none when it ends.
    fn decide(
        &self,
        ctx: &Context<'_>,
        text: &str,
        by: EndsBy<'_>,
    ) -> Result<Option<String>, Allowed> {
        let input: StopInput = serde_json::from_str(text).map_err(Allowed::Garbled)?;
        if input.session_id.is_some() {
            let walked = crate::Company::user_records()
                .ok()
                .and_then(|records| records.conversation(&Pid::own().ancestors(), None));
            input.matches(walked.as_deref())?;
        }
        let desk = Desk::of(ctx.company.env(), ctx.company.build())?;
        let daemon = desk.daemon()?.restarting_within(Duration::ZERO);
        // This turn ended normally, so its plan answers: the ringer rings again the sessions a usage limit stopped, and
        // no ring wakes this one for a message the turn read. A daemon that cannot count it fails the queue's ask below
        // too, which says so. Behind an act the model has answered nothing yet, and the turn may go on.
        if let EndsBy::Words = by {
            ask::<EndedRoute>(&daemon, &(), by.deadline()).ok();
        }
        let unlisted = self.unlisted(ctx, &input);
        // The owner's hold and a person's stop each say to end the turn: a block on unread lines would trap the member.
        if ask::<StandsRoute>(&daemon, &(), by.deadline())
            .map_err(Allowed::Unanswered)?
            .is_some()
        {
            return Ok(None);
        }
        // Such a chat writes the summary that it is asked for: what its member goes on with waits for its own conversation.
        let is_lent = ask::<LentRoute>(&daemon, &(), by.deadline()).unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook stop: whether the chat holds a lent conversation was not read");
            false
        });
        if is_lent && input.stop_hook_active {
            return Ok(None);
        }
        let unlisted = unlisted.filter(|_| !is_lent);
        let due = match by {
            _ if is_lent => None,
            EndsBy::Words => input.due(&daemon, by.deadline()),
            EndsBy::Act(behind) => behind.due.cloned(),
        };
        let goes_on = || match is_lent {
            true => Vec::new(),
            false => input.goes_on(ctx, &daemon, due.as_ref(), by),
        };
        let moves = due.is_some();
        if moves && input.stop_hook_active {
            return Ok(None);
        }
        let asked = unlisted
            .filter(|_| !moves)
            .and_then(|unlisted| unlisted.asked(ctx, &daemon));
        if input.stop_hook_active {
            let parts: Vec<String> = asked
                .into_iter()
                .chain(input.next_piece(ctx, &daemon, by))
                .collect();
            return Ok((!parts.is_empty()).then(|| parts.join(GAP)));
        }
        let mut open =
            ask::<OpenRoute>(&daemon, &(), by.deadline()).map_err(Allowed::Unanswered)?;
        if let Some(due) = &due {
            open.retain(|item| !due.takes_along(item));
        }
        // A notice or an offer alone waits for the next wake; once another item blocks, the block carries it too.
        if !open.iter().any(Item::holds_a_turn) {
            let parts: Vec<String> = asked.into_iter().chain(goes_on()).collect();
            return Ok((!parts.is_empty()).then(|| parts.join(GAP)));
        }
        let mut room = HookRoom::hook();
        let carried = match open.iter().any(|item| matches!(item, Item::Unread { .. }))
            && room.take(&format!("{}{GAP}", Open(&open)))
        {
            true => {
                let asked = PostAsk {
                    conversation: input
                        .session_id
                        .as_deref()
                        .and_then(|id| id.parse().ok()),
                    room,
                    runs: BTreeSet::new(),
                    settings: SettingsStamp::in_env(ctx.company.env()),
                    long: TooLongFor::Now,
                };
                // A daemon that does not say what they hold leaves each named in the list.
                ask::<PostRoute>(&daemon, &asked, by.deadline())
                    .map_or_else(|_| Shown::default(), |posted| posted.shown)
            }
            false => Shown::default(),
        };
        let left: Vec<Item> = open
            .into_iter()
            .filter(|item| !matches!(item, Item::Unread { id, .. } if carried.ids().any(|carried| carried == *id)))
            .collect();
        let list = (!left.is_empty()).then(|| Open(&left).to_string());
        let conversation = input
            .session_id
            .as_deref()
            .and_then(|id| id.parse::<Conversation>().ok());
        let messages = (!carried.is_empty()).then(|| {
            conversation.zip(Home::of_env().ok()).map_or_else(
                || carried.to_string(),
                |(conversation, home)| Lines::of(&home).messages(&conversation, &carried),
            )
        });
        let parts: Vec<String> = messages
            .into_iter()
            .chain(list)
            .chain(asked)
            .chain(goes_on())
            .collect();
        Ok(Some(parts.join(GAP)))
    }

    /// What leaves the conversation of the turn whose hook input is `text` to nobody, asked behind an act that may have moved the
    /// chat; none where the daemon does not say.
    pub(crate) fn due(
        &self,
        ctx: &Context<'_>,
        text: &str,
        until: Instant,
    ) -> Option<Over> {
        let input: StopInput = serde_json::from_str(text).ok()?;
        let desk = Desk::of(ctx.company.env(), ctx.company.build()).ok()?;
        let daemon = desk.daemon().ok()?.restarting_within(Duration::ZERO);
        input.due(&daemon, Behind { due: None, until }.deadline())
    }

    /// What comes behind the last act of a turn, whose hook input is `text`: the turn ends where [`StopHook::decide`] would let
    /// it end and every message is read. One that a call beside the act brought is not, though the transcript holds it: the model
    /// answered nothing since. Those that no transcript holds yet are read where a chat that moves goes on.
    pub(crate) fn behind_last_act(
        &self,
        ctx: &Context<'_>,
        text: &str,
        behind: Behind<'_>,
    ) -> Result<After, Allowed> {
        let by = EndsBy::Act(behind);
        let desk = Desk::of(ctx.company.env(), ctx.company.build())?;
        let daemon = desk.daemon()?.restarting_within(Duration::ZERO);
        let open =
            ask::<OpenRoute>(&daemon, &(), by.deadline()).map_err(Allowed::Unanswered)?;
        let is_read_first = |item: &Item| match item {
            Item::Unread { landed, .. } => !behind.moves() || landed.is_some(),
            Item::Ask { .. } | Item::Learned { .. } => false,
        };
        if open.iter().any(is_read_first) {
            return Ok(After::GoesOn(None));
        }
        let reason = self.decide(ctx, text, by)?;
        if reason.is_some() {
            return Ok(After::GoesOn(reason));
        }
        ask::<EndedRoute>(&daemon, &(), by.deadline()).map_err(Allowed::Unanswered)?;
        Ok(After::Ends)
    }

    /// The turn's last words, where they may hold it; none where nobody holds the caller's role or that did not read.
    fn unlisted(&self, ctx: &Context<'_>, input: &StopInput) -> Option<Unlisted> {
        let conversation = input.session_id.as_deref()?.parse::<Conversation>().ok()?;
        let reply = input.last_assistant_message.clone()?;
        let home = Home::of_env().ok()?;
        Unlisted::of(ctx.company.build(), home, conversation, reply)
            .inspect_err(|error| tracing::warn!(%error, "co hook stop: whose replies are judged was not read"))
            .ok()
            .flatten()
    }
}

impl StopInput {
    /// What a turn that ends goes on with: what the caller left with nobody, and its next piece, unless that names a
    /// row, which comes first; then the news of the tasks it runs that the owner has not been told. One whose next piece
    /// goes on in another conversation is told what keeps its chat, and nothing else: it would begin the piece here.
    fn goes_on(
        &self,
        ctx: &Context<'_>,
        daemon: &impl Daemon,
        due: Option<&Over>,
        by: EndsBy<'_>,
    ) -> Vec<String> {
        let tasks = self.background_tasks.as_deref().unwrap_or_default();
        if due.is_some() {
            let keeps = KeepsChat::told_beside(daemon, by.deadline(), tasks);
            return keeps.into_iter().collect();
        }
        let rest = ask::<RestRoute>(daemon, &(), by.deadline())
            .inspect_err(|error| tracing::warn!(%error, "co hook stop: what the caller left with nobody was not read"))
            .ok()
            .flatten();
        let begun = rest.as_ref().is_some_and(|rest| !rest.rows.is_empty());
        let piece = match begun {
            true => None,
            false => self.next_piece(ctx, daemon, by),
        };
        let news = ask::<NewsRoute>(daemon, &(), by.deadline())
            .inspect_err(|error| tracing::warn!(%error, "co hook stop: the news of the caller's tasks was not read"))
            .ok()
            .flatten()
            .map(|news| news.line);
        rest.map(|rest| rest.line)
            .into_iter()
            .chain(piece)
            .chain(news)
            .chain(KeepsChat::told_at_rest(daemon, by.deadline(), tasks))
            .collect()
    }

    /// What leaves the caller's conversation to nobody; none where its memory is needed still.
    fn due(&self, daemon: &impl Daemon, within: Duration) -> Option<Over> {
        let asked = FreshAsk {
            conversation: self.session_id.clone()?,
            clears: false,
        };
        ask::<FreshRoute>(daemon, &asked, within)
            .inspect_err(|error| tracing::warn!(%error, "co hook stop: whether a new conversation is due was not read"))
            .ok()
            .flatten()
    }

    /// A review that is open to the caller, else its next piece of work, which the turn goes on with; none for a
    /// conversation that is nearly full, which its own summary interrupts soon. It is named once, so it is asked for only
    /// where the block that names it follows.
    fn next_piece(
        &self,
        ctx: &Context<'_>,
        daemon: &impl Daemon,
        by: EndsBy<'_>,
    ) -> Option<String> {
        let full = self.is_nearly_full(ctx, by).unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook stop: how full the conversation is was not read");
            true
        });
        if full {
            return None;
        }
        // Someone else's request waits for the review: it goes before a piece of its own.
        let review = ask::<HearRoute>(daemon, &(), by.deadline())
            // A daemon of a version before this route refuses it.
            .inspect_err(|error| tracing::debug!(%error, "co hook stop: no open review was told"))
            .ok()
            .flatten();
        if review.is_some() {
            return review;
        }
        let when = match self.stop_hook_active {
            true => PieceAsk::KeptGoing,
            false => PieceAsk::Ended,
        };
        ask::<PieceRoute>(daemon, &when, by.deadline())
            .inspect_err(
                |error| tracing::warn!(%error, "co hook stop: no next piece was named"),
            )
            .ok()
            .flatten()
            .map(|piece| piece.line)
    }

    /// Whether the conversation is compacted soon; not where nothing says at which size, or how large it is.
    fn is_nearly_full(&self, ctx: &Context<'_>, by: EndsBy<'_>) -> Result<bool, Refusal> {
        let conversation = self
            .session_id
            .as_deref()
            .and_then(|id| id.parse::<Conversation>().ok());
        let (Some(conversation), Some(path)) = (conversation, &self.transcript_path)
        else {
            return Ok(false);
        };
        let full = Fullness::of(ctx, &conversation, path.clone(), by.deadline())?;
        Ok(full.is_some_and(|full| full.compaction.is_near(full.tokens)))
    }

    /// Refused when it names another conversation than `walked`, the one the process walk finds. An input or a walk
    /// that names none passes: the daemon reads the queue of the caller its own walk finds either way.
    pub fn matches(&self, walked: Option<&str>) -> Result<(), Allowed> {
        match (self.session_id.as_deref(), walked) {
            (Some(given), Some(walked)) if given != walked => Err(Allowed::Elsewhere {
                given: given.to_owned(),
                walked: walked.to_owned(),
            }),
            _ => Ok(()),
        }
    }
}
