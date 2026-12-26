//! `hook write`: Claude Code's PreToolUse hook. It labels the containers that a Bash or Monitor line starts, for the members
//! `build/shell.toml` serves, and judges the line that runs. While `build/memory.toml` has `only_way = true`, a
//! call that writes into the memory folder of a Claude project, `~/.claude/projects/<project>/memory`, is refused with
//! the command that takes a note. Reading there stays free. It holds the sessions whose settings run it: the ones started in the
//! company's checkout and its worktrees.
//!
//! While `build/shell.toml` has `closed = true`, a Bash or Monitor line that names a path `.claude/settings.json` closes is
//! refused too. With `refuse_crashed = true` so is a command whose check begins and crashes. While `build/lanes.toml` has
//! `by_hand`, a member's line that starts a build or test past the queue is refused with the command that queues it, and
//! so is one that starts a shell's script with a build in it.
//!
//! It sees Write, Edit and MultiEdit, and in a Bash line `>`, `>>`, `tee`, `cp` and `mv`, past a `cd` and the variables
//! the line sets. A script that opens a file itself is not seen.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    io::{
        self,
        Read as _,
        Write as _,
    },
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Refusal,
    ToolUseId,
};
use co_memory::MemoryToml;
use co_run::Lanes;
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};

use crate::{
    Context,
    cmd::hook::{
        call::ToolCall,
        closed::{
            Closed,
            Refused,
        },
        pastqueue::PastQueue,
        post::Event,
        repaired::{
            self,
            Repaired,
            ShellToml,
        },
    },
};
use co_usage::shell::Ran;

/// The Claude projects' folder under a home.
const PROJECTS: &str = ".claude/projects";
/// What a refused call reads.
pub const LINE: &str =
    "Notes go through `co memory propose`; this folder takes no new notes.";

/// What a command reads whose check crashed.
pub const CRASHED: &str = "co could not check this command: its own check crashed, so the command did not run. Nothing says \
                           that the command is wrong. Write it more simply, or in parts, and tell your lead.";

/// The tools whose command zsh runs. A hook that Claude Code runs for `Bash` alone gets a Monitor call as a Bash call and
/// can't change it.
const SHELL: [&str; 2] = ["Bash", "Monitor"];
/// The tool that runs a command in the app's terminal, in the folder it names itself.
const TERMINAL: &str = "mcp__terminal__run_in_terminal";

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
    /// The Claude conversation.
    #[serde(default)]
    session_id: Option<String>,
    /// The call's id.
    #[serde(default)]
    tool_use_id: Option<ToolUseId>,
}

/// What a tool is given, each field as Claude Code wrote it.
#[derive(Debug, Deserialize)]
struct Given {
    tool_input: BTreeMap<String, Box<RawValue>>,
}

/// What Claude Code reads on standard output.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    hook_specific_output: Decision,
}

/// A refusal, or the call as it runs. The second gives no permission: Claude Code's own rules judge the changed call.
#[derive(Debug, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
enum Decision {
    Refused {
        hook_event_name: Event,
        permission_decision: &'static str,
        permission_decision_reason: Cow<'static, str>,
    },
    Changed {
        hook_event_name: Event,
        /// The whole input, as it takes the place of the old one.
        updated_input: BTreeMap<String, Box<RawValue>>,
        additional_context: String,
    },
    /// The call runs as it is, and the member reads something about it.
    Told {
        hook_event_name: Event,
        additional_context: String,
    },
}

impl PreInput {
    /// What the call is answered, `text` being the input as it came: its refusal, itself with its containers labelled, or none.
    fn judged(&mut self, ctx: &Context<'_>, text: &str) -> Option<Decision> {
        let changed = self.labelled(ctx, text).unwrap_or_else(|why| {
            why.goes_on();
            None
        });
        let refused = self.is_refused(ctx).unwrap_or_else(|why| {
            why.goes_on();
            None
        });
        let closed = self.closed(ctx);
        let refusal = refused.or_else(|| closed.as_ref().ok()?.clone().map(Cow::Owned));
        let refusal = refusal.or_else(|| {
            let past = self.past_queue(ctx).unwrap_or_else(|why| {
                why.goes_on();
                None
            });
            past.map(Cow::Owned)
        });
        match (refusal, closed) {
            (Some(why), _) => Some(Decision::Refused {
                hook_event_name: Event::PreToolUse,
                permission_decision: "deny",
                permission_decision_reason: why,
            }),
            (None, Ok(_)) => changed,
            (None, Err(why)) => {
                why.goes_on();
                let told = format!(
                    "No command is checked for closed paths: {why}. Tell your lead."
                );
                Some(match changed {
                    Some(Decision::Changed {
                        hook_event_name,
                        updated_input,
                        additional_context,
                    }) => Decision::Changed {
                        hook_event_name,
                        updated_input,
                        additional_context: format!("{additional_context} {told}"),
                    },
                    _ => Decision::Told {
                        hook_event_name: Event::PreToolUse,
                        additional_context: told,
                    },
                })
            }
        }
    }

    /// Labels each container that the Bash line starts, `text` being the input as it came: the call as it runs, or none
    /// when nothing changes.
    fn labelled(
        &mut self,
        ctx: &Context<'_>,
        text: &str,
    ) -> Result<Option<Decision>, Refusal> {
        if !SHELL.contains(&self.call.tool_name.as_str()) {
            return Ok(None);
        }
        let Some(line) = self.call.tool_input.command.as_deref() else {
            return Ok(None);
        };
        let call = repaired::Call {
            line,
            conversation: self.session_id.as_deref(),
            id: self.tool_use_id.as_ref(),
        };
        let unread =
            |e: serde_json::Error| Refusal::new(format!("the call's input: {e}"));
        let mut given: Given = serde_json::from_str(text).map_err(unread)?;
        let Some((repaired, told)) = Repaired::of(&ctx.company, &call)? else {
            return Ok(None);
        };
        given.tool_input.insert(
            "command".to_owned(),
            to_raw_value(&repaired.ran).map_err(unread)?,
        );
        self.call.tool_input.command = Some(repaired.ran);
        Ok(Some(Decision::Changed {
            hook_event_name: Event::PreToolUse,
            updated_input: given.tool_input,
            additional_context: told,
        }))
    }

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

    /// The shell command line and working folder when the call runs a shell tool.
    fn shell(&self) -> Option<(&str, &Path)> {
        let tool = self.call.tool_name.as_str();
        let line = self
            .call
            .tool_input
            .command
            .as_deref()
            .filter(|_| SHELL.contains(&tool) || tool == TERMINAL)?;
        let folder = self.call.tool_input.cwd.as_deref().unwrap_or(&self.cwd);
        Some((line, folder))
    }

    /// Why the call's line is refused, when it names a closed path and `build/shell.toml` has such a line refused.
    fn closed(&self, ctx: &Context<'_>) -> Result<Option<String>, Refusal> {
        let Some((line, folder)) = self.shell() else {
            return Ok(None);
        };
        let shell = ShellToml::of(ctx.company.build())?;
        if !shell.closed {
            return Ok(None);
        }
        let home = ctx.company.home()?.path();
        let closed = Closed::of(&ctx.company.main_checkout()?, home)?
            .listed_in(ctx.company.state_dir().ok());
        let Some(refused) = closed.refused(line, folder, home) else {
            return Ok(None);
        };
        let instead = match &refused {
            Refused::Names(named) => shell.instead.get(&named.rule),
            Refused::Crowded => None,
        };
        Ok(Some(match instead {
            Some(instead) => format!("{refused} {instead}"),
            None => refused.to_string(),
        }))
    }

    /// Why the call's line is refused, when a member starts a build or a test with it that the queue starts.
    fn past_queue(&self, ctx: &Context<'_>) -> Result<Option<String>, Refusal> {
        let Some((line, folder)) = self.shell() else {
            return Ok(None);
        };
        let Some(lanes) = Lanes::if_there(ctx.company.build())? else {
            return Ok(None);
        };
        let Some(past) = PastQueue::of(&lanes, line, ctx.company.home()?.path(), folder)
        else {
            return Ok(None);
        };
        let store = ctx.company.reader()?;
        let member = ctx.company.staff_member(store).is_some()
            || ctx.company.manager(store)?.is_some();
        Ok(member.then(|| past.to_string()))
    }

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

    /// Prints the answer to the hook's input `text`: the refusal of the call, the call with its containers labelled, or nothing. An input
    /// or a setting that does not read changes and refuses nothing, with one line on standard error; `memory.toml` alone
    /// refuses a write into a memory folder then. A check that crashes refuses the command where the settings say so.
    pub fn answer(self, ctx: &mut Context<'_>, text: &str) -> Result<ExitCode, Refusal> {
        let mut input = match serde_json::from_str::<PreInput>(text) {
            Ok(input) => input,
            Err(e) => {
                Refusal::new(format!("standard input is no input of this hook: {e}"))
                    .goes_on();
                return Ok(ExitCode::SUCCESS);
            }
        };
        let judged = panic::catch_unwind(AssertUnwindSafe(|| input.judged(ctx, text)));
        let decision = judged.unwrap_or_else(|_| {
            let refuses = ShellToml::of(ctx.company.build())
                .is_ok_and(|shell| shell.refuse_crashed);
            let refuses = refuses && input.call.tool_input.command.is_some();
            refuses.then_some(Decision::Refused {
                hook_event_name: Event::PreToolUse,
                permission_decision: "deny",
                permission_decision_reason: CRASHED.into(),
            })
        });
        if let Some(hook_specific_output) = decision {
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
