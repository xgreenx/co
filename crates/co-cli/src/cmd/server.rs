//! `co server`: a machine that builds for others: how it is set up from `server.toml`, what it lacks, and its own part of a
//! run.

use std::{
    env,
    fs,
    io::{
        self,
        IsTerminal as _,
        Write as _,
    },
    os::fd::AsFd as _,
    process::ExitCode,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Refusal,
    System,
};
use co_messages::queue::QueueCheck;
use co_run::{
    Digests,
    Lanes,
    Lister,
    Server,
    ServerError,
};
use co_server::{
    HostKey,
    Login,
    Needs,
    ServerFolder,
    ServerTable,
    Setup,
};

use super::msg::Print as _;
use crate::{
    Checked,
    Command,
    Context,
    NO,
};

/// `co server`.
#[derive(Debug, Subcommand)]
pub enum ServerCommand {
    /// Does one run: its order and its files come by standard input, whose end ends it, and its log goes to standard output. The
    /// exit code is the command's, and 252 says that its time was over, 253 that it met its memory limit, and 255 that it was
    /// lost. Another computer's `co` calls it there.
    #[command(hide = true)]
    Run(ServeArgs),
    /// Prints the names of the built tests that a run keeps to, a line each. Their list comes by standard input. The script of
    /// a run asks it on the machine that built them.
    #[command(hide = true)]
    Picked(PickedArgs),
    /// Set up an empty Ubuntu 24.04, or bring what a machine lacks. It shows the machine's fingerprint and waits for your yes.
    /// Runs go to a new machine once it lacks nothing, and until then to the old one.
    Prepare(PrepareArgs),
    /// Print a line for each thing that the machine lacks, and the command that brings it.
    Check,
}

/// `co server prepare`.
#[derive(Debug, Args)]
pub struct PrepareArgs {
    /// Who may become root there, and its IP address, such as `ubuntu@192.0.2.7`.
    login: Login,
    /// The fingerprint that your provider shows, `SHA256:…`, in place of your yes.
    #[arg(long)]
    fingerprint: Option<String>,
}

/// `co server run`.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// How much of the machine's memory it may take, in percent.
    #[arg(long, value_name = "PERCENT", value_parser = clap::value_parser!(u8).range(1..=100))]
    memory: Option<u8>,
}

/// `co server picked`.
#[derive(Debug, Args)]
pub struct PickedArgs {
    /// The digests of the tests that the run keeps to.
    digests: Digests,
    /// Who made the list: `cargo` or `nextest`.
    lister: Lister,
}

/// What `co server` works with.
struct Desk {
    table: ServerTable,
    /// The text of the table's script, where it names one.
    starts: Option<String>,
    folder: ServerFolder,
}

impl Desk {
    fn of(ctx: &Context<'_>) -> Result<Desk, Refusal> {
        let build = ctx.company.build();
        let table = ServerTable::of(build)?.ok_or_else(|| {
            Refusal::new("no `server.toml` in the build folder says what a machine needs")
        })?;
        let script = table
            .starts
            .as_ref()
            .map(|script| build.path().join(script));
        let starts = script.map(|script| {
            fs::read_to_string(&script)
                .map_err(|error| Refusal::new(format!("{}: {error}", script.display())))
        });
        let starts = starts.transpose()?;
        let lanes = Lanes::of(build)?;
        let machine = lanes.machine().ok_or_else(|| {
            Refusal::new("`machine` under `[leaves]` in lanes.toml names no folder for the machine's keys")
        })?;
        Ok(Desk {
            table,
            starts,
            folder: ServerFolder::at(ctx.company.home()?.path().join(machine)),
        })
    }

    fn needs(&self, login: Option<&Login>, run_key: &str) -> Result<Needs, Refusal> {
        Needs::of(&self.table, login, self.starts.as_deref(), run_key)
            .map_err(|error| Refusal::new(format!("server.toml: {error}")))
    }
}

impl PrepareArgs {
    /// Takes the machine that shows `key` for the right one, or refuses.
    fn agrees(
        &self,
        key: &HostKey,
        known: Option<&HostKey>,
        ctx: &mut Context<'_>,
    ) -> Result<(), Refusal> {
        let shown = key.fingerprint();
        if let Some(expected) = &self.fingerprint {
            return match *expected == shown {
                true => Ok(()),
                false => Err(Refusal::new(format!(
                    "{} shows another fingerprint than {expected}: somebody else may answer there",
                    self.login
                ))),
            };
        }
        if known == Some(key) {
            return Ok(());
        }
        if !io::stdin().is_terminal() {
            return Err(Refusal::new(format!(
                "nobody is here to say that {} is your machine: add `--fingerprint <the one that your provider's panel shows>`",
                self.login
            )));
        }
        if let Some(known) = known {
            ctx.out.print(format_args!(
                "The machine that runs go to now has the fingerprint {}.\n",
                known.fingerprint()
            ))?;
        }
        ctx.out.print(format_args!(
            "{} shows the fingerprint {shown}.\nCompare it with the one in your provider's panel. Where the panel shows none, \
             nothing proves that this is your machine.\nIs it the same? Type yes: ",
            self.login
        ))?;
        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .map_err(|error| Refusal::new(format!("the terminal: {error}")))?;
        match line.trim() {
            "yes" => Ok(()),
            _ => Err(Refusal::new("nothing was changed")),
        }
    }

    fn prepare(self, desk: &Desk, ctx: &mut Context<'_>) -> Result<(), Refusal> {
        let system = System::default();
        let mut server = Setup {
            runner: &system,
            folder: &desk.folder,
            setup_key: desk.folder.setup_key(),
            login: self.login.clone(),
        };
        let key = server.shown()?;
        let known = desk.folder.host_key()?;
        // A caller without a terminal hears no fingerprint from here: it would hand back the one that it was shown.
        self.agrees(&key, known.as_ref(), ctx)?;
        let same = known.as_ref() == Some(&key)
            && desk.folder.address()? == Some(self.login.address);
        let next = desk.folder.next();
        if !same {
            server.folder = &next;
        }
        server.folder.trust(&key)?;
        let needs = desk.needs(Some(&self.login), &server.run_key()?)?;
        let answer = server.answers(&needs)?;
        server.folder.let_in(&self.login)?;
        for need in answer.lacks {
            ctx.out.print(format_args!("brings {}\n", need.name))?;
            server.bring(need)?;
        }
        let lacks = server.answers(&needs)?.lacks;
        if !lacks.is_empty() {
            let names = lacks.iter().map(|need| need.name.as_str());
            return Err(Refusal::new(format!(
                "it still lacks: {}",
                names.collect::<Vec<_>>().join(", ")
            )));
        }
        if !same {
            next.open(&self.login)?;
            desk.folder.replace_by(&next)?;
        }
        ctx.out.print(format_args!(
            "{} lacks nothing. Runs go there.\n",
            self.login.address
        ))?;
        Ok(())
    }
}

impl ServerCommand {
    /// Whether the machine lacks nothing.
    fn check(desk: &Desk, ctx: &mut Context<'_>) -> Result<bool, Refusal> {
        let Some(address) = desk.folder.address()? else {
            ctx.out.print(
                "No machine is set up: all runs stay on this computer. `co server prepare <user>@<address>` sets one up.\n",
            )?;
            return Ok(true);
        };
        let system = System::default();
        let login = desk
            .folder
            .login()?
            .filter(|login| login.address == address);
        let mend = match &login {
            Some(login) => format!("co server prepare {login}"),
            None => format!("co server prepare <user>@{address}"),
        };
        let mut server = Setup {
            runner: &system,
            folder: &desk.folder,
            setup_key: desk.folder.setup_key(),
            login: login.clone().unwrap_or_else(|| Login::of_runs(address)),
        };
        let run_key = server.known_run_key()?.unwrap_or_default();
        let needs = desk.needs(login.as_ref(), &run_key)?;
        let answer = match server.answers(&needs) {
            Ok(answer) => answer,
            // Whoever set it up may have a key that this account lacks.
            Err(_) => {
                server.login = Login::of_runs(address);
                server.answers(&needs)?
            }
        };
        for need in &answer.lacks {
            ctx.out
                .print(format_args!("lacks {}: `{mend}`\n", need.name))?;
        }
        for need in &answer.unasked {
            ctx.out.print(format_args!(
                "not asked, since it takes whoever sets the machine up: {}\n",
                need.name
            ))?;
        }
        let whole = answer.lacks.is_empty() && answer.unasked.is_empty();
        if whole {
            ctx.out.print(format_args!("{address} lacks nothing.\n"))?;
        }
        Ok(whole)
    }
}

impl ServeArgs {
    /// Runs it on a machine that has no company.
    pub(crate) fn alone(&self) -> ExitCode {
        let code = self.serve().unwrap_or_else(|error| {
            // Either may be closed; the exit code still says it.
            writeln!(io::stdout(), "refused: {error}").ok();
            writeln!(io::stderr(), "co server: {error}").ok();
            2
        });
        ExitCode::from(code)
    }

    fn serve(&self) -> Result<u8, ServerError> {
        if let Some(memory) = self.memory {
            // It comes back without the word, within the limit.
            match Server::limited(memory, &["server", "run"])? {}
        }
        let output = io::stdout().as_fd().try_clone_to_owned();
        let output = output.map_err(ServerError::Caller)?;
        let own = env::current_exe().map_err(ServerError::Caller)?;
        if let Some(folder) = own.parent() {
            Server::renews(folder)?;
        }
        Ok(Server::here()?.answers(io::stdin(), output, &System::default()))
    }
}

impl PickedArgs {
    /// Prints them on a machine that has no company.
    pub(crate) fn alone(&self) -> ExitCode {
        match self.print() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                // It may be closed; the exit code still says it.
                writeln!(io::stderr(), "co server: {error}").ok();
                ExitCode::FAILURE
            }
        }
    }

    fn print(&self) -> io::Result<()> {
        let list = io::read_to_string(io::stdin())?;
        let built = self.digests.among(self.lister.names(&list)?);
        let mut out = io::stdout().lock();
        for name in &built.names {
            writeln!(out, "{name}")?;
        }
        match built.lacks() {
            Some(lacks) => writeln!(io::stderr(), "{lacks}"),
            None => Ok(()),
        }
    }
}

impl Command for ServerCommand {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match self {
            ServerCommand::Run(args) => return Ok(args.alone()),
            ServerCommand::Picked(args) => return Ok(args.alone()),
            ServerCommand::Prepare(args) => args.prepare(&Desk::of(ctx)?, ctx)?,
            ServerCommand::Check => {
                if !ServerCommand::check(&Desk::of(ctx)?, ctx)? {
                    return Ok(ExitCode::from(NO));
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}
