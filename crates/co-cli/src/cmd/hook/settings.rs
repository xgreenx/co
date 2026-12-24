//! `hook settings`: the part of `.claude/settings.json` that ties a session to co, as Claude Code reads it: each hook
//! with the command it runs, and git's settings as variables. `hook clones`: the file git's settings include.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::time::Duration;

use clap::Args;
use co_command::ghapp::AppConfig;
use co_command::git::{GitSettings, PublicClones};
use co_core::Refusal;
use co_core::company::CHECKOUT;
use serde::Serialize;

use crate::Context;
use crate::cmd::hook::post::Event;
use crate::cmd::msg::Print as _;

/// Each hook of a session, the one place that names its event.
const LINES: [Line; 9] = [
    Line::on(Event::SessionStart, "shims", 30),
    Line::on(Event::SessionStart, "staff card --hook", 60),
    Line::on(Event::SessionStart, "recall --topics", 15),
    Line::on(Event::SessionStart, "roles hook", 120).only("startup"),
    Line::on(Event::UserPromptSubmit, "hook prompt", 10),
    Line::on(Event::PreToolUse, "hook write", 10)
        .only("Bash|Monitor|mcp__terminal__run_in_terminal|Write|Edit|MultiEdit"),
    Line::on(Event::PostToolUse, "hook post", 10),
    Line::on(Event::PostToolUseFailure, "hook failed", 10).only("Bash"),
    Line::on(Event::Stop, "hook stop", 15),
];

/// One hook: what it runs for, and co's arguments.
struct Line {
    event: Event,
    /// The tools, or the ways a session starts, it runs for; every one without it.
    matcher: Option<&'static str>,
    args: &'static str,
    /// How long Claude Code waits for it.
    timeout: Duration,
}

impl Line {
    const fn on(event: Event, args: &'static str, seconds: u64) -> Line {
        Line {
            event,
            matcher: None,
            args,
            timeout: Duration::from_secs(seconds),
        }
    }

    const fn only(self, matcher: &'static str) -> Line {
        Line {
            matcher: Some(matcher),
            ..self
        }
    }

    /// The shell command: co in the main checkout under `$HOME`, so that one file serves every machine. Exit code 2
    /// of a hook stops the prompt, the call or the turn, and an unknown subcommand ends in 2, so only a session's
    /// start passes co's exit code on.
    fn command(&self) -> String {
        let args = self.args;
        let after = match self.event {
            Event::SessionStart => "",
            _ => " || true",
        };
        format!("\"$HOME/{CHECKOUT}/bin/co\" {args}{after}")
    }
}

/// `.claude/settings.json`, the keys co sets.
#[derive(Serialize)]
struct Settings {
    hooks: BTreeMap<Event, Vec<Group>>,
    /// Git's settings, which take the App's tokens: none in a company without an App.
    #[serde(skip_serializing_if = "Option::is_none")]
    env: Option<BTreeMap<String, String>>,
}

/// The hooks of one event that share a matcher.
#[derive(Serialize)]
struct Group {
    #[serde(skip_serializing_if = "Option::is_none")]
    matcher: Option<&'static str>,
    hooks: [Hook; 1],
}

/// One command.
#[derive(Serialize)]
struct Hook {
    #[serde(rename = "type")]
    kind: &'static str,
    command: String,
    /// In seconds.
    timeout: u64,
}

/// `co hook settings`.
#[derive(Debug, Args)]
pub struct SettingsHook {}

impl SettingsHook {
    /// Prints the settings.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut hooks: BTreeMap<Event, Vec<Group>> = BTreeMap::new();
        for line in &LINES {
            hooks.entry(line.event).or_default().push(Group {
                matcher: line.matcher,
                hooks: [Hook {
                    kind: "command",
                    command: line.command(),
                    timeout: line.timeout.as_secs(),
                }],
            });
        }
        let settings = Settings {
            hooks,
            env: AppConfig::named(ctx.company.build()).then(|| GitSettings::SESSION.env()),
        };
        let text = serde_json::to_string_pretty(&settings).map_err(|e| Refusal::new(format!("the settings: {e}")))?;
        ctx.out.print(text + "\n")?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co hook clones`.
#[derive(Debug, Args)]
pub struct ClonesHook {}

impl ClonesHook {
    /// Prints the file.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        ctx.out.print(PublicClones.to_string())?;
        Ok(ExitCode::SUCCESS)
    }
}
