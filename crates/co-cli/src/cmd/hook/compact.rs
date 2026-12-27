//! `hook compact`: Claude Code's PreCompact hook. Every session starts with one window, and a compaction it begins there
//! waits while the conversation is under the size that `roles.toml` names for its member's role.

use std::{
    io::{
        self,
        Read as _,
        Write as _,
    },
    path::PathBuf,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Compaction,
    Home,
    Refusal,
};
use co_session::transcript::Transcript;
use serde::Deserialize;

use crate::{
    Context,
    cmd::hook::{
        Block,
        lines::Lines,
        post::{
            Conversation,
            PostInput,
        },
    },
};

/// How large a conversation is, and when it is compacted.
pub(crate) struct Fullness {
    /// The tokens its last call read.
    pub(crate) tokens: u64,
    /// The size its member's role gives it.
    pub(crate) compaction: Compaction,
}

impl Fullness {
    /// `conversation`, whose transcript is at `path`; none before its first call, and where `roles.toml` leaves it to Claude
    /// Code when it is compacted.
    pub(crate) fn of(
        ctx: &Context<'_>,
        conversation: &Conversation,
        path: PathBuf,
    ) -> Result<Option<Fullness>, Refusal> {
        let home =
            Home::of_env().map_err(|e| Refusal::new(format!("the home folder: {e}")))?;
        let role = Lines::of(&home).role(conversation)?;
        let Some(compaction) = ctx.company.build().compaction(role.as_deref())? else {
            return Ok(None);
        };
        let tokens = Transcript::at(path)
            .context()
            .map_err(|e| Refusal::new(format!("the transcript did not read: {e}")))?;
        Ok(tokens.map(|tokens| Fullness { tokens, compaction }))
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

    /// Why the compaction waits; none where it goes on, as a subagent's does: its context is not the transcript's.
    fn waits(&self, ctx: &Context<'_>, text: &str) -> Result<Option<String>, Refusal> {
        let input: CompactInput = serde_json::from_str(text).map_err(|e| {
            Refusal::new(format!("standard input is no PreCompact hook input: {e}"))
        })?;
        let conversation = input.whose.conversation()?;
        let (Some(conversation), Some(path)) = (conversation, input.transcript_path)
        else {
            return Ok(None);
        };
        let full = Fullness::of(ctx, &conversation, path)?;
        Ok(full
            .filter(|full| full.compaction.waits(full.tokens))
            .map(|Fullness { tokens, compaction }| {
                format!(
                    "the conversation holds {tokens} tokens, and its role's is compacted at {}",
                    compaction.at
                )
            }))
    }
}
