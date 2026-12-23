//! Subcommands co no longer serves, each with what does its work now: a call of one is refused as clap refuses any
//! unknown subcommand, and the refusal then names what to run instead.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write as _};
use std::process;

use clap::Parser;
use clap::error::{Error, ErrorKind};

use co_core::company::CHECKOUT;

use crate::Cli;

/// Each retired subcommand's words after `co`, and what does its work now, `{CHECKOUT}` for the main checkout's
/// folder.
const RETIRED: [(&[&str], &str); 22] = [
    (
        &["check"],
        "run `cargo fmt --check`, `cargo clippy` and `cargo test`, or push a draft pull request",
    ),
    (
        &["live"],
        "`build/checks.toml` names the programs the daemon runs as checks",
    ),
    (&["pr", "hold"], "make it a draft: `gh pr ready --undo <PR link>`"),
    (&["pr", "seats"], "run `co queue`"),
    (&["pr", "untag"], "run `co pr tag <PR link> <importance> --off`"),
    (&["knowledge", "status"], "run `co knowledge check`"),
    (
        &["memory", "check"],
        "run `co memory propose`: what a member learns is a note",
    ),
    (
        &["memory", "flag"],
        "run `co note recheck <note>`: its reader judges it again",
    ),
    (
        &["memory", "flags"],
        "run `co note recheck <note>`: its reader judges it again",
    ),
    (
        &["memory", "queue"],
        "run `co memory propose`: what a member learns is a note",
    ),
    (
        &["memory", "store"],
        "run `co memory propose`: what a member learns is a note",
    ),
    (
        &["memory", "write"],
        "run `co memory propose`: what a member learns is a note",
    ),
    (&["link"], "run `co pr link <task> <PR link>`"),
    (
        &["task", "show"],
        "read `~/{CHECKOUT}/.tasks/<task>/status.md`, then `plan.md` and `intake.md`",
    ),
    (&["msg", "open"], "run `co next`"),
    (&["msg", "queue"], "run `co next`"),
    (
        &["decision", "show"],
        "run `grep '\"<P-id>\"' ~/{CHECKOUT}/.tasks/decisions/events.jsonl`",
    ),
    (&["decision", "list"], "run `co recall <words>`"),
    (
        &["staff", "show"],
        "run `co staff list`, or `co staff card` for your own card",
    ),
    (&["staff", "persona"], "run `co staff card`"),
    (&["staff", "skills"], "run `co staff card`"),
    (
        &["skill"],
        "read the skill's `SKILL.md` with `cat`; `~/.claude/skills/skill-index/SKILL.md` lists them",
    ),
];

/// A retired subcommand a command line called, and what to run instead.
pub struct Retired {
    /// Its words after `co`.
    words: &'static [&'static str],
    /// What does its work now.
    instead: &'static str,
}

impl Retired {
    /// The retired subcommand `args`, co's arguments after its own name, start with; none for any other.
    pub fn of(args: &[OsString]) -> Option<Retired> {
        RETIRED
            .iter()
            .find(|(words, _)| words.len() <= args.len() && words.iter().zip(args).all(|(word, arg)| arg == *word))
            .map(|&(words, instead)| Retired { words, instead })
    }
}

impl fmt::Display for Retired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let instead = self.instead.replace("{CHECKOUT}", CHECKOUT);
        write!(f, "co: `co {}` is retired: {instead}.", self.words.join(" "))
    }
}

impl Cli {
    /// co's command line; on one clap refuses, clap's refusal and exit, followed, for a retired subcommand, by what to
    /// run instead.
    pub fn parse_or_exit() -> Cli {
        let args: Vec<OsString> = std::env::args_os().collect();
        Cli::try_parse_from(&args).unwrap_or_else(|error| Cli::exit(&error, args.get(1..).unwrap_or_default()))
    }

    /// Exits as clap's `error` says, naming what replaced the retired subcommand `args` called.
    fn exit(error: &Error, args: &[OsString]) -> ! {
        let retired = match error.kind() {
            ErrorKind::InvalidSubcommand => Retired::of(args),
            _ => None,
        };
        if let Err(e) = error.print() {
            tracing::warn!(error = %e, "co: the refusal did not print");
        }
        if let Some(retired) = retired
            && let Err(e) = writeln!(io::stderr(), "{retired}")
        {
            tracing::warn!(error = %e, "co: the retired command's replacement did not print");
        }
        process::exit(error.exit_code())
    }
}
