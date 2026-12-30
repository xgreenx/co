//! `co server`: the rented machine for builds and tests, set up from `server.toml`, and what it lacks.

use std::{
    fs,
    io::{
        self,
        IsTerminal as _,
    },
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
use co_run::Lanes;
use co_server::{
    HostKey,
    Login,
    Needs,
    Server,
    ServerFolder,
    ServerTable,
};

use super::msg::Print as _;
use crate::{
    Checked,
    Command,
    Context,
    NO,
};

/// `co server`.
#[derive(Debug, Args)]
pub struct ServerArgs {
    #[command(subcommand)]
    act: ServerAct,
}

/// What is done with the machine.
#[derive(Debug, Subcommand)]
enum ServerAct {
    /// Set up an empty Ubuntu 24.04, or bring what a machine lacks. It shows the machine's fingerprint and waits for your yes.
    /// Runs go to a new machine once it lacks nothing, and until then to the old one.
    Prepare(PrepareArgs),
    /// Print a line for each thing that the machine lacks, and the command that brings it.
    Check,
}

/// `co server prepare`.
#[derive(Debug, Args)]
struct PrepareArgs {
    /// Who may become root there, and its IP address, such as `ubuntu@192.0.2.7`.
    login: Login,
    /// The fingerprint that your provider shows, `SHA256:…`, in place of your yes.
    #[arg(long)]
    fingerprint: Option<String>,
}

/// What `co server` works with.
struct Desk {
    table: ServerTable,
    /// The text of the table's script.
    starts: String,
    folder: ServerFolder,
}

impl Desk {
    fn of(ctx: &Context<'_>) -> Result<Desk, Refusal> {
        let build = ctx.company.build();
        let table = ServerTable::of(build)?.ok_or_else(|| {
            Refusal::new("no `server.toml` in the build folder says what a machine needs")
        })?;
        let script = build.path().join(&table.starts);
        let starts = fs::read_to_string(&script)
            .map_err(|error| Refusal::new(format!("{}: {error}", script.display())))?;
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

    fn needs(&self, login: &Login, run_key: &str) -> Result<Needs, Refusal> {
        Needs::of(&self.table, login, &self.starts, run_key)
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
                    "{} shows the fingerprint {shown}, not {expected}: somebody else may answer there",
                    self.login
                ))),
            };
        }
        if known == Some(key) {
            return Ok(());
        }
        if !io::stdin().is_terminal() {
            return Err(Refusal::new(format!(
                "{} shows the fingerprint {shown}. Compare it with the one in your provider's panel, then add \
                 `--fingerprint <that one>`",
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
        let mut server = Server {
            runner: &system,
            folder: &desk.folder,
            setup_key: desk.folder.setup_key(),
            login: self.login.clone(),
        };
        let key = server.shown()?;
        let known = desk.folder.host_key()?;
        self.agrees(&key, known.as_ref(), ctx)?;
        let same = known.as_ref() == Some(&key)
            && desk.folder.address()? == Some(self.login.address);
        let next = desk.folder.next();
        if !same {
            server.folder = &next;
        }
        server.folder.trust(&self.login, &key)?;
        let needs = desk.needs(&self.login, &server.run_key()?)?;
        for need in server.answers(&needs)?.lacks {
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

impl ServerAct {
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
        let mut server = Server {
            runner: &system,
            folder: &desk.folder,
            setup_key: desk.folder.setup_key(),
            login: login.clone().unwrap_or_else(|| Login::of_runs(address)),
        };
        let run_key = desk.folder.run_key_public()?.unwrap_or_default();
        let needs =
            desk.needs(&login.unwrap_or_else(|| Login::of_runs(address)), &run_key)?;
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
                "not asked, since root alone can: {}\n",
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

impl Command for ServerArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let desk = Desk::of(ctx)?;
        match self.act {
            ServerAct::Prepare(args) => args.prepare(&desk, ctx)?,
            ServerAct::Check => {
                if !ServerAct::check(&desk, ctx)? {
                    return Ok(ExitCode::from(NO));
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}
