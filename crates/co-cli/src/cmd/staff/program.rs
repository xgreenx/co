//! A member in another vendor's program: where its launcher keeps what, its CLI, the lock that this starts under, and a start
//! of it by hand.

use std::{
    error::Error,
    fmt,
    os::unix::process::CommandExt as _,
    path::Path,
    process::ExitCode,
    sync::Arc,
};

use clap::Args;
use co_adapters::{
    Adapter,
    Vendor,
    Written,
    config::{
        HarnessToml,
        MemberRow,
    },
    program::Locks,
};
use co_command::lock::{
    LockFolder,
    own::Started,
};
use co_core::{
    Build,
    CompanySession,
    Home,
    IfThere as _,
    LauncherRecord,
    MemberName,
    Refusal,
    SharedRecord,
    StartLead,
};
use co_staff::harness::launcher::{
    SEAT,
    STATE,
};
use co_store::roster::{
    Member,
    Roster,
};
use co_sys::{
    FileLock,
    OwnFolder as _,
    PlainFolder,
};

use crate::{
    Company,
    Context,
};

/// The lock as it was laid last, asked anew at each start of the member's program.
struct LaidLock {
    home: Home,
    started: Started,
}

impl Locks for LaidLock {
    fn lead(&self, program: &Path) -> Result<StartLead, Box<dyn Error + Send + Sync>> {
        Ok(LockFolder::of(&self.home)?.own(&self.started, program)?)
    }
}

/// A member in another vendor's program, as the company's settings place it.
pub(crate) struct Placed {
    /// The company's settings as its launcher pinned them.
    pub(crate) build: Build,
    /// Its row on the staff.
    pub(crate) member: Member,
    /// Its name.
    pub(crate) name: MemberName,
    /// Its session.
    pub(crate) session: CompanySession,
    /// The settings of all of them.
    pub(crate) config: HarnessToml,
    /// Its row there.
    pub(crate) row: MemberRow,
    /// What its launcher keeps.
    pub(crate) record: Arc<SharedRecord>,
    /// Its CLI.
    pub(crate) adapter: Box<dyn Adapter>,
}

impl Placed {
    /// The member `named` of `company`.
    pub(crate) fn of(
        company: &Company<'_>,
        named: &str,
        refused: impl Fn(&dyn fmt::Display) -> Refusal,
    ) -> Result<Placed, Refusal> {
        let home = company.home()?;
        let build = company.build().pinned().map_err(|e| refused(&e))?;
        // An outside harness starts only while the company's settings read.
        company.config()?;
        let roster = Roster::of(&**company.reader()?).map_err(|e| refused(&e))?;
        let member = roster
            .member(named)
            .ok_or_else(|| refused(&"no member of the staff has that name"))?
            .clone();
        let vendor: Vendor = member.harness.parse().map_err(|e| refused(&e))?;
        let session: CompanySession = member.session.parse().map_err(|e| refused(&e))?;
        let name: MemberName = member.name.parse().map_err(|e| refused(&e))?;
        let config = HarnessToml::of(&build).map_err(|e| refused(&e))?;
        let row = config.member(&name).map_err(|e| refused(&e))?.clone();
        let record = SharedRecord::at(home.launchers().join(name.as_str()));
        let record = Arc::new(record);
        let locks = LaidLock {
            home: home.clone(),
            started: Started {
                name: name.clone(),
                session: session.to_string(),
            },
        };
        let install = config
            .install(
                (vendor, &row),
                home.path(),
                Arc::new(locks),
                Arc::clone(&record),
            )
            .map_err(|e| refused(&e))?;
        Ok(Placed {
            adapter: vendor.adapter(install).map_err(|e| refused(&e))?,
            build,
            member,
            name,
            session,
            config,
            row,
            record,
        })
    }
}

/// `co harness cli`.
#[derive(Debug, Args)]
pub struct CliArgs {
    /// the harness member, by its name on the staff
    pub member: String,
    /// the words for the member's vendor CLI, such as `login`, behind `--`
    #[arg(last = true)]
    pub words: Vec<String>,
}

impl CliArgs {
    /// Becomes the member's CLI with its home, its variables and its lock. Nothing else of the CLI runs until it ends: each
    /// renews the sign-in.
    pub(crate) fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let refused = |e: &dyn fmt::Display| {
            Refusal::new(format!("co harness cli {}: {e}", self.member))
        };
        let lock = LockFolder::of(ctx.company.home()?).map_err(|e| refused(&e))?;
        // Where none is laid, none holds it.
        let held = lock.holds_this().if_there().map_err(|e| refused(&e))?;
        if held == Some(true) {
            return Err(refused(
                &"this command runs under a lock itself, so a person types it in a terminal, or the manager",
            ));
        }
        let placed = Placed::of(&ctx.company, &self.member, refused)?;
        let folder = placed.record.folder();
        let launchers = ctx.company.home()?.launchers();
        let state = Path::new(placed.name.as_str()).join(STATE);
        let made = launchers
            .make_own()
            .and_then(|()| PlainFolder::made_below(&launchers, &state));
        made.map_err(|e| refused(&PlainFolder::explained(e)))?;
        let seat = FileLock::try_open(&folder.join(SEAT)).map_err(|e| refused(&e))?;
        let runs = LauncherRecord::read(folder)
            .map_err(|e| refused(&e))?
            .harness_runs();
        let Some(seat) = seat.filter(|_| !runs) else {
            return Err(refused(
                &"its program runs now, for its launcher or for another person: try again once that ended",
            ));
        };
        let adapter = &placed.adapter;
        adapter.keep_home().map_err(|e| refused(&e))?;
        // The same files the launcher lays before each summon (agy's `.zshenv`, which clears its service's variables
        // from a command's shell): without them the program does not start.
        for Written { path, text } in adapter.before_start() {
            let name = path
                .file_name()
                .ok_or_else(|| refused(&"a start file needs a name"))?;
            let parent = path.parent().unwrap_or(Path::new(""));
            PlainFolder::made_below(&launchers, &state.join(parent))
                .and_then(|folder| {
                    folder.replace_as(name, ".cli-setup-", text.as_bytes(), 0o644)
                })
                .map_err(|e| refused(&PlainFolder::explained(e)))?;
        }
        let start = adapter.program().start(
            adapter.vendor(),
            &self.words,
            &folder.join(STATE),
            &adapter.env(),
        );
        let start = start.map_err(|e| refused(&e))?;
        // The program holds the lock from here on, as long as it runs.
        seat.outlives_this().map_err(|e| refused(&e))?;
        let mut command = start.command().map_err(|e| refused(&e))?;
        Err(refused(&command.exec()))
    }
}
