//! `hook write`: Claude Code's PreToolUse hook. While `build/memory.toml` has `only_way = true`, a
//! call that writes into the memory folder of a Claude project, `~/.claude/projects/<project>/memory`, is refused with
//! the command that takes a note. Reading there stays free. It holds the sessions whose settings run it: the ones started in the
//! company's checkout and its worktrees.
//!
//! It sees Write, Edit and MultiEdit, and in a Bash line `>`, `>>`, `tee`, `cp` and `mv`, past a `cd` and the variables
//! the line sets. A script that opens a file itself is not seen.

use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use co_core::Refusal;
use co_memory::MemoryToml;
use serde::{Deserialize, Serialize};

use crate::Context;
use crate::cmd::hook::post::Event;
use crate::cmd::hook::rules::ToolCall;
use crate::cmd::hook::shell::Ran;

/// The Claude projects' folder under a home.
const PROJECTS: &str = ".claude/projects";
/// What a refused call reads.
pub const LINE: &str = "Notes go through `co memory propose`; this folder takes no new notes.";

/// `co hook write`.
#[derive(Debug, Args)]
pub struct WriteHook {}

/// Claude Code's PreToolUse hook input, the fields the hook reads.
#[derive(Debug, Deserialize)]
struct PreInput {
    /// The call.
    #[serde(flatten)]
    call: ToolCall,
    /// The folder the session is in.
    #[serde(default)]
    cwd: PathBuf,
}

/// The refusal Claude Code reads on standard output.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Refused {
    hook_specific_output: Decision,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    hook_event_name: Event,
    permission_decision: &'static str,
    permission_decision_reason: &'static str,
}

impl PreInput {
    /// Whether the call writes into the memory folder of a Claude project under `home`.
    fn writes_memory(&self, home: &Path) -> bool {
        if let Some(file) = self.call.written() {
            return in_memory_folder(home, file);
        }
        let Some(line) = self.call.tool_input.command.as_deref() else {
            return false;
        };
        let line = Ran::with_variables(line, &home.to_string_lossy());
        let mut folder = self.cwd.clone();
        for ran in Ran::all(&line) {
            let written = ran.written();
            if written
                .iter()
                .any(|path| in_memory_folder(home, &at(home, &folder, path)))
            {
                return true;
            }
            if ran.program == "cd"
                && let Some(to) = ran.args.first()
            {
                folder = at(home, &folder, to);
            }
        }
        false
    }
}

/// Whether `path` is the memory folder of a Claude project under `home`, or in one.
fn in_memory_folder(home: &Path, path: &Path) -> bool {
    let mut parts = path.strip_prefix(home.join(PROJECTS)).into_iter().flatten();
    parts.nth(1).is_some_and(|folder| folder == "memory")
}

/// The absolute path the shell reads `path` as in `folder`, its `~`, `.` and `..` resolved by name alone.
fn at(home: &Path, folder: &Path, path: &str) -> PathBuf {
    let joined = match path.strip_prefix('~') {
        Some("") => home.to_owned(),
        Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => folder.join(path),
    };
    let mut whole = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                whole.pop();
            }
            _ => whole.push(part),
        }
    }
    whole
}

impl WriteHook {
    /// Answers the PreToolUse input on standard input.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        if let Err(e) = io::stdin().read_to_string(&mut text) {
            writeln!(
                io::stderr(),
                "co hook write: standard input did not read: {e}; the call goes on"
            )
            .ok();
            return Ok(ExitCode::SUCCESS);
        }
        self.answer(ctx, &text)
    }

    /// Prints the refusal of the call in the hook's input `text`, or nothing. An input or a setting that does not read
    /// refuses nothing, with one line on standard error.
    pub fn answer(self, ctx: &mut Context<'_>, text: &str) -> Result<ExitCode, Refusal> {
        match WriteHook::refuses(ctx, text) {
            Ok(true) => {
                let refused = Refused {
                    hook_specific_output: Decision {
                        hook_event_name: Event::PreToolUse,
                        permission_decision: "deny",
                        permission_decision_reason: LINE,
                    },
                };
                let line = serde_json::to_string(&refused).map_err(|e| Refusal::new(format!("the output: {e}")))?;
                writeln!(ctx.out, "{line}").map_err(|e| Refusal::new(format!("the output did not print: {e}")))?;
            }
            Ok(false) => {}
            Err(why) => {
                // Standard error may be closed; the call goes on either way.
                writeln!(io::stderr(), "co hook write: {why}; the call goes on").ok();
            }
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Whether the call in the hook's input `text` is refused.
    fn refuses(ctx: &Context<'_>, text: &str) -> Result<bool, Refusal> {
        let config = MemoryToml::of(ctx.company.build())?;
        if !config.only_way() {
            return Ok(false);
        }
        let input: PreInput = serde_json::from_str(text)
            .map_err(|e| Refusal::new(format!("standard input is no input of this hook: {e}")))?;
        Ok(input.writes_memory(ctx.company.home()?.path()))
    }
}
