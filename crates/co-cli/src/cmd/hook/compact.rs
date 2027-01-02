//! `hook compact`: Claude Code's PreCompact hook. Every session starts with one window, and a compaction it begins there
//! waits while the conversation is under the size that `roles.toml` names for its member's role, or for a review that it holds.

use std::{
    io::{
        self,
        Read as _,
        Write as _,
    },
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    Compaction,
    Home,
    Refusal,
    daemon::ask,
};
use co_review::fresh::ReviewsRoute;
use co_session::{
    ContextSize,
    transcript::Transcript,
};
use co_watch::conversations::exchange::Crowded;
use serde::Deserialize;

use crate::{
    Context,
    cmd::{
        hook::{
            Block,
            lines::Lines,
            post::{
                Conversation,
                PostInput,
            },
        },
        msg::Desk,
    },
};

/// How long the hook waits for the daemon. Claude Code ends the hook after 10 s and compacts then.
const DEADLINE: Duration = Duration::from_secs(3);

/// How large a conversation is, and when it is compacted.
pub(crate) struct Fullness {
    /// The tokens its last call read, or about those that each conversation begins with where none tells.
    pub(crate) tokens: u64,
    /// About how many it holds with what came since, such as a review that was laid whole.
    about: u64,
    /// Whether the model refused it since that call, as longer than it takes.
    is_too_long: bool,
    /// The size that its member's role gives it, or the review that it holds.
    pub(crate) compaction: Compaction,
}

impl Fullness {
    /// `conversation`, whose transcript is at `path`; none where `roles.toml` leaves it to Claude Code when it is compacted. The
    /// daemon says within `within` whether it holds a review, and is asked only where that counts. Where it does not say, the
    /// conversation has the size of one that does: a later call asks again, while a summary stays.
    pub(crate) fn of(
        ctx: &Context<'_>,
        conversation: &Conversation,
        path: PathBuf,
        within: Duration,
    ) -> Result<Option<Fullness>, Refusal> {
        let home =
            Home::of_env().map_err(|e| Refusal::new(format!("the home folder: {e}")))?;
        let role = Lines::of(&home).role(conversation)?;
        let Some(compaction) = ctx.company.build().compaction(role.as_deref())? else {
            return Ok(None);
        };
        let ContextSize {
            read,
            since,
            is_too_long,
        } = Transcript::at(path)
            .size()
            .map_err(|e| Refusal::new(format!("the transcript did not read: {e}")))?;
        let length = ctx.company.build().review_length()?;
        let since = usize::try_from(since).unwrap_or(usize::MAX);
        let tokens = read.unwrap_or(Crowded::BEGINS);
        let about = tokens.saturating_add(length.tokens_in(since));
        // A session without a role is nobody's whom a review is given.
        let counts = role.is_some() && compaction.goes_by_use(about);
        let reviews = counts
            && Fullness::reviews(ctx, conversation, within).unwrap_or_else(|error| {
                tracing::warn!(%error, "co hook: whether the conversation holds a review is not known");
                true
            });
        let compaction = match reviews {
            true => compaction.of_review(),
            false => compaction,
        };
        Ok(Some(Fullness {
            tokens,
            about,
            is_too_long,
            compaction,
        }))
    }

    /// Whether `conversation` holds a review, as the daemon says.
    fn reviews(
        ctx: &Context<'_>,
        conversation: &Conversation,
        within: Duration,
    ) -> Result<bool, Refusal> {
        let desk = Desk::of(ctx.company.env(), ctx.company.build())?;
        let daemon = desk.daemon()?.restarting_within(Duration::ZERO);
        let conversation = conversation.as_str().to_owned();
        ask::<ReviewsRoute>(&daemon, &conversation, within).map_err(Refusal::of)
    }
}

/// `co hook compact`.
#[derive(Debug, Args)]
pub struct CompactHook {}

/// Claude Code's PreCompact hook input, the fields the hook reads.
#[derive(Debug, Deserialize)]
struct CompactInput {
    /// Whose conversation it is.
    #[serde(flatten)]
    whose: PostInput,
    /// Its transcript.
    #[serde(default)]
    transcript_path: Option<PathBuf>,
}

impl CompactHook {
    /// Prints the block that puts the compaction off, or nothing. A failure lets it go on, with one line on standard
    /// error: a conversation that is never compacted ends at the model's limit.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        let decided = io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| Refusal::new(format!("standard input did not read: {e}")))
            .and_then(|_| self.waits(ctx, &text));
        match decided {
            Ok(None) => {}
            Ok(Some(reason)) => Block::of(reason).print(ctx)?,
            Err(error) => {
                // Standard error may be closed; the compaction goes on either way.
                writeln!(
                    io::stderr(),
                    "co hook compact: {error}; the compaction goes on"
                )
                .ok();
            }
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Why the compaction waits; none where it goes on, as a subagent's does: its context is not the transcript's. So does that of
    /// a conversation which the model refused as too long: no later call would tell a larger size.
    fn waits(&self, ctx: &Context<'_>, text: &str) -> Result<Option<String>, Refusal> {
        let input: CompactInput = serde_json::from_str(text).map_err(|e| {
            Refusal::new(format!("standard input is no PreCompact hook input: {e}"))
        })?;
        let conversation = input.whose.conversation()?;
        let (Some(conversation), Some(path)) = (conversation, input.transcript_path)
        else {
            return Ok(None);
        };
        let full = Fullness::of(ctx, &conversation, path, DEADLINE)?;
        Ok(full
            .filter(|full| {
                !full.is_too_long && full.compaction.waits(full.tokens, full.about)
            })
            .map(
                |Fullness {
                     about, compaction, ..
                 }| {
                    format!(
                        "the conversation holds about {about} tokens, and is compacted once a call read {}",
                        compaction.at
                    )
                },
            ))
    }
}
