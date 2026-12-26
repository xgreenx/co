//! `co cargo` and `co forge`: the program with its own words, as `bin/shims/cargo` and `bin/shims/forge` name them. What
//! `lanes.toml` has the queue start goes into it, as `co run add` puts it there; a light command starts at once, and the
//! rest is refused.

use std::io::{self, Write as _};
use std::iter;
use std::process::{self, ExitCode};

use clap::{Args, Subcommand};
use co_core::{Env, Refusal, TaskId};
use co_messages::queue::QueueCheck;
use co_run::{CommandLine as _, Lanes, PastBuilds as _};

use super::{AddArgs, Queue};
use crate::cmd::roles::CHECKOUT;
use crate::{Checked, Command as CliCommand, Context};

/// The programs co starts with their own words.
#[derive(Debug, Subcommand)]
pub enum StartCommand {
    /// Cargo with its own words, read by no shell: what the queue starts goes into it as `co run add --task … --row …
    /// -- cargo …` puts it there; metadata, tree and the other light ones start at once; login, publish and yank are the
    /// owner's; the rest is refused.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Cargo(StartArgs),
    /// Forge with its own words, read by no shell: what the queue starts goes into it, config, remappings and tree start
    /// at once, the rest is refused.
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

/// The words that ask a program for its help, its version or a list, and start nothing heavy.
const HELP: [&str; 2] = ["--help", "-h"];

/// The options that ask the program alone for its version or its list of commands; behind a command they may be its
/// own, as `cargo install --version` names the version to build.
const ALONE: [&str; 3] = ["--version", "-V", "--list"];

impl Program {
    /// Its name on PATH.
    pub fn name(self) -> &'static str {
        match self {
            Program::Cargo => "cargo",
            Program::Forge => "forge",
        }
    }

    /// Its commands that act on a registry in the owner's name: no member starts them. The refusal is a hint to the
    /// member; what stops a publish is that no member's settings or folders hold the owner's token.
    fn owners(self) -> &'static [&'static str] {
        match self {
            Program::Cargo => &["login", "logout", "owner", "publish", "yank"],
            Program::Forge => &[],
        }
    }

    /// Its commands that build nothing and are quick: they start at once.
    fn light(self) -> &'static [&'static str] {
        match self {
            Program::Cargo => &[
                "metadata",
                "tree",
                "pkgid",
                "locate-project",
                "read-manifest",
                "version",
                "help",
            ],
            Program::Forge => &["config", "remappings", "tree", "help"],
        }
    }

    /// Its short names of commands, each with the long name it stands for.
    fn aliases(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Program::Cargo => &[
                ("b", "build"),
                ("c", "check"),
                ("d", "doc"),
                ("r", "run"),
                ("t", "test"),
            ],
            Program::Forge => &[("b", "build"), ("t", "test")],
        }
    }

    /// Its own options before its command that take the next word as their value, besides cargo's.
    fn valued(self) -> &'static [&'static str] {
        match self {
            Program::Cargo => &[],
            Program::Forge => &["--root", "--config-path"],
        }
    }

    /// What `words` ask for, read as the program reads them.
    fn asked(self, words: &[String]) -> Asked {
        let (toolchain, words): (Vec<&String>, Vec<&String>) = words
            .iter()
            .partition(|word| self == Program::Cargo && word.starts_with('+'));
        let toolchain: Vec<String> = toolchain.into_iter().cloned().collect();
        let line: Vec<String> = iter::once(self.name().to_owned())
            .chain(words.into_iter().cloned())
            .collect();
        let Some(at) = line.verb_at(self.valued()) else {
            return Asked {
                verb: None,
                toolchain,
                command: line,
            };
        };
        let verb = line[at].as_str();
        let verb = self
            .aliases()
            .iter()
            .find(|(short, _)| *short == verb)
            .map_or(verb, |(_, long)| long)
            .to_owned();
        // The command first and the options after it, as the queue's list names commands.
        let command = iter::once(self.name().to_owned())
            .chain(toolchain.iter().cloned())
            .chain(iter::once(verb.clone()))
            .chain(line[1..at].iter().cloned())
            .chain(line[at + 1..].iter().cloned())
            .collect();
        Asked {
            verb: Some(verb),
            toolchain,
            command,
        }
    }
}

/// What a program's words ask for.
struct Asked {
    /// Its command by its long name; none where the words are options alone.
    verb: Option<String>,
    /// The toolchain that rustup reads, as `+nightly`.
    toolchain: Vec<String>,
    /// The whole command with the program's name, its command first and the options after it.
    command: Vec<String>,
}

impl Asked {
    /// The command as the queue's list judges it: without the toolchain that rustup reads.
    fn judged(&self) -> Vec<String> {
        self.command
            .iter()
            .filter(|word| !word.starts_with('+'))
            .cloned()
            .collect()
    }

    /// Whether it asks for help, or with no command for a version or a list.
    fn asks(&self) -> bool {
        let asks = |word: &str| HELP.contains(&word) || (self.verb.is_none() && ALONE.contains(&word));
        self.command
            .iter()
            .take_while(|word| *word != "--")
            .any(|word| asks(word))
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
        let asked = program.asked(&words);
        let name = program.name();
        if let Some(owners) = asked.verb.as_deref().filter(|verb| program.owners().contains(verb)) {
            return Err(Refusal::new(format!(
                "`{name} {owners}` acts in the owner's name: it needs the owner's yes, and they run it themselves"
            )));
        }
        let lanes = Lanes::of(ctx.company.build())?;
        let judged = asked.judged();
        if !lanes.queues(&judged) {
            let light = asked.verb.as_deref().is_none_or(|verb| program.light().contains(&verb));
            if light || asked.asks() || lanes.free(&judged) {
                return Ok(Self::now(program, &words));
            }
            return Err(Refusal::new(format!(
                "`{}` is neither started by the queue nor light: `co {name}` starts at once only {}, and a help, a \
                 version or a list",
                judged.join(" "),
                program.light().join(", ")
            )));
        }
        // The queue starts the toolchain its repository names, and refuses another.
        if let Some(toolchain) = asked.toolchain.first() {
            return Err(Refusal::new(format!(
                "the queue starts `{}` with the toolchain the repository's rust-toolchain.toml names, never \
                 `{toolchain}`: leave it out",
                judged.join(" ")
            )));
        }
        let command = asked.command;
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
