//! `hook failed`: Claude Code's PostToolUseFailure hook. Claude Code keeps the first bytes of a failed command's output, as
//! many as the session shows of one, and drops the rest with no mark. Of what it kept it then leaves 10,000 characters, the
//! two ends around a line that counts the others, whatever the settings say; no file holds the whole, and a hook can replace
//! none of it. The hook tells the member that the end, where the error is, may be missing. It brings the member's unread
//! messages as `hook post` does: a step that is refused over one fails, and leaves its text to this hook.

use std::{
    collections::BTreeSet,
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
    Env,
    Home,
    Lenient,
    Refusal,
    SettingsStamp,
};
use co_messages::{
    envelope::PostAsk,
    msg::shown::TooLongFor,
};
use co_review::reading::Printed;
use serde::Deserialize;

use crate::{
    Context,
    cmd::hook::{
        answers::Taker,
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
        step::Steps,
        triggers::FailedText,
    },
};

/// The variable that sets how many bytes of a failed command's output Claude Code keeps, where its setting
/// `bashOutputMaxChars` does not.
pub const LIMIT: &str = "BASH_MAX_OUTPUT_LENGTH";

/// The part of the limit, one of so many, by which an output that was cut can seem shorter: the blanks at its end are
/// trimmed, and the bytes of its missing middle are reckoned from the part that came.
const SEEMS_SHORTER: usize = 16;
/// The characters before the line that stands for the middle.
const BEFORE: usize = 5_000;
/// That line, around the number of characters that it stands for.
const MIDDLE: (&str, &str) = ("\n\n... [", " characters truncated] ...");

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
    /// How many characters Claude Code took out of the middle; none where the text stands whole. The same line at another
    /// place is the command's own. Claude Code counts as JavaScript does, in UTF-16 units.
    fn left_out(&self) -> Option<usize> {
        let error = self.error.as_deref()?;
        let mut lines = error.match_indices(MIDDLE.0);
        let (at, opens) =
            lines.find(|(at, _)| error[..*at].encode_utf16().count() == BEFORE)?;
        let (count, _) = error[at + opens.len()..].split_once(MIDDLE.1)?;
        count.parse().ok()
    }

    /// Whether the output, with the `left_out` characters of its middle, fills the `limit` that Claude Code keeps of one, so
    /// that its end may have been dropped. The limit is in bytes, so each missing character counts as many as one of the
    /// part that came has on average.
    fn may_lack_its_end(&self, left_out: Option<usize>, limit: usize) -> bool {
        let output = FailedText(self.error.as_deref().unwrap_or_default()).output();
        let middle = left_out
            .unwrap_or(0)
            .saturating_mul(output.len())
            .checked_div(output.encode_utf16().count())
            .unwrap_or(0);
        let kept = output.len().saturating_add(middle);
        kept.saturating_add(limit / SEEMS_SHORTER) >= limit
    }
}

impl FailedHook {
    /// How many bytes of a failed command's output Claude Code keeps in a session with the variables `env`.
    fn limit(env: &Env) -> usize {
        if env.0.contains_key(OsStr::new(Printed::VARIABLE)) {
            return Printed::of(env).shown();
        }
        let limit = env.0.get(OsStr::new(LIMIT));
        let limit = limit.and_then(|limit| limit.to_str()?.parse().ok());
        limit.unwrap_or(Printed::LEAST)
    }

    /// Answers the PostToolUseFailure input on standard input: the lines of the trigger rules the call fires, one that its
    /// output may lack its end, and the member's unread messages; else nothing. An input that does not read gets one line on
    /// standard error, as the member's call never waits on the hook.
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
        let limit = FailedHook::limit(ctx.company.env());
        let left_out = input.left_out();
        let lacks_its_end = input.may_lack_its_end(left_out, limit);
        let is_cut = lacks_its_end || left_out.is_some();
        // Which messages stood in what is missing nobody can tell. The line below leads to all, so it is said for all.
        let read = whose.as_ref().map(|(conversation, home)| {
            let output = input.error.as_deref().unwrap_or_default();
            Lines::of(home).take_read(conversation, |id| {
                is_cut || output.contains(&id.to_string())
            })
        });
        let mut lines = Vec::new();
        if lacks_its_end {
            lines.push(format!(
                "The end of this command's output may be missing: Claude Code keeps only its first {limit} bytes. If it \
                 changes nothing, run it again into a file, `<command> > <file> 2>&1`, and read the file's last lines."
            ));
        }
        if is_cut && read.is_some_and(|read| !read.is_empty()) {
            lines.push(
                "The messages this call printed count as read now, the missing ones too. Before your next step run \
                 `co msg inbox --all > <file>`: the last ones there are these, and `co msg show <id>` prints one."
                    .to_owned(),
            );
        }
        if !lines.is_empty() {
            added.push(lines.join(" "));
        }
        let call = input.tool_name.map(|tool_name| ToolCall {
            tool_name,
            tool_input: input.tool_input,
            tool_response: input.tool_response,
            error: input.error,
        });
        let now = ctx.company.now();
        let mut taker = Home::of_env().ok().and_then(|home| {
            Taker::of(
                (&input.whose, call.as_ref()),
                (&home, ctx.company.env()),
                now,
            )
        });
        let mut is_read = true;
        // A subagent's turn is not the conversation's.
        if let (Some(taker), None) = (&mut taker, &whose) {
            taker.takes(false, (&mut added, &mut None));
        }
        if let Some((conversation, home)) = whose {
            let lines = Lines::of(&home);
            // The turn goes on behind a call that failed, also where the act in it went through.
            if call.as_ref().is_some_and(ToolCall::is_last)
                && let Err(error) = lines.take_last(&conversation, ctx.company.now())
            {
                tracing::warn!(%error, "co hook failed: the note of a last act stays");
            }
            let Gained { refused, ended } = lines.gained(&conversation, &text);
            let additions = HookAdditions {
                company: &ctx.company,
                home: &home,
                conversation: &conversation,
                call: input.whose.call(),
            };
            let is_over = additions.is_over(input.whose.began(now));
            additions.add_lines(&refused, call.as_ref(), (&mut added, &mut None));
            let runs = LongRuns::of(&home, &conversation);
            let room = additions.add_questions(&runs, &ended, &mut added);
            let own = input.whose.step(call.as_ref());
            let mut steps: Vec<Brought<'_>> = own
                .into_iter()
                .chain(refused.iter().map(Brought::refused))
                .collect();
            if !is_over {
                let asked = PostAsk {
                    conversation: conversation.as_str().parse().ok(),
                    room,
                    runs: BTreeSet::new(),
                    settings: SettingsStamp::in_env(ctx.company.env()),
                    long: TooLongFor::Call,
                };
                match additions.post(&asked) {
                    Ok(shown) => steps.extend(additions.add_messages(
                        &shown,
                        None,
                        room,
                        (&mut added, &mut None),
                    )),
                    Err(skipped) => {
                        writeln!(
                            io::stderr(),
                            "co hook failed: {skipped}; no message is added"
                        )
                        .ok();
                    }
                }
            }
            // After the messages, whose room it is.
            if let Some(taker) = &mut taker {
                taker.takes(is_over, (&mut added, &mut None));
            }
            additions.add_note(&steps, &mut added);
            is_read = !is_over;
        }
        if let (true, Ok(home)) = (is_read, Home::of_env()) {
            let steps = Steps::of(&ctx.company, &home);
            steps.add_found(&input.whose, &mut added);
            steps.tell_input(&input.whose, &text);
        }
        if !added.is_empty() {
            Output::of(Event::PostToolUseFailure, added.join(GAP)).print(ctx)?;
        }
        if let Some(taker) = taker {
            taker.printed();
        }
        Ok(ExitCode::SUCCESS)
    }
}
