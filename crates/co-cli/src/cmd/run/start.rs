//! `co cargo` and `co forge`: the program with its own words, as `bin/shims/cargo` and `bin/shims/forge` name them. What
//! `lanes.toml` has the queue start goes into it, as `co run add` puts it there; all else starts at once.

use std::io::{self, Write as _};
use std::iter;
use std::process::{self, ExitCode};

use clap::{Args, Subcommand};
use co_core::{Env, Refusal, TaskId};
use co_messages::queue::QueueCheck;
use co_run::{Lanes, PastBuilds as _};

use super::{AddArgs, Queue};
use crate::cmd::roles::CHECKOUT;
use crate::{Checked, Command as CliCommand, Context};

/// The programs co starts with their own words.
#[derive(Debug, Subcommand)]
pub enum StartCommand {
    /// Cargo with its own words, read by no shell: what the queue starts goes into it as `co run add --task … --row …
    /// -- cargo …` puts it there; fmt, metadata, tree and the others start at once; login, publish and yank are the
    /// owner's.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Cargo(StartArgs),
    /// Forge with its own words, read by no shell: what the queue starts goes into it, all else starts at once.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Forge(StartArgs),
}

/// `co cargo` and `co forge`.
#[derive(Debug, Args)]
pub struct StartArgs {
    /// The task a queued run is for.
    #[arg(long)]
    task: Option<TaskId>,
    /// The row of that task: under a stop, one that goes on lets it run.
    #[arg(long, requires = "task")]
    row: Option<String>,
    /// The program's own words.
    #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
    words: Vec<String>,
}

/// A program co starts with its own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    /// Cargo.
    Cargo,
    /// Forge.
    Forge,
}

impl Program {
    /// Its name on PATH.
    pub fn name(self) -> &'static str {
        match self {
            Program::Cargo => "cargo",
            Program::Forge => "forge",
        }
    }

    /// Its commands that act on a registry in the owner's name: no member starts them.
    fn owners(self) -> &'static [&'static str] {
        match self {
            Program::Cargo => &["login", "logout", "owner", "publish", "yank"],
            Program::Forge => &[],
        }
    }

    /// Its words without the toolchain that rustup reads first, as `+nightly`.
    fn command(self, words: &[String]) -> Vec<String> {
        let words = words
            .iter()
            .skip_while(|word| self == Program::Cargo && word.starts_with('+'));
        iter::once(self.name().to_owned()).chain(words.cloned()).collect()
    }
}

impl StartCommand {
    fn parts(self) -> (Program, StartArgs) {
        match self {
            StartCommand::Cargo(args) => (Program::Cargo, args),
            StartCommand::Forge(args) => (Program::Forge, args),
        }
    }
}

impl CliCommand for StartCommand {
    /// It writes no store, as `co run` writes none.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let (program, StartArgs { task, row, words }) = self.parts();
        let judged = program.command(&words);
        if let Some(owners) = judged.get(1).filter(|word| program.owners().contains(&word.as_str())) {
            return Err(Refusal::new(format!(
                "`{} {owners}` acts in the owner's name: it needs the owner's yes, and they run it themselves",
                program.name()
            )));
        }
        // What the queue would not start by itself, the hook let through by hand: it compiles nothing.
        if !Lanes::of(ctx.company.build())?.queues(&judged) {
            return Ok(Self::now(program, &words));
        }
        let command = iter::once(program.name().to_owned()).chain(words).collect();
        let add = AddArgs {
            task,
            row,
            front: None,
            mac: None,
            server: None,
            command,
        };
        let said = add.run(&Queue::of(&ctx.company)?)?;
        ctx.out
            .write_all(said.as_bytes())
            .map_err(|error| Refusal::new(format!("co {}: {error}", program.name())))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl StartCommand {
    /// Starts the real `program` with `words` here and now, past its shim on PATH: its own exit code.
    fn now(program: Program, words: &[String]) -> ExitCode {
        let Env(env) = Env::current().without_builds();
        // `bin/co` set the variable for this call alone: a co the program runs from another checkout serves its own.
        let started = process::Command::new(program.name())
            .args(words)
            .env_clear()
            .envs(env)
            .env_remove(CHECKOUT)
            .status();
        match started {
            Ok(status) => ExitCode::from(status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1)),
            Err(error) => {
                // Standard error may be closed; the exit code still says it did not start.
                writeln!(io::stderr(), "co {}: {error}", program.name()).ok();
                ExitCode::from(127)
            }
        }
    }
}
