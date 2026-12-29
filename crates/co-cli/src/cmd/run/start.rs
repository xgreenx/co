//! `co cargo`, `co forge` and `co playwright`: the program with its own words, as the stand-ins in `bin/builds` name
//! them. What `lanes.toml` has the queue start goes into it, as `co run add` puts it there; a light command starts at
//! once, and the rest is refused, a stand-in's call too.

use std::{
    env,
    ffi::OsStr,
    io::{
        self,
        Write as _,
    },
    iter,
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        ExitCode,
    },
    time::Duration,
};

use clap::{
    Args,
    Subcommand,
};
use co_command::lock::packages::PackageCache;
use co_core::{
    Env,
    GitDir,
    Home,
    Refusal,
    StartsAlone as _,
    TaskId,
    company::places,
    daemon::ask,
};
use co_messages::queue::QueueCheck;
use co_run::{
    CommandLine as _,
    Kept,
    KeptPrograms,
    Lanes,
    LayRoute,
    PastBuilds as _,
    ProgramFolders,
    SessionsCargo,
    WithoutToolchain as _,
};

use super::{
    AddArgs,
    Added,
    Queue,
};
use crate::{
    Checked,
    Command as CliCommand,
    Context,
    cmd::{
        hook::shelltoml::ShellToml,
        roles::CHECKOUT,
    },
};

/// The program that knows which toolchain a folder asks for.
pub(crate) const RUSTUP: &str = "rustup";

/// The programs co starts with their own words.
#[derive(Debug, Subcommand)]
pub enum StartCommand {
    /// Cargo with its own words, read by no shell: what the queue starts goes into it as `co run add --task … --row …
    /// -- cargo …` puts it there; metadata, tree and the other light ones start at once; `fmt` takes the toolchain that
    /// `format` of the repository names in `lanes.toml`; login, publish and yank are the owner's; the rest is refused.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Cargo(StartArgs),
    /// Forge with its own words, read by no shell: what the queue starts goes into it, config, remappings and tree start
    /// at once, the rest is refused.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Forge(StartArgs),
    /// Playwright with its own words, read by no shell, started as `npx playwright`: what the queue starts goes into it,
    /// show-report, show-trace and help start at once, the rest is refused.
    #[command(disable_help_flag = true, disable_version_flag = true)]
    Playwright(StartArgs),
}

/// `co cargo`, `co forge` and `co playwright`.
#[derive(Debug, Args)]
pub struct StartArgs {
    /// The task a queued run is for.
    #[arg(long)]
    task: Option<TaskId>,
    /// The row of that task: under a stop, one that goes on lets it run.
    #[arg(long, requires = "task")]
    row: Option<String>,
    /// Called by a stand-in of `bin/builds`: a run it puts into the queue ends with [`QUEUED`], since the script that
    /// called it has no result yet, and one that GitHub's jobs answered ends as they did.
    #[arg(long)]
    stand_in: bool,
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
    /// Playwright, the browser tests of a Node project.
    Playwright,
}

/// The exit code of a stand-in's call whose run waits in the queue: `EX_TEMPFAIL`, so `cargo test && git push` stops.
pub const QUEUED: u8 = 75;

/// How long a light command waits for the daemon to lay the copy of its program: a copy and two hashes.
const LAY: Duration = Duration::from_secs(60);

/// The words that ask a program for its help, wherever they stand, and start nothing heavy.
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
            Program::Playwright => "playwright",
        }
    }

    /// The program that starts it, and the words before its own: Playwright lies in the project's own folder of
    /// programs, which npx finds.
    fn start(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Program::Cargo | Program::Forge => (self.name(), &[]),
            Program::Playwright => ("npx", &["playwright"]),
        }
    }

    /// The starter's words that keep npx from installing a Playwright: it would otherwise fetch the registry's newest,
    /// past any lockfile, and run it here. It still starts the project's own, or one from its cache or a global install.
    fn installed_only(self) -> &'static [&'static str] {
        match self {
            Program::Cargo | Program::Forge => &[],
            Program::Playwright => &["--yes=false"],
        }
    }

    /// Its commands that act on a registry in the owner's name: no member starts them. The refusal is a hint to the
    /// member; what stops a publish is that no member's settings or folders hold the owner's token.
    fn owners(self) -> &'static [&'static str] {
        match self {
            Program::Cargo => &["login", "logout", "owner", "publish", "yank"],
            Program::Forge | Program::Playwright => &[],
        }
    }

    /// Its commands that build nothing and are quick: they start at once, for `co <program>` and its stand-in alike.
    fn light(self) -> &'static [&'static str] {
        match self {
            Program::Cargo => &[
                "add",
                "remove",
                "update",
                "generate-lockfile",
                "fetch",
                "clean",
                "info",
                "search",
                "metadata",
                "tree",
                "pkgid",
                "locate-project",
                "read-manifest",
                "version",
                "help",
            ],
            Program::Forge => &["config", "remappings", "tree", "fmt", "help"],
            Program::Playwright => &["show-report", "show-trace", "help"],
        }
    }

    /// Where a member goes instead of `verb`, which is neither light nor started by the queue.
    fn instead(self, verb: &str) -> Option<&'static str> {
        match (self, verb) {
            (Program::Cargo, "install") => {
                Some("the queue builds a program by `co run add`, or ask the lead")
            }
            (Program::Forge, "install") => {
                Some("a new dependency goes into a pull request: ask the lead")
            }
            _ => None,
        }
    }

    /// The options that would point `verb` past the clone it starts in: of `forge fmt`, which rewrites a project's files,
    /// and `cargo clean`, which removes them. No other light command is held to its clone.
    fn past_clone(self, verb: &str) -> &'static [&'static str] {
        match (self, verb) {
            (Program::Forge, "fmt") => &["--root", "--config-path"],
            (Program::Cargo, "clean") => {
                &["--target-dir", "--manifest-path", "--config", "-C"]
            }
            _ => &[],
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
            Program::Playwright => &[],
        }
    }

    /// Its own options before its command that take the next word as their value, besides cargo's.
    fn valued(self) -> &'static [&'static str] {
        match self {
            Program::Cargo | Program::Playwright => &[],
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
        let (first, before) = self.start();
        let started = || {
            iter::once(first)
                .chain(before.iter().copied())
                .map(str::to_owned)
        };
        let Some(at) = line.verb_at(self.valued()) else {
            return Asked {
                verb: None,
                toolchain,
                command: started().chain(line[1..].iter().cloned()).collect(),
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
        let command = started()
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
    /// The whole command with the words that start the program, its command first and the options after it.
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

    /// The toolchain which formats the repository of `folder`, by `lanes`, for `cargo fmt`.
    fn formatter(&self, (folder, home): (&Path, &Home), lanes: &Lanes) -> Option<String> {
        if self.verb.as_deref() != Some("fmt") {
            return None;
        }
        let repo = GitDir::of(folder).and_then(|git| git.repository(places(), home))?;
        lanes.formatter(&repo).map(str::to_owned)
    }

    /// Its verb and the first word that points `program` past the clone it starts in, by [`Program::past_clone`].
    fn past_clone(&self, program: Program) -> Option<(&str, &str)> {
        let verb = self.verb.as_deref()?;
        let past = program.past_clone(verb);
        // A short option takes its value right after it too, as `-C../other`.
        let names = |word: &str, option: &str| {
            word.strip_prefix(option).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with('=') || !option.starts_with("--")
            })
        };
        let option = self
            .command
            .iter()
            .map(String::as_str)
            .take_while(|word| *word != "--")
            .find(|word| past.iter().any(|option| names(word, option)))?;
        Some((verb, option))
    }

    /// Whether it asks for help, or with no command for a version or a list.
    fn asks(&self) -> bool {
        let asks = |word: &str| {
            HELP.contains(&word) || (self.verb.is_none() && ALONE.contains(&word))
        };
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
            StartCommand::Playwright(args) => (Program::Playwright, args),
        }
    }
}

impl CliCommand for StartCommand {
    /// It writes no store, as `co run` writes none.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let (
            program,
            StartArgs {
                task,
                row,
                stand_in,
                words,
            },
        ) = self.parts();
        let asked = program.asked(&words);
        let name = program.name();
        if let Some(owners) = asked
            .verb
            .as_deref()
            .filter(|verb| program.owners().contains(verb))
        {
            return Err(Refusal::new(format!(
                "`{name} {owners}` acts in the owner's name: it needs the owner's yes, and they run it themselves"
            )));
        }
        let lanes = Lanes::of(ctx.company.build())?;
        let judged = asked.judged();
        if !lanes.queues(&judged) {
            let light = asked
                .verb
                .as_deref()
                .is_none_or(|verb| program.light().contains(&verb));
            if let Some((verb, option)) = asked.past_clone(program) {
                return Err(Refusal::new(format!(
                    "`{name} {verb}` writes in the clone it starts in alone: leave out `{option}`"
                )));
            }
            if light || asked.asks() || lanes.free(&judged) {
                return match program {
                    Program::Cargo => Self::copied(ctx, &asked, &lanes, &words),
                    Program::Forge => Self::forge(ctx, &words),
                    Program::Playwright => Ok(Self::now(ctx, program, &words)),
                };
            }
            let instead = asked
                .verb
                .as_deref()
                .and_then(|verb| program.instead(verb))
                .map(|way| format!("; instead: {way}"))
                .unwrap_or_default();
            return Err(Refusal::new(format!(
                "`{}` is neither started by the queue nor light: `co {name}` starts at once only {}, and a help, a \
                 version or a list{instead}",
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
        let add = AddArgs::of((task, row), command);
        let added = add.run(&Queue::of(&ctx.company)?)?;
        let (said, code) = match &added {
            Added::Queued(..) if stand_in => (
                format!(
                    "{added}{name}: no result yet: the run is in the queue, and a message tells its end\n"
                ),
                ExitCode::from(QUEUED),
            ),
            // GitHub's jobs give the result that the script waits for.
            Added::Answered(answer) if stand_in && !answer.passed() => {
                (added.to_string(), ExitCode::FAILURE)
            }
            Added::Untold(_) => (added.to_string(), ExitCode::FAILURE),
            Added::Queued(..) | Added::Answered(_) | Added::Nothing(_) => {
                (added.to_string(), ExitCode::SUCCESS)
            }
        };
        ctx.out
            .write_all(said.as_bytes())
            .map_err(|error| Refusal::new(format!("co {name}: {error}")))?;
        Ok(code)
    }
}

impl StartCommand {
    /// Starts cargo's light command `words` with the daemon's copy of this folder's toolchain, as the lock refuses the
    /// toolchain's own cargo, and with the sessions' own CARGO_HOME: its exit code. `fmt` takes the toolchain that the
    /// settings name for the repository; a `+toolchain` of the caller is refused.
    fn copied(
        ctx: &Context<'_>,
        asked: &Asked,
        lanes: &Lanes,
        words: &[String],
    ) -> Result<ExitCode, Refusal> {
        if let Some(toolchain) = asked.toolchain.first() {
            return Err(Refusal::new(format!(
                "co starts cargo with this folder's toolchain, and `fmt` with the one the settings name, never \
                 `{toolchain}`: leave it out"
            )));
        }
        let home = ctx.company.home()?;
        let folders = ShellToml::folders(ctx.company.build());
        let kept = KeptPrograms::of(home, &ctx.company.state_dir()?, folders.clone());
        let folder = env::current_dir()
            .map_err(|error| Refusal::new(format!("no folder: {error}")))?;
        let holding = folders.holding(RUSTUP, home.path()).next();
        let rustup = holding.map(|folder| folder.join(RUSTUP)).ok_or_else(|| {
            let among: Vec<&str> = folders.below_home().collect();
            Refusal::new(format!(
                "co cargo: no folder of programs below the home holds rustup: {}",
                among.join(", ")
            ))
        })?;
        let named = asked.formatter((&folder, home), lanes);
        let toolchain = kept.toolchain(&rustup, &folder, named.as_deref())?;
        let copy = Self::copy(ctx, &kept, &Kept::Cargo(toolchain.clone()))?;
        let programs = kept.programs(&toolchain)?;
        let sessions = SessionsCargo {
            shared: home.path().join(".cargo"),
            own: ctx.company.members_dir()?.join("cargo"),
        };
        let cargo_home = sessions.laid()?;
        Self::aside(cargo_home);
        let Env(mut env) = Env::current().without_builds().without_toolchain();
        // The toolchain's own programs first: cargo finds rustc, cargo-fmt and rustfmt there, and cargo-fmt reads the
        // copy from CARGO, which cargo sets for it.
        let path = env.get(OsStr::new("PATH")).cloned().unwrap_or_default();
        let path =
            env::join_paths(iter::once(programs.clone()).chain(env::split_paths(&path)))
                .map_err(|error| Refusal::new(format!("co cargo: {error}")))?;
        env.insert("PATH".into(), path);
        env.insert("CARGO_HOME".into(), cargo_home.into());
        env.insert("RUSTC".into(), programs.join("rustc").into());
        Ok(process::Command::new(copy)
            .args(words.iter().filter(|word| !word.starts_with('+')))
            .started(Program::Cargo.name(), Env(env)))
    }

    /// Starts forge's light command `words` with the daemon's copy of forge, as the lock refuses the original: its exit
    /// code.
    fn forge(ctx: &Context<'_>, words: &[String]) -> Result<ExitCode, Refusal> {
        let folders = ShellToml::folders(ctx.company.build());
        let (home, state) = (ctx.company.home()?, ctx.company.state_dir()?);
        let kept = KeptPrograms::of(home, &state, folders.clone());
        let copy = Self::copy(ctx, &kept, &Kept::Forge)?;
        Ok(process::Command::new(copy)
            .args(words)
            .here_and_now(Program::Forge.name(), &folders))
    }

    /// The daemon's copy of `program`: the one that stands where its original is unchanged, else the one the daemon
    /// lays on this ask.
    fn copy(
        ctx: &Context<'_>,
        kept: &KeptPrograms,
        program: &Kept,
    ) -> Result<PathBuf, Refusal> {
        match kept.ready(program)? {
            Some(copy) => Ok(copy),
            None => Ok(ask::<LayRoute>(ctx.company.daemon()?, program, LAY)?),
        }
    }

    /// Starts the real `program` with `words` here and now, past its shim on PATH: its own exit code.
    fn now(ctx: &Context<'_>, program: Program, words: &[String]) -> ExitCode {
        let (first, before) = program.start();
        process::Command::new(first)
            .args(program.installed_only())
            .args(before)
            .args(words)
            .here_and_now(program.name(), &ShellToml::folders(ctx.company.build()))
    }

    /// Moves aside each package that cargo left half unpacked in `cargo_home`, so that cargo unpacks it anew where a file
    /// in it holds a name the lock closes. It says where each went, and why it moved none; cargo starts either way.
    fn aside(cargo_home: &Path) {
        // Standard error may be closed; cargo still starts.
        match PackageCache::at(cargo_home).aside() {
            Ok(moved) => {
                for to in moved {
                    writeln!(
                        io::stderr(),
                        "co cargo: a package left half unpacked stands aside at {}",
                        to.display()
                    )
                    .ok();
                }
            }
            Err(error) => {
                writeln!(
                    io::stderr(),
                    "co cargo: no half unpacked package was moved aside: {error}"
                )
                .ok();
            }
        }
    }
}

/// A program that co starts here and now, past the stand-ins of `bin/builds`.
pub(crate) trait HereAndNow {
    /// Starts it with the real programs of `folders` on PATH and ends with its own exit code; `name` names it where it does
    /// not start.
    fn here_and_now(&mut self, name: &str, folders: &ProgramFolders) -> ExitCode {
        let env = Env::current().without_builds().with_programs(folders);
        self.started(name, env)
    }

    /// Starts it with `env` alone and ends with its own exit code; `name` names it where it does not start.
    fn started(&mut self, name: &str, env: Env) -> ExitCode;
}

impl HereAndNow for process::Command {
    fn started(&mut self, name: &str, Env(env): Env) -> ExitCode {
        // `bin/co` set the variable for this call alone: a co the program runs from another checkout serves its own.
        self.env_clear().envs(env).env_remove(CHECKOUT);
        let started = self.start_alone().and_then(|mut child| child.wait());
        match started {
            Ok(status) => ExitCode::from(
                status
                    .code()
                    .and_then(|code| u8::try_from(code).ok())
                    .unwrap_or(1),
            ),
            Err(error) => {
                // Standard error may be closed; the exit code still says it did not start.
                writeln!(io::stderr(), "co {name}: {error}").ok();
                ExitCode::from(127)
            }
        }
    }
}
