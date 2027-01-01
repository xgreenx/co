//! `hook write`: Claude Code's PreToolUse hook, which judges a call before it runs. While `build/memory.toml` has
//! `only_way = true`, a call that writes into the memory folder of a Claude project,
//! `~/.claude/projects/<project>/memory`, is refused with the command that takes a note. Reading there stays free. It
//! holds the sessions whose settings run it: the ones started in the company's checkout and its worktrees.
//!
//! It sees Write, Edit and MultiEdit alone. What a command may not touch is closed by the system's lock.

use std::{
    borrow::Cow,
    io::{
        self,
        Read as _,
        Write as _,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_core::Refusal;
use co_memory::MemoryToml;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Context,
    cmd::hook::{
        call::ToolCall,
        post::Event,
    },
};

/// The Claude projects' folder under a home.
const PROJECTS: &str = ".claude/projects";
/// What a refused call reads.
pub const LINE: &str =
    "Notes go through `co memory propose`; this folder takes no new notes.";

/// `co hook write`.
#[derive(Debug, Args)]
pub struct WriteHook {}

/// Claude Code's PreToolUse hook input, the fields the hook reads.
#[derive(Debug, Deserialize)]
struct PreInput {
    /// The call.
    #[serde(flatten)]
    call: ToolCall,
}

/// What Claude Code reads on standard output.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    hook_specific_output: Decision,
}

/// A refusal of the call.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    hook_event_name: Event,
    permission_decision: &'static str,
    permission_decision_reason: Cow<'static, str>,
}

impl PreInput {
    /// Why the call may not run, when it writes into a memory folder. A switch that does not read counts as on.
    fn is_refused(
        &self,
        ctx: &Context<'_>,
    ) -> Result<Option<Cow<'static, str>>, Refusal> {
        if !self.writes_memory(ctx.company.home()?.path()) {
            return Ok(None);
        }
        Ok(match MemoryToml::of(ctx.company.build()) {
            Ok(config) => config.only_way().then_some(LINE.into()),
            Err(why) => Some(
                format!("{LINE} Whether it may does not read: {why}. Tell your lead.")
                    .into(),
            ),
        })
    }

    /// Whether the call writes a file into the memory folder of a Claude project under `home`.
    fn writes_memory(&self, home: &Path) -> bool {
        let written = self.call.written();
        written.is_some_and(|file| in_memory_folder(home, file))
    }
}

/// Whether `path` is the memory folder of a Claude project under `home`, or in one: its `..` resolved, and in any case,
/// since the disk of a Mac takes `Memory` for `memory`.
fn in_memory_folder(home: &Path, path: &Path) -> bool {
    let folded = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let path = folded(&at(home, home, &path.to_string_lossy()));
    let projects = folded(&home.join(PROJECTS));
    let mut parts = path.strip_prefix(projects).into_iter().flatten();
    parts.nth(1).is_some_and(|folder| folder == "memory")
}

/// The absolute path the shell reads `path` as in `folder`, its `~`, `.` and `..` resolved by name alone.
pub(crate) fn at(home: &Path, folder: &Path, path: &str) -> PathBuf {
    let joined = match path.strip_prefix('~') {
        Some(rest) => {
            let (user, rest) = rest.split_once('/').unwrap_or((rest, ""));
            match user.is_empty() || home.file_name().is_some_and(|name| name == user) {
                true => home.join(rest.trim_start_matches('/')),
                false => folder.join(path),
            }
        }
        None => folder.join(path),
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

/// A reason that stops no call.
trait GoesOn {
    /// Says on standard error why a call is not checked, or not in whole.
    fn goes_on(&self);
}

impl GoesOn for Refusal {
    fn goes_on(&self) {
        // Standard error may be closed; the call goes on either way.
        writeln!(io::stderr(), "co hook write: {self}; the call goes on").ok();
    }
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

    /// Prints the answer to the hook's input `text`: the refusal of the call, or nothing. An input that does not read
    /// refuses nothing, with one line on standard error.
    pub fn answer(self, ctx: &mut Context<'_>, text: &str) -> Result<ExitCode, Refusal> {
        let input = match serde_json::from_str::<PreInput>(text) {
            Ok(input) => input,
            Err(e) => {
                Refusal::new(format!("standard input is no input of this hook: {e}"))
                    .goes_on();
                return Ok(ExitCode::SUCCESS);
            }
        };
        let refused = input.is_refused(ctx).unwrap_or_else(|why| {
            why.goes_on();
            None
        });
        if let Some(why) = refused {
            let hook_specific_output = Decision {
                hook_event_name: Event::PreToolUse,
                permission_decision: "deny",
                permission_decision_reason: why,
            };
            let line = serde_json::to_string(&Answer {
                hook_specific_output,
            })
            .map_err(|e| Refusal::new(format!("the output: {e}")))?;
            writeln!(ctx.out, "{line}")
                .map_err(|e| Refusal::new(format!("the output did not print: {e}")))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
