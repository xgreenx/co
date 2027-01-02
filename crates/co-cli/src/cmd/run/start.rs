//! `co cargo`, `co forge`, `co playwright` and each other program of the table of started ones: the program with its own
//! words, as the stand-ins in `bin/builds` name them. What `lanes.toml` has the queue start goes into it, as `co run add`
//! puts it there; a light command starts at once, and the rest is refused, a stand-in's call too, or runs as it is typed
//! where the program's row says so.

use std::{
    env,
    ffi::OsStr,
    io::{
        self,
        Write as _,
    },
    iter,
    os::unix::process::CommandExt as _,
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

use clap::Args;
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
    Asked,
    Kept,
    KeptPrograms,
    Lanes,
    LayRoute,
    PastBuilds as _,
    ProgramFolders,
    Programs,
    SessionsCargo,
    Source,
    Started,
    WithoutToolchain as _,
};

use super::{
    AddArgs,
    Added,
    Queue,
    checkouts::Checkout as _,
};
use crate::{
    Checked,
    Command as CliCommand,
    Company,
    Context,
    cmd::{
        hook::shelltoml::ShellToml,
        roles::CHECKOUT,
    },
};

/// `co cargo`, `co forge`, `co playwright` and `co` with each program that `[start]` of `lanes.toml` names.
#[derive(Debug)]
pub struct StartCommand {
    /// The program's name in the table of started programs.
    pub name: String,
    /// What stands behind it.
    pub args: StartArgs,
    /// Whether the call is to end its caller's turn.
    pub last: bool,
}

/// The words behind a program's name.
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
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    words: Vec<String>,
}

/// The exit code of a stand-in's call whose run waits in the queue: `EX_TEMPFAIL`, so `cargo test && git push` stops.
pub const QUEUED: u8 = 75;

/// The options by which cargo reads settings from elsewhere than the folder it starts in.
const ELSEWHERE: &[&str] = &["--config", "-C"];

/// How long a light command or a run waits for the daemon to lay the copy of its program: a copy and two hashes.
const LAY: Duration = Duration::from_secs(60);

impl Company<'_> {
    /// Asks the daemon to lay the copy of a program: where it lies.
    pub(crate) fn lays(&self) -> impl Fn(&Kept) -> Result<PathBuf, Refusal> {
        |program| Ok(ask::<LayRoute>(self.daemon()?, program, LAY)?)
    }

    /// The daemon's copy of `program`, laid where none stands or the original changed: where it lies.
    pub(crate) fn kept_copy(&self, program: &Kept) -> Result<PathBuf, Refusal> {
        let folders = ShellToml::folders(self.build());
        Programs {
            kept: KeptPrograms::of(&self.records_home()?, &self.state_dir()?, folders),
            lays: &self.lays(),
            cargo_home: None,
            closed: Vec::new(),
        }
        .copy(program)
    }

    /// The CARGO_HOME that members' commands write inside the lock, laid where it is not there yet, with what cargo left
    /// half unpacked in it moved aside.
    pub(crate) fn sessions_cargo(&self) -> Result<PathBuf, Refusal> {
        let sessions = SessionsCargo {
            shared: self.records_home()?.path().join(".cargo"),
            own: self.members_dir()?.join("cargo"),
        };
        Self::aside(sessions.laid()?);
        Ok(sessions.own)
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

/// What a program's words ask of the settings.
trait Formatted {
    /// The toolchain which formats the repository of `folder`, by `lanes`, for `cargo fmt`.
    fn formatter(&self, at: (&Path, &Home), lanes: &Lanes) -> Option<String>;
}

impl Formatted for Asked {
    fn formatter(&self, (folder, home): (&Path, &Home), lanes: &Lanes) -> Option<String> {
        if self.verb.as_deref() != Some("fmt") {
            return None;
        }
        let repo = GitDir::of(folder).and_then(|git| git.repository(places(), home))?;
        lanes.formatter(&repo).map(str::to_owned)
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
        let StartCommand {
            name,
            args:
                StartArgs {
                    task,
                    row,
                    stand_in,
                    words,
                },
            last,
        } = self;
        let lanes = Lanes::of(ctx.company.build())?;
        let program = lanes.started(&name).ok_or_else(|| {
            Refusal::new(format!("`[start]` of lanes.toml names no {name} any more"))
        })?;
        let asked = program.asked(&words);
        if let Some(owners) = program.owners(&asked) {
            return Err(Refusal::new(format!(
                "`{name} {owners}` acts in the owner's name: it needs the owner's yes, and they run it themselves"
            )));
        }
        let judged = asked.judged();
        if !lanes.queues(&judged) {
            if let Some((verb, option)) = program.past_clone(&asked) {
                return Err(Refusal::new(format!(
                    "`{name} {verb}` writes in the clone it starts in alone: leave out `{option}`"
                )));
            }
            if program.row().runs_rest_as_typed() {
                if last {
                    return Err(Refusal::new(format!(
                        "`--last` ends no turn here: co becomes {name} and is gone before it ends. Leave `--last` out"
                    )));
                }
                return Self::as_typed(&program, &words);
            }
            if program.is_light(&asked) || lanes.free(&judged) {
                return match program.row().source() {
                    Source::Cargo => Self::copied(ctx, &asked, &lanes, &words),
                    Source::Forge => Self::forge(ctx, &words),
                    Source::Path => Ok(Self::now(ctx, &program, &words)),
                };
            }
            let instead = program
                .instead(&asked)
                .map(|way| format!("; instead: {way}"))
                .unwrap_or_default();
            let mut light = program.row().light().join(", ");
            if !light.is_empty() {
                light.push_str(", and ");
            }
            return Err(Refusal::new(format!(
                "`{}` is neither started by the queue nor light: `co {name}` starts at once only {light}a help, a \
                 version or a list{instead}",
                judged.join(" "),
            )));
        }
        // The queue starts the toolchain its repository names, and refuses another.
        if let Some(toolchain) = &asked.toolchain {
            return Err(Refusal::new(format!(
                "the queue starts `{}` with the toolchain the repository's rust-toolchain.toml names, never \
                 `{toolchain}`: leave it out",
                judged.join(" ")
            )));
        }
        let add = AddArgs::of((task, row), asked.command);
        let added = add.run(&Queue::of(&ctx.company)?)?;
        added.told_to(&ctx.company);
        let (said, code) = match &added {
            Added::Queued(..) if stand_in => (
                format!("{added}{name}: no result yet\n"),
                ExitCode::from(QUEUED),
            ),
            // GitHub's jobs give the result that the script waits for.
            Added::Answered(answer) if stand_in && !answer.passed() => {
                (added.to_string(), ExitCode::FAILURE)
            }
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
        if let Some(toolchain) = &asked.toolchain {
            return Err(Refusal::new(format!(
                "co starts cargo with this folder's toolchain, and `fmt` with the one the settings name, never \
                 `{toolchain}`: leave it out"
            )));
        }
        if let Some(option) = asked.option(ELSEWHERE) {
            return Err(Refusal::new(format!(
                "a light command of cargo reads the settings of the folder it starts in alone: leave out `{option}`"
            )));
        }
        let home = &ctx.company.records_home()?;
        let folders = ShellToml::folders(ctx.company.build());
        let kept = KeptPrograms::of(home, &ctx.company.state_dir()?, folders.clone());
        let folder = env::current_dir()
            .map_err(|error| Refusal::new(format!("no folder: {error}")))?;
        let cargo_home = ctx.company.sessions_cargo()?;
        folder.starts_no_more(&asked.words(), &cargo_home)?;
        let rustup = kept.rustup().ok_or_else(|| {
            let among: Vec<&str> = folders.below_home().collect();
            Refusal::new(format!(
                "co cargo: no folder of programs below the home holds rustup: {}",
                among.join(", ")
            ))
        })?;
        let named = asked.formatter((&folder, home), lanes);
        let toolchain = kept.toolchain(&rustup, &folder, named.as_deref())?;
        let programs = kept.programs(&toolchain)?;
        let copy = ctx.company.kept_copy(&Kept::Cargo(toolchain))?;
        let Env(mut env) = Env::current().without_builds().without_toolchain();
        // The toolchain's own programs first: cargo finds rustc, cargo-fmt and rustfmt there, and cargo-fmt reads the
        // copy from CARGO, which cargo sets for it. The programs of CARGO_HOME last, which cargo would put before all others
        // if PATH did not name their folder: each session can write there.
        let path = env.get(OsStr::new("PATH")).cloned().unwrap_or_default();
        let first = iter::once(programs.clone()).chain(env::split_paths(&path));
        let path = env::join_paths(first.chain([cargo_home.join("bin")]))
            .map_err(|error| Refusal::new(format!("co cargo: {error}")))?;
        env.insert("PATH".into(), path);
        env.insert("CARGO_HOME".into(), cargo_home.into());
        env.insert("RUSTC".into(), programs.join("rustc").into());
        // Empty is none for cargo, and goes before what the settings in the folder name.
        for name in ["RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS"] {
            env.insert(name.into(), "".into());
        }
        Ok(process::Command::new(copy)
            .args(words.iter().filter(|word| !word.starts_with('+')))
            .started("cargo", Env(env)))
    }

    /// Starts forge's light command `words` with the daemon's copy of forge, as the lock refuses the original: its exit
    /// code.
    fn forge(ctx: &Context<'_>, words: &[String]) -> Result<ExitCode, Refusal> {
        let folders = ShellToml::folders(ctx.company.build());
        let copy = ctx.company.kept_copy(&Kept::Forge)?;
        Ok(process::Command::new(copy)
            .args(words)
            .here_and_now("forge", &folders))
    }

    /// Becomes the real `program` with `words`, so its input, its signals and its exit code are its own; returns only where
    /// it does not start. PATH stays the caller's: a build that a script of the project starts meets its stand-in.
    fn as_typed(program: &Started<'_>, words: &[String]) -> Result<ExitCode, Refusal> {
        let folder = env::current_dir()
            .map_err(|error| Refusal::new(format!("no folder: {error}")))?;
        let (first, before) = program.here();
        let error = match Env::current().which_real(first, &folder) {
            // `bin/co` set the variable for this call alone.
            Some(real) => process::Command::new(real)
                .args(before)
                .args(words)
                .env_remove(CHECKOUT)
                .exec(),
            None => io::ErrorKind::NotFound.into(),
        };
        Ok(Self::unstarted(program.name(), &error))
    }

    /// Says why the program `name` did not start: the exit code of a shell that finds none.
    fn unstarted(name: &str, error: &io::Error) -> ExitCode {
        // Standard error may be closed; the exit code still says it did not start.
        writeln!(io::stderr(), "co {name}: {error}").ok();
        ExitCode::from(127)
    }

    /// Starts the real `program` with `words` here and now, past its shim on PATH: its own exit code.
    fn now(ctx: &Context<'_>, program: &Started<'_>, words: &[String]) -> ExitCode {
        let (first, before) = program.here();
        process::Command::new(first)
            .args(before)
            .args(words)
            .here_and_now(program.name(), &ShellToml::folders(ctx.company.build()))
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
            Err(error) => StartCommand::unstarted(name, &error),
        }
    }
}
