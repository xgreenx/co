//! `hook failed`: Claude Code's PostToolUseFailure hook. With `BASH_MAX_OUTPUT_LENGTH` set, Claude Code keeps the first
//! so many characters of a failed command's output and drops the rest with no mark, while a long output of a command
//! that succeeded goes to a file it names. The hook tells the member that the end, where the error is, is missing.

use std::{
    ffi::OsStr,
    io::{
        self,
        Read as _,
        Write as _,
    },
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Home,
    Lenient,
    Refusal,
};
use co_review::reading::Printed;
use serde::Deserialize;

use crate::{
    Context,
    cmd::hook::{
        call::{
            ToolCall,
            ToolInput,
            ToolResponse,
        },
        lines::Lines,
        longrun::LongRuns,
        notes::Brought,
        post::{
            Event,
            GAP,
            HookAdditions,
            Output,
            PostInput,
        },
        refused::Gained,
        triggers::FailedText,
    },
};

/// The variable that sets how many characters of a command's output Claude Code keeps.
pub const LIMIT: &str = Printed::VARIABLE;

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
                writeln!(
                    io::stderr(),
                    "co hook failed: {e}; the tool result goes alone"
                )
                .ok();
                return Ok(ExitCode::SUCCESS);
            }
        };
        let mut added = Vec::new();
        let whose = match (input.whose.conversation(), Home::of_env()) {
            (Ok(Some(conversation)), Ok(home)) => Some((conversation, home)),
            _ => None,
        };
        let limit = ctx.company.env().0.get(OsStr::new(LIMIT)).cloned();
        let limit = limit.and_then(|limit| limit.to_str()?.parse::<usize>().ok());
        let cut = limit.filter(|limit| input.is_cut(*limit));
        // Which messages stood behind the cut nobody can tell. The line below leads to all, so it is said for all.
        let read = whose.as_ref().map(|(conversation, home)| {
            let output = input.error.as_deref().unwrap_or_default();
            Lines::of(home).take_read(conversation, |id| {
                cut.is_some() || output.contains(&id.to_string())
            })
        });
        if let Some(limit) = cut {
            let mut line = format!(
                "The end of this command's output is missing: only its first {limit} characters are here. If it changes \
                 nothing, run it again into a file, `<command> > <file> 2>&1`, and read the file's last lines."
            );
            if read.is_some_and(|read| !read.is_empty()) {
                line.push_str(
                    " The messages this call printed count as read now, the missing ones too. Before your next step run \
                     `co msg inbox --all > <file>`: the last ones there are these, and `co msg show <id>` prints one.",
                );
            }
            added.push(line);
        }
        if let Some((conversation, home)) = whose {
            let lines = Lines::of(&home);
            let call = input.tool_name.map(|tool_name| ToolCall {
                tool_name,
                tool_input: input.tool_input,
                tool_response: input.tool_response,
                error: input.error,
            });
            let Gained { refused, ended } = lines.gained(&conversation, &text);
            let additions = HookAdditions {
                company: &ctx.company,
                home: &home,
                conversation: &conversation,
                call: input.whose.call(),
            };
            additions.add_lines(&refused, call.as_ref(), &mut added);
            let runs = LongRuns::of(&home, &conversation);
            additions.add_questions(&runs, &ended, &mut added);
            let own = input.whose.step(call.as_ref());
            let steps: Vec<Brought<'_>> = own
                .into_iter()
                .chain(refused.iter().map(Brought::refused))
                .collect();
            additions.add_note(&steps, &mut added);
        }
        if !added.is_empty() {
            Output::of(Event::PostToolUseFailure, added.join(GAP)).print(ctx)?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
