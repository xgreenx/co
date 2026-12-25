//! `hook failed`: Claude Code's PostToolUseFailure hook. With `BASH_MAX_OUTPUT_LENGTH` set, Claude Code keeps the first
//! so many characters of a failed command's output and drops the rest with no mark, while a long output of a command
//! that succeeded goes to a file it names. The hook tells the member that the end, where the error is, is missing.

use std::ffi::OsStr;
use std::io::{self, Read as _, Write as _};
use std::process::ExitCode;

use clap::Args;
use co_core::{Home, HookRoom, Lenient, Refusal};
use serde::Deserialize;

use crate::Context;
use crate::cmd::hook::call::{ToolCall, ToolInput, ToolResponse};
use crate::cmd::hook::lines::Lines;
use crate::cmd::hook::longrun::LongRuns;
use crate::cmd::hook::mac::Mac;
use crate::cmd::hook::notes::{Brought, Showable};
use crate::cmd::hook::post::{Event, GAP, Output, PostInput};
use crate::cmd::hook::refused::Gained;
use crate::cmd::hook::triggers::FailedText;

/// The variable that sets how many characters of a command's output Claude Code keeps.
pub const LIMIT: &str = "BASH_MAX_OUTPUT_LENGTH";

/// How much shorter than the limit an output can be that was cut: Claude Code trims the newline or indentation the cut
/// left at its end.
const TRIMMED: usize = 64;

/// `co hook failed`.
#[derive(Debug, Args)]
pub struct FailedHook {}

/// Claude Code's PostToolUseFailure hook input, the fields the hook reads.
#[derive(Debug, Deserialize)]
struct FailedInput {
    /// Whose call failed.
    #[serde(flatten)]
    whose: PostInput,
    /// The tool.
    #[serde(default, deserialize_with = "Lenient::option")]
    tool_name: Option<String>,
    /// What the tool was given.
    #[serde(default)]
    tool_input: ToolInput,
    /// What the tool answered before it failed.
    #[serde(default, deserialize_with = "Lenient::option")]
    tool_response: Option<ToolResponse>,
    /// What the conversation reads of the failure: `Exit code <n>`, then the output's lines.
    #[serde(default)]
    error: Option<String>,
}

impl FailedInput {
    /// Whether the output fills what Claude Code keeps of one, `limit`, so its end was dropped. Its lengths are
    /// JavaScript's, in UTF-16 units.
    fn is_cut(&self, limit: usize) -> bool {
        let output = FailedText(self.error.as_deref().unwrap_or_default()).output();
        output.encode_utf16().count() + TRIMMED >= limit
    }
}

impl FailedHook {
    /// Answers the PostToolUseFailure input on standard input: the lines of the trigger rules the call fires, and one
    /// that its output lost its end; else nothing. An input that does not read gets one line on standard error, as the
    /// member's call never waits on the hook.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        let read = io::stdin()
            .read_to_string(&mut text)
            .and_then(|_| Ok(serde_json::from_str::<FailedInput>(&text)?));
        let input = match read {
            Ok(input) => input,
            Err(e) => {
                // Standard error may be closed; the call's result stands either way.
                writeln!(io::stderr(), "co hook failed: {e}; the tool result goes alone").ok();
                return Ok(ExitCode::SUCCESS);
            }
        };
        let mut added = Vec::new();
        let limit = ctx.company.env().0.get(OsStr::new(LIMIT)).cloned();
        if let Some(limit) = limit.and_then(|limit| limit.to_str()?.parse::<usize>().ok())
            && input.is_cut(limit)
        {
            let mut line = format!(
                "The end of this command's output is missing: only its first {limit} characters are here. If it changes \
                 nothing, run it again into a file, `<command> > <file> 2>&1`, and read the file's last lines."
            );
            if input.tool_input.marks_read() {
                line.push_str(
                    " The messages this call printed count as read now, the missing ones too. Before your next step run \
                     `co msg inbox --all > <file>`: the last ones there are these, and `co msg show <id>` prints one.",
                );
            }
            added.push(line);
        }
        if let Ok(Some(conversation)) = input.whose.conversation()
            && let Ok(home) = Home::of_env()
        {
            let lines = Lines::of(&home);
            let call = input.tool_name.map(|tool_name| ToolCall {
                tool_name,
                tool_input: input.tool_input,
                tool_response: input.tool_response,
                error: input.error,
            });
            let Gained { refused, ended } = lines.gained(&conversation, &text);
            let calls: Vec<&ToolCall> = refused.iter().chain(&call).collect();
            let mut room = HookRoom::hook();
            for part in &added {
                room.take(&format!("{part}{GAP}"));
            }
            added.extend(lines.within(room).added(
                ctx.company.build(),
                &conversation,
                &calls,
                &Mac::of(&ctx.company, &home),
            ));
            let mut room = HookRoom::hook();
            room.take(&added.join(GAP));
            let runs = LongRuns::of(&home, &conversation);
            added.extend(runs.questions(ctx.company.build(), &ended, room));
            let own = input.whose.step(call.as_ref());
            let steps: Vec<Brought<'_>> = own.into_iter().chain(refused.iter().map(Brought::refused)).collect();
            let mut room = HookRoom::hook();
            room.take(&added.join(GAP));
            let showable = Showable {
                company: &ctx.company,
                home: &home,
                conversation: &conversation,
                call: input.whose.call(),
                room,
            };
            added.extend(showable.note(&steps));
        }
        if !added.is_empty() {
            Output::of(Event::PostToolUseFailure, added.join(GAP)).print(ctx)?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
