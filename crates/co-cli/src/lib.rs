//! The `co` command.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

/// Each area's commands, one clap enum per area. Each top-level name belongs to one area.
pub mod cmd {
    pub mod agent;
    pub mod awaited;
    pub mod aws;
    pub mod callers;
    pub mod claude;
    pub mod company;
    mod counted;
    pub mod daemon;
    pub mod disk;
    pub mod docker;
    mod doers;
    pub mod env_file;
    pub mod hook;
    pub mod knowledge;
    pub mod ledger;
    pub mod limits;
    pub mod lints;
    pub mod listening;
    pub mod lock;
    pub mod memory;
    pub mod msg;
    pub mod names;
    pub mod note;
    pub mod offer;
    pub mod order;
    pub mod page;
    pub mod pages;
    pub mod plan_row;
    pub mod prs;
    pub mod question;
    pub mod reading;
    pub mod roles;
    pub mod run;
    pub mod self_merge;
    pub mod settings;
    pub mod shims;
    pub mod slack;
    pub mod staff;
    pub mod task;
    pub mod tell;
    pub mod timeout;
    pub mod update;
    pub mod usage;
    pub mod watch;
    pub mod word;
}

// The crates a company's own tests of its tables use, so its package depends on this one alone.
pub use co_adapters;
pub use co_command;
pub use co_core;
pub use co_memory;
pub use co_reader;
pub use co_roles;
pub use co_watch;
pub use co_web;

pub mod about;
mod git_in;
mod handing;
mod landing;
pub mod main_head;
pub mod piped;
pub mod provenance;
mod row_runs;
pub mod unwound;
pub mod wake;

use std::{
    cell::OnceCell,
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fmt,
    path::{
        Component,
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        LazyLock,
    },
    time::{
        Duration,
        Instant,
    },
};

use about::About;
use clap::{
    CommandFactory as _,
    FromArgMatches as _,
    Parser,
    Subcommand,
};
use cmd::{
    agent::AgentArgs,
    awaited::WaitCommand,
    aws::AwsArgs,
    callers::CallersArgs,
    claude::ClaudeArgs,
    company::CompanyArgs,
    daemon::{
        DaemonArgs,
        calls::Calls,
        hearing::StoreHearing,
    },
    disk::DiskArgs,
    docker::DockerArgs,
    hook::HookArgs,
    knowledge::KnowledgeArgs,
    ledger::LedgerArgs,
    limits::LimitsArgs,
    lints::FreeFunctionsArgs,
    lock::LockArgs,
    memory::MemoryArgs,
    msg::{
        Desk,
        Msg,
        MsgArgs,
        MsgCommand,
        outbox::Outbox,
    },
    names::NamesArgs,
    page::PageArgs,
    prs::PrsArgs,
    question::{
        AnswerArgs,
        AskArgs,
    },
    roles::RolesArgs,
    run::{
        RunCommand,
        start::StartCommand,
    },
    self_merge::SelfMergeCommand,
    settings::SettingsArgs,
    shims::ShimsArgs,
    slack::SlackArgs,
    staff::StaffArgs,
    task::TaskArgs,
    tell::TellArgs,
    timeout::TimeoutArgs,
    update::{
        CommandsArgs,
        UpdateArgs,
        version::VersionArgs,
    },
    usage::UsageArgs,
    watch::WatchArgs,
    word::WordCommand,
};
use co_core::{
    Build,
    Clock,
    Config,
    EachWay,
    Env,
    Home,
    MANAGER,
    Pid,
    Proc,
    Refusal,
    RoleSettings,
    SessionRecords,
    SettingsReader,
    System,
    SystemClock,
    TEAM_LEAD,
    company::{
        Settings,
        SettingsError,
    },
    daemon::{
        self,
        Daemon,
        NoSocket,
        Socket,
        StoreId,
        StoreKind,
    },
};
use co_messages::{
    files::{
        Files,
        Handing,
    },
    members::KeptStaff,
    queue::{
        Item,
        OpenRoute,
        QueueCheck,
    },
};
use co_staff::profile::Profile;
use co_store::{
    publish::{
        Logs,
        Spawn,
    },
    roster::{
        Directory,
        Member,
        Roster,
        Session,
        SessionError,
    },
    store::{
        LiveStore,
        ReadStore,
        Store,
    },
};
use co_sys::Used;
use co_watch::costs::Ran;
use jiff::Timestamp;
use landing::Landing;
use piped::{
    Output,
    Piped,
};
use provenance::Provenance;
use std::{
    io::{
        self,
        Write,
    },
    process::ExitCode,
};

/// The exit code of a command whose answer is no, or that nothing came to. 0 is yes or done, 1 says `co` refused or
/// failed, and 2 that the call was wrong.
pub const NO: u8 = 3;

/// The variable naming a plain folder of tasks to run against, for tests and dry runs.
const CO_STORE: &str = "CO_STORE";
/// The name it had before, refused where `CO_STORE` is unset.
const COMPANY_TASKS: &str = "COMPANY_TASKS";

/// The copy of the store `CO_STORE` names, and the company's own store beside it, which the copy's writes keep
/// out of; none where the build is in no checkout.
struct Copied<'a> {
    folder: &'a Path,
    live: Option<LiveStore>,
}

/// How long a forward step waits for the daemon to name its caller's open items.
const QUEUE_DEADLINE: Duration = Duration::from_secs(10);

/// A `co` command: how it meets its caller's queue, and what it does.
///
/// Each body runs on its own command's check, so a stop's or a resolution's body never runs a forward step's: a type
/// whose variants differ in level hands each one a check of its own ([`Checked::hand`]). A read may share a type with
/// forward steps, since it gets no store to write in ([`Company::store`]). A verdict is the one command whose
/// arguments choose its level, approve a forward step and changes a stop, over one body.
pub trait Command: Sized {
    /// How the command meets its caller's queue: [`Context::run`] refuses a `Forward` while an open item of the
    /// caller's holds it, and a `Read` gets no store to write in.
    fn queue(&self) -> QueueCheck;

    /// Whether this forward step does not wait on `item`, an open item of its caller's.
    fn passes(&self, _item: &Item) -> bool {
        false
    }

    /// What this forward step is about, so that it goes on over an unread message about something else; none where each
    /// unread message holds it.
    fn about(&self) -> Option<About> {
        None
    }

    /// Runs the command, to the exit code it ends with. `checked` is [`Context::run`]'s proof that the caller's queue
    /// allows this command at the level it declares.
    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal>;
}

impl<C: Command> Command for Box<C> {
    fn queue(&self) -> QueueCheck {
        (**self).queue()
    }

    fn passes(&self, item: &Item) -> bool {
        (**self).passes(item)
    }

    fn about(&self) -> Option<About> {
        (**self).about()
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        checked.hand(ctx, *self)
    }
}

/// What a command reads and where it prints. Two fields, so a command holds the store while it writes its output.
pub struct Context<'a> {
    /// The company the command runs in: its store, session and config, each read on first use, and the clock.
    pub company: Company<'a>,
    /// Standard output, or the buffer of a caller that runs the command in-process.
    pub out: &'a mut dyn Output,
}

/// The company's clock, which its store tells its events' times by.
struct Shared(Arc<dyn Clock + Send + Sync>);

impl Clock for Shared {
    fn now(&self) -> Timestamp {
        self.0.now()
    }

    fn sleep(&self, time: Duration) {
        self.0.sleep(time);
    }
}

pub use gate::Checked;

/// The queue check, its proof and the store it opens, in a module of their own: only [`Context::run_within`] makes a
/// [`Checked`], and only a check that is no read opens the company's store to write.
mod gate {
    use super::{
        About,
        Command,
        Company,
        Context,
        Copied,
        ExitCode,
        Held,
        Landing,
        QueueCheck,
        Refusal,
        Shared,
    };
    use crate::{
        cmd::msg::{
            ANSWER,
            Reads,
            Show,
        },
        handing::ToDaemon,
    };
    use co_core::{
        System,
        daemon::ask,
    };
    use co_messages::{
        envelope::{
            MessageId,
            ShowRoute,
        },
        queue::Item,
    };
    use co_store::store::{
        ReadStore,
        Store,
    };
    use std::{
        cell::OnceCell,
        marker::PhantomData,
        path::PathBuf,
        sync::Arc,
        time::Duration,
    };

    /// Proof that [`Context::run_within`] checked the command `C` against its caller's queue, at the level `C` declared,
    /// and let it run. Only `Context::run_within` makes one, and [`Checked::hand`] passes it on only at the same level.
    ///
    /// No other code makes one:
    ///
    /// ```compile_fail,E0451
    /// fn forge<C>() -> co_cli::Checked<C> {
    ///     co_cli::Checked { level: todo!(), command: std::marker::PhantomData }
    /// }
    /// ```
    ///
    /// nor copies one:
    ///
    /// ```compile_fail,E0599
    /// fn twice<C>(checked: co_cli::Checked<C>) -> (co_cli::Checked<C>, co_cli::Checked<C>) {
    ///     (checked.clone(), checked)
    /// }
    /// ```
    ///
    /// and a stop's check runs no forward step's body:
    ///
    /// ```compile_fail,E0308
    /// use co_cli::cmd::{company::ForwardArgs, question::BlockArgs};
    /// use co_cli::{Checked, Command, Context};
    ///
    /// fn reuse(ctx: &mut Context<'_>, checked: Checked<BlockArgs>, step: ForwardArgs) {
    ///     step.run(ctx, checked).ok();
    /// }
    /// ```
    pub struct Checked<C> {
        level: QueueCheck,
        command: PhantomData<fn() -> C>,
    }

    impl<C> Checked<C> {
        /// Runs `part` on this check, when `part` declares the level it passed at: how a command whose variants are
        /// commands of their own runs one without a second check. A part of another level is refused, so no stop's
        /// or resolution's check runs a forward step, and no read's runs a write.
        pub fn hand<P: Command>(
            self,
            ctx: &mut Context<'_>,
            part: P,
        ) -> Result<ExitCode, Refusal> {
            let level = part.queue();
            if level != self.level {
                return Err(Refusal::new(format!(
                    "a command checked as {:?} cannot run one that declares {level:?}",
                    self.level
                )));
            }
            part.run(ctx, Checked::at(level))
        }

        /// The proof of a check passed at `level`.
        fn at(level: QueueCheck) -> Checked<C> {
            Checked {
                level,
                command: PhantomData,
            }
        }
    }

    impl Context<'_> {
        /// Runs `command` as its caller's queue allows: a forward step only while the daemon names no open item of
        /// the caller's that holds a step but those it passes, and refused when the daemon cannot say; the first
        /// write of a new store, a stop, a resolution or a read at once. While only messages its transcript holds are
        /// open, the step waits for the model's line there.
        pub fn run<C: Command>(&mut self, command: C) -> Result<ExitCode, Refusal> {
            self.run_within(command, Landing::DEADLINE)
        }

        /// [`Context::run`], the step waiting for the model's line no longer than `deadline`.
        pub fn run_within<C: Command>(
            &mut self,
            command: C,
            deadline: Duration,
        ) -> Result<ExitCode, Refusal> {
            let level = command.queue();
            // A store that holds nothing holds no item either, and its first write may come before its daemon.
            if level == QueueCheck::Forward && !self.company.writer()?.is_new()? {
                let look = || -> Result<Vec<Item>, Refusal> {
                    let mut open = self.company.queue()?;
                    open.retain(|item| item.holds_a_step() && !command.passes(item));
                    Ok(open)
                };
                let mut open = look()?;
                if let Some(landing) = Landing::of(&open) {
                    open = landing.wait(deadline, look)?;
                }
                if let Some(about) = command.about() {
                    open = self.over(about, open)?;
                }
                if !open.is_empty() {
                    return Err(Refusal::of(self.held(open)));
                }
            }
            command.run(self, Checked::at(level))
        }

        /// What of `open` still holds a step on `about`. Each unread message about something else is printed, and marked
        /// read where the caller reads the command's output; else it comes with its next call.
        fn over(&mut self, about: About, open: Vec<Item>) -> Result<Vec<Item>, Refusal> {
            if !open.iter().any(|item| matches!(item, Item::Unread { .. })) {
                return Ok(open);
            }
            let about = about.whole(&self.company)?;
            let reads = self.company.reads();
            let mut held = Vec::new();
            for item in open {
                let Item::Unread { id, .. } = &item else {
                    held.push(item);
                    continue;
                };
                let shown = ask::<ShowRoute>(self.company.daemon()?, id, ANSWER);
                let passed =
                    shown.is_ok_and(|received| !about.stopped_by(&received.message));
                if !passed || reads != Reads::Nothing && self.show(*id, reads).is_err() {
                    held.push(item);
                }
            }
            Ok(held)
        }

        /// What `open` refuses a step with: each unread message is printed, unless the caller reads nothing of that, and
        /// marked read where it reads the command's output. The refusal names one that stays unread.
        fn held(&mut self, open: Vec<Item>) -> Held {
            let reads = self.company.reads();
            let (shown, open) = open.into_iter().partition(|item| match item {
                Item::Unread { id, .. } if reads != Reads::Nothing => {
                    self.show(*id, reads).unwrap_or_else(|error| {
                        tracing::warn!(%id, %error, "an unread message does not show");
                        false
                    })
                }
                Item::Unread { .. } | Item::Ask { .. } | Item::Learned { .. } => false,
            });
            Held { shown, open }
        }

        /// Prints the caller's message `id` where it `reads` it, and marks it read: whether it did. One printed to the
        /// errors stays unread, since those may go to a file that nobody opens, and so does one whose reader left.
        fn show(&mut self, id: MessageId, reads: Reads) -> Result<bool, Refusal> {
            let (daemon, home) = (self.company.daemon()?, self.company.home()?);
            match reads {
                Reads::Out | Reads::Nothing => {
                    Show { id }.print(daemon, home, &mut *self.out)
                }
                Reads::Errors => {
                    Show { id }.tell(daemon, home, &mut std::io::stderr())?;
                    Ok(false)
                }
            }
        }
    }

    /// The company's store, opened on first use in each of its two modes, which stay apart: a read run inside a
    /// writing command, or after one, still gets the store open to read.
    #[derive(Default)]
    pub(crate) struct Stores {
        writer: OnceCell<Arc<Store>>,
        reader: OnceCell<Arc<ReadStore>>,
    }

    impl Company<'_> {
        /// The company's store to write, for `checked`'s command: a forward step, a stop, a resolution or the store's upkeep. A command
        /// that declares `Read` skipped the check of its open messages, so it gets none.
        pub fn store<C>(&self, checked: &Checked<C>) -> Result<&Arc<Store>, Refusal> {
            match checked.level {
                QueueCheck::Read => Err(Refusal::new(
                    "this command only reads, so nothing writes through it.",
                )),
                QueueCheck::Forward
                | QueueCheck::Stop(_)
                | QueueCheck::Resolve
                | QueueCheck::Upkeep => self.writer(),
            }
        }

        /// The company's store to read, which any code may do. It loads no settings, so a settings file that does not
        /// read stops no command that only reads.
        pub fn reader(&self) -> Result<&Arc<ReadStore>, Refusal> {
            if let Some(store) = self.stores.reader.get() {
                return Ok(store);
            }
            let store = match self.copy()? {
                Some(Copied { folder, .. }) => ReadStore::folder(folder),
                None => ReadStore::company(&self.own_store()?, System::default()),
            };
            let store = Arc::new(store.with_clock(Shared(Arc::clone(&self.clock))));
            Ok(self.stores.reader.get_or_init(|| store))
        }

        /// The company's store, writable, its folder made when it is missing, starting `co publish` after each write
        /// that leaves commits unpublished.
        fn writer(&self) -> Result<&Arc<Store>, Refusal> {
            if let Some(store) = self.stores.writer.get() {
                return Ok(store);
            }
            let copy = self.copy()?;
            let own = copy.is_none();
            let store = match copy {
                Some(Copied {
                    folder,
                    live: Some(live),
                }) => Store::folder(folder).beside(live),
                Some(Copied { folder, live: None }) => Store::folder(folder),
                None => Store::company(
                    &self.own_store()?,
                    &self.config()?.approvals,
                    System::default(),
                ),
            };
            store.start()?;
            // The company's daemon applies its commands' writes; it starts again by itself, so nobody waits for it here.
            let store = match own.then(|| self.socket()).transpose()? {
                Some(socket) => store
                    .handing(ToDaemon(socket.clone().restarting_within(Duration::ZERO))),
                None => store,
            };
            // The publisher's log is named by the store's folder, which has to stand.
            let store = match own.then(|| self.publish(store.root())).flatten() {
                Some(publish) => store.publishing(publish),
                None => store,
            };
            let store = Arc::new(store.with_clock(Shared(Arc::clone(&self.clock))));
            Ok(self.stores.writer.get_or_init(|| store))
        }

        /// The main checkout, whose store this build may open.
        fn own_store(&self) -> Result<PathBuf, Refusal> {
            let main = self.main_checkout()?;
            Company::serves_one()?;
            Ok(main)
        }
    }
}

/// What refuses a caller's forward step.
struct Held {
    /// The messages the refusal printed, read by now.
    shown: Vec<Item>,
    /// The items still open.
    open: Vec<Item>,
}

impl fmt::Display for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.shown.is_empty() {
            write!(
                f,
                "you had {} unread message(s), printed with this refusal and now read: act on them, then run this again",
                self.shown.len()
            )?;
            // The print may have gone to a file of the reader's own, so each is named here too.
            for item in &self.shown {
                if let Item::Unread { id, from, at, .. } = item {
                    write!(
                        f,
                        "\n- {id} from {from} at {at}: co msg show {id} prints it again"
                    )?;
                }
            }
        }
        if !self.shown.is_empty() && !self.open.is_empty() {
            writeln!(f)?;
        }
        if !self.open.is_empty() {
            write!(f, "{}", Open(&self.open))?;
        }
        Ok(())
    }
}

/// A caller's open items, as a refusal and the block of its turn's end name them.
struct Open<'a>(&'a [Item]);

impl fmt::Display for Open<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "your queue has {} open item(s); resolve them first:",
            self.0.len()
        )?;
        for item in self.0 {
            match item {
                Item::Ask { id, from, at, .. } => write!(
                    f,
                    "\n- ask {id} from {from} at {at}: answer it (co msg send {from} --re {id}), say only that you \
                     have it (co msg taken {id}), hand it on (co msg hand {id} <member>) or park it (co msg park \
                     {id} --until \
                     <event> --reason <why>)",
                )?,
                Item::Unread { id, from, at, .. } => write!(
                    f,
                    "\n- unread {id} from {from} at {at}: read it (co msg show {id})"
                )?,
                Item::Learned { task } => write!(
                    f,
                    "\n- learned {task}: say what you learned (co memory learned {task} <N-… or nothing>)"
                )?,
            }
        }
        Ok(())
    }
}

/// The company a command runs in. Each part is read on first use and once per call, so a command that needs no
/// store loads none.
pub struct Company<'a> {
    env: &'a Env,
    build: Build,
    clock: Arc<dyn Clock + Send + Sync>,
    home: OnceCell<Home>,
    main: OnceCell<PathBuf>,
    stores: gate::Stores,
    session: OnceCell<Session>,
    config: OnceCell<Config>,
    daemon: OnceCell<Socket>,
}

impl<'a> Company<'a> {
    /// The company `env` names, its build folder `build`, its time and its store's told by `clock`.
    pub fn new(
        env: &'a Env,
        build: Build,
        clock: impl Clock + Send + Sync + 'static,
    ) -> Company<'a> {
        Company {
            env,
            build,
            clock: Arc::new(clock),
            home: OnceCell::new(),
            main: OnceCell::new(),
            stores: gate::Stores::default(),
            session: OnceCell::new(),
            config: OnceCell::new(),
            daemon: OnceCell::new(),
        }
    }

    /// The environment the command started with.
    pub fn env(&self) -> &Env {
        self.env
    }

    /// The build folder.
    pub fn build(&self) -> &Build {
        &self.build
    }

    /// The clock the company's time and its store's are told by.
    pub(crate) fn clock(&self) -> Arc<dyn Clock + Send + Sync> {
        Arc::clone(&self.clock)
    }

    /// Now.
    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// The home `HOME` names, else the user database's.
    pub fn home(&self) -> Result<&Home, Refusal> {
        if let Some(home) = self.home.get() {
            return Ok(home);
        }
        let home = match self.var("HOME") {
            Some(home) => Home::at(home),
            None => Company::user_home()?,
        };
        Ok(self.home.get_or_init(|| home))
    }

    /// The home the user database names, whatever `HOME` says.
    pub(crate) fn user_home() -> Result<Home, Refusal> {
        Home::of_user().map_err(|e| Refusal::new(format!("no home folder: {e}")))
    }

    /// The main checkout, whose `.tasks` is the company's store: found once per call.
    pub fn main_checkout(&self) -> Result<PathBuf, Refusal> {
        if let Some(main) = self.main.get() {
            return Ok(main.clone());
        }
        let main = Company::main_checkout_of(&self.build)?;
        Ok(self.main.get_or_init(|| main).clone())
    }

    /// The main checkout `build` lies in.
    pub(crate) fn main_checkout_of(build: &Build) -> Result<PathBuf, Refusal> {
        build
            .main_checkout(&System::default())
            .map_err(|e| Refusal::new(format!("no main checkout: {e}")))
    }

    /// Whether this binary may open a company's own store. One that serves the sample is refused: its owner is no word
    /// of that store, so it would read the company's rows wrongly and write wrong ones.
    pub fn serves_one() -> Result<(), Refusal> {
        match Settings::sample() {
            true => Err(Refusal::new(
                "this co is built with the sample's settings and opens no company's store: name a copy in CO_STORE, \
                 or run the co that `co update` installed",
            )),
            false => Ok(()),
        }
    }

    /// This binary's `publish`, its log beside the daemon's folder of the store at `tasks`; none, with a warning, when
    /// either is unknown, and then the writes wait for the next publisher.
    fn publish(&self, tasks: &Path) -> Option<Spawn> {
        let program = env::current_exe()
            .inspect_err(|e| {
                tracing::warn!(
                    "co: no publisher starts, as this binary's path is unknown: {e}"
                )
            })
            .ok()?;
        let id = StoreId::of(tasks)
            .inspect_err(|e| tracing::warn!("co: no publisher starts: {e}"))
            .ok()?;
        let home = self
            .records_home()
            .inspect_err(|e| tracing::warn!("co: no publisher starts: {e}"))
            .ok()?;
        Some(Spawn::new(program, Logs::of(&home, &id).commands))
    }

    /// The session running the command: the one the environment names beside a `CO_STORE` folder, else the
    /// Claude Code process above, which a command cannot pose as by setting its variables. Its record is read under
    /// the home the user database names, never `HOME`: a headless claude is named by its record, so a home the
    /// command chose would name any session.
    pub fn session(&self) -> Result<&Session, Refusal> {
        if let Some(session) = self.session.get() {
            return Ok(session);
        }
        let session = match self.copy()? {
            Some(_) => Session::from_env(self.env, None),
            None => {
                let user = Company::user_home()?;
                Session::of_process(&user)
            }
        }?;
        Ok(self.session.get_or_init(|| session))
    }

    /// The Claude conversation the command runs in: the one the environment names beside a `CO_STORE` folder, else
    /// the one the Claude Code process above runs, started, resumed or cleared, as `store`'s staff log knows it; none
    /// outside one.
    pub fn conversation(&self, store: &ReadStore) -> Result<Option<String>, Refusal> {
        if self.copy()?.is_some() {
            return Ok(self.session()?.claude.clone());
        }
        let records = Company::user_records()?;
        Ok(Roster::of(store)?.conversation(&records, &Pid::own().ancestors()))
    }

    /// Whether the claude that runs the command was started inside another one; beside a `CO_STORE` folder, which the
    /// environment names the session of, never.
    pub(crate) fn nested(&self) -> Result<bool, Refusal> {
        if self.copy()?.is_some() {
            return Ok(false);
        }
        Proc::nested(&Pid::own().ancestors()).ok_or_else(|| {
            Refusal::new(
                "the environment that this session's claude started with does not read",
            )
        })
    }

    /// Claude Code's records of its running sessions, under [`Company::user_home`].
    pub(crate) fn user_records() -> Result<SessionRecords, Refusal> {
        Ok(SessionRecords(Company::user_home()?.claude_sessions()))
    }

    /// The caller's name as the company's directory in `store` gives it, or its session id when it is no member.
    pub fn caller(&self, store: &ReadStore) -> Result<String, Refusal> {
        Ok(Directory::caller(store, self.session()?)?)
    }

    /// The member on `store`'s staff whose session runs the command; none, logged, where the session or the staff does
    /// not read.
    pub fn staff_member(&self, store: &ReadStore) -> Option<Member> {
        let session = self
            .session()
            .inspect_err(|error| tracing::warn!(%error, "co: no session names a member"))
            .ok()?;
        let roster = Roster::of(store)
            .inspect_err(|error| tracing::warn!(%error, "co: the roster did not read"))
            .ok()?;
        roster.by_session(&session.id).cloned()
    }

    /// Whether the manager or a team lead types the command, or somebody in a terminal outside every session. Beside a
    /// `CO_STORE` folder a Claude Code session is neither.
    pub(crate) fn is_lead_or_terminal(&self) -> Result<bool, Refusal> {
        let session = match Session::of_process(&Company::user_home()?) {
            Ok(_) if self.copy_folder().is_some() => return Ok(false),
            Ok(session) => session,
            Err(SessionError::NoClaude) => match Session::from_env(self.env, None) {
                Ok(session) => session,
                Err(_) => return Ok(true),
            },
            Err(error) => return Err(Refusal::of(error)),
        };
        let roster = Roster::of(&**self.reader()?)?;
        let member = roster.by_session(&session.id);
        Ok(member
            .is_some_and(|member| [MANAGER, TEAM_LEAD].contains(&member.role.as_str())))
    }

    /// The name of the manager whose session runs the command, as `store`'s tasks and staff give it; none for anybody
    /// else, and logged where no session is known.
    pub(crate) fn manager(&self, store: &ReadStore) -> Result<Option<String>, Refusal> {
        let Ok(session) = self
            .session()
            .inspect_err(|error| tracing::warn!(%error, "co: no session names a member"))
        else {
            return Ok(None);
        };
        let directory = Directory::load(store)?;
        Ok(directory
            .member(session)
            .filter(|member| directory.is_manager(member))
            .map(|member| directory.label(member).to_owned()))
    }

    /// The home of the store's daemon, whose Claude Code records and transcripts tell each member's conversation:
    /// `HOME`'s beside a `CO_STORE` folder, else the user database's, which a command cannot redirect by setting
    /// `HOME`.
    pub fn records_home(&self) -> Result<Home, Refusal> {
        match self.copy()? {
            Some(_) => Ok(self.home()?.clone()),
            None => Company::user_home(),
        }
    }

    /// The folder the store's daemon keeps its own files in, under [`Company::records_home`].
    pub fn state_dir(&self) -> Result<PathBuf, Refusal> {
        let id = StoreId::of(self.reader()?.root())?;
        Ok(self.records_home()?.state_dir(&id))
    }

    /// The folder that members' commands keep their files in, [`Home::members_dir`] under [`Company::records_home`].
    pub fn members_dir(&self) -> Result<PathBuf, Refusal> {
        let id = StoreId::of(self.reader()?.root())?;
        Ok(self.records_home()?.members_dir(&id))
    }

    /// The hearing over `store`'s members and the transcripts under [`Company::records_home`]: what a person typed
    /// into a member's conversation, and a person's stop of it.
    pub fn hearing(&self, store: &Arc<ReadStore>) -> Result<StoreHearing, Refusal> {
        Ok(StoreHearing::of(
            &self.records_home()?,
            Arc::new(KeptStaff::of(Arc::clone(store))),
            Arc::clone(&self.clock),
        ))
    }

    /// The folder `CO_STORE` names; none where it is unset or empty.
    pub(crate) fn copy_folder(&self) -> Option<&OsString> {
        Desk::copy(self.env)
    }

    /// The copy of the store `CO_STORE` names, on which the environment names the session; none without it.
    /// Refused when it is the company's own store, the main checkout's `.tasks`, or a folder inside it, whose writes
    /// the store's next commit could take ([`LiveStore::holds`]), or when it climbs by `..`. The copy keeps its own
    /// writes out of the company's store too, through a link inside it ([`Store::beside`]). A build in no checkout
    /// has no company store, which a command without the variable refuses.
    fn copy(&self) -> Result<Option<Copied<'_>>, Refusal> {
        let Some(folder) = self.copy_folder().map(Path::new) else {
            Desk::renamed(self.env)?;
            return Ok(None);
        };
        if folder.components().any(|part| part == Component::ParentDir) {
            return Err(Refusal::new(format!(
                "CO_STORE {}: name the folder without `..`",
                folder.display()
            )));
        }
        let Ok(main) = self.main_checkout() else {
            return Ok(Some(Copied { folder, live: None }));
        };
        let store = Store::company_folder(&main);
        let live = LiveStore::at(&store);
        match live.is_some_and(|live| live.holds(folder)) {
            true => Err(Refusal::new(format!(
                "CO_STORE names the company's store, {}, or a folder in it: it takes a copy",
                store.display()
            ))),
            false => Ok(Some(Copied { folder, live })),
        }
    }

    /// The company's config, from the build folder.
    pub fn config(&self) -> Result<&Config, Refusal> {
        if let Some(config) = self.config.get() {
            return Ok(config);
        }
        let config = Config::load(&self.build)?;
        Ok(self.config.get_or_init(|| config))
    }

    /// The co daemon serving the store.
    pub fn daemon(&self) -> Result<&dyn Daemon, Refusal> {
        Ok(self.socket()?)
    }

    /// The socket of the daemon serving the store, where [`Socket::of`] names it: a `CO_STORE` copy's under the
    /// home `HOME` names, the company's under the user database's.
    pub fn socket(&self) -> Result<&Socket, Refusal> {
        if let Some(socket) = self.daemon.get() {
            return Ok(socket);
        }
        let (id, kind) = self.served()?;
        let socket = Socket::of(&id, kind)?;
        Ok(self.daemon.get_or_init(|| socket))
    }

    /// The daemon's door to the other machine; none where the store is a copy, or the daemon has none.
    pub fn calls(&self) -> Result<Option<PathBuf>, Refusal> {
        let (id, kind) = self.served()?;
        if matches!(kind, StoreKind::Copy(_)) {
            return Ok(None);
        }
        let home = kind
            .home()
            .map_err(|e| Refusal::new(format!("this user's home folder: {e}")))?;
        Ok(Some(Calls::socket(&home, &id)).filter(|door| door.exists()))
    }

    /// The store the servers serve, and which one it is.
    fn served(&self) -> Result<(StoreId, StoreKind<'_>), Refusal> {
        let id = StoreId::of(self.reader()?.root())?;
        let kind = match self.copy()? {
            Some(_) => StoreKind::Copy(self.home()?),
            None => StoreKind::Company,
        };
        Ok((id, kind))
    }

    /// The sockets of the owner's page, under the same home as the daemon's.
    pub(crate) fn page_sockets(&self) -> Result<EachWay<PathBuf>, Refusal> {
        let (id, kind) = self.served()?;
        let home = kind.home().map_err(NoSocket::NoHome)?;
        Ok(EachWay {
            inside: home.page_socket(&id),
            internet: Some(home.page_internet_socket(&id)),
        })
    }

    /// The files the owner sent on the page of this store.
    pub(crate) fn owners_files(&self) -> Result<Files, Refusal> {
        let (id, kind) = self.served()?;
        let home = kind.home().map_err(NoSocket::NoHome)?;
        Ok(Files::beside(&home.words_dir(&id)))
    }

    /// What the caller's files go out from: its own work folder, under the home of the user who runs this.
    pub(crate) fn outbox(&self) -> Result<Outbox, Refusal> {
        let (id, kind) = self.served()?;
        let home = kind.home().map_err(NoSocket::NoHome)?;
        let name = self.caller(self.reader()?)?;
        let folder = Profile::new(name.as_str(), RoleSettings::default()).folder(&home);
        Ok(Outbox {
            folder: folder.ok_or_else(|| {
                Refusal::new(format!(
                    "{name} has no folder of its own in {}",
                    home.work().display()
                ))
            })?,
            handing: Handing::of(&home, &id),
        })
    }

    /// The caller's open items, as the daemon names them.
    pub fn queue(&self) -> Result<Vec<Item>, Refusal> {
        daemon::ask::<OpenRoute>(self.daemon()?, &(), QUEUE_DEADLINE)
            .map_err(|e| Refusal::new(format!("cannot read your queue: {e}")))
    }

    /// A variable of the environment as the OS holds it, none when unset or empty.
    fn var(&self, key: &str) -> Option<&OsStr> {
        self.env
            .0
            .get(OsStr::new(key))
            .map(OsString::as_os_str)
            .filter(|value| !value.is_empty())
    }
}

/// What `co --version` prints behind the name.
static VERSION: LazyLock<String> = LazyLock::new(|| Provenance::here().to_string());

/// The `co` command line.
#[derive(Debug, Parser)]
#[command(
    name = "co",
    version = VERSION.as_str(),
    about = "The company's tool: tasks, reviews, messages, the gate and the watcher."
)]
pub struct Cli {
    #[command(subcommand)]
    command: Area,
}

/// A command that runs, for the record of how long each takes.
pub struct Timed {
    /// Its name, without what it was given: `pr state`; none for one that waits.
    name: Option<String>,
    began: Instant,
}

impl Timed {
    /// Adds how long it ran to the record, and whether it ended with `code` for a success. That it can't stops no command.
    pub fn note(self, code: ExitCode) {
        let Some(name) = self.name else { return };
        let noted = Home::of_env().and_then(|home| {
            let version = Provenance::here().to_string();
            Ran::of(&home).note(
                &version,
                &name,
                self.began.elapsed(),
                code == ExitCode::SUCCESS,
            )
        });
        if let Err(error) = noted {
            tracing::debug!(%error, "how long the command ran was not written down");
        }
    }
}

impl Cli {
    /// The command line of this process, or its exit as clap says what is wrong with it.
    pub fn timed() -> (Cli, Timed) {
        let began = Instant::now();
        let matches = Cli::command().get_matches();
        let cli = Cli::from_arg_matches(&matches)
            .unwrap_or_else(|error| error.format(&mut Cli::command()).exit());
        let mut name = Vec::new();
        let mut at = &matches;
        while let Some((word, below)) = at.subcommand() {
            name.push(word);
            at = below;
        }
        let name = (!cli.waits()).then(|| name.join(" "));
        (cli, Timed { name, began })
    }

    /// Whether the command lasts as long as what it waits for, starts or serves, so that its time tells nothing of co.
    pub fn waits(&self) -> bool {
        matches!(
            self.command,
            Area::Timeout(_)
                | Area::Claude(_)
                | Area::Slack(_)
                | Area::Daemon(_)
                | Area::Page(_)
                | Area::Update(_)
                | Area::Version(_)
                | Area::Run(
                    RunCommand::Turn(_)
                        | RunCommand::Call
                        | RunCommand::Again(_)
                        | RunCommand::Stop(_)
                )
                | Area::Start(_)
                | Area::Agent(_)
                | Area::Watch(WatchArgs::Webhook)
                | Area::Msg(MsgArgs::Msg(
                    MsgCommand::Ring(_) | MsgCommand::Mail(Msg::Wait(_))
                ))
        )
    }

    /// Runs the command: the exit code it ended with ([`NO`] where the answer is no), or 1 with `co: <why>` on
    /// standard error when co refused it.
    pub fn run(self) -> ExitCode {
        if let Err(e) = Settings::check() {
            let said = match (e, &self.command) {
                (SettingsError::Missing(file), Area::Update(_)) => {
                    format!("co: {}", UpdateArgs::restored(file.clone()))
                }
                (SettingsError::Missing(_), _) => format!(
                    "co has {e}\nSet up a company:   https://github.com/xgreenx/co#set-up-a-company\n\
                     Look around first:  co --help"
                ),
                (e, _) => format!("co: {e}"),
            };
            writeln!(io::stderr(), "{said}").ok();
            return ExitCode::FAILURE;
        }
        SettingsReader {
            built_from: provenance::committed(),
        }
        .serve();
        System::tell_ended(Used::ended);
        let env = Env::current();
        let mut out = Piped::new(io::stdout());
        let mut ctx = Context {
            company: Company::new(&env, Build::compiled(), SystemClock),
            out: &mut out,
        };
        let code = ctx.run(self.command).unwrap_or_else(|refusal| {
            // Standard error may be closed; the exit code still says co refused.
            writeln!(io::stderr(), "co: {refusal}").ok();
            ExitCode::FAILURE
        });
        let used = Used::by_the_process();
        tracing::debug!(
            programs = used.programs,
            files = used.files,
            bytes = used.bytes,
            looks = used.looks,
            tallies = used.tallies,
            "what the command asked of the system"
        );
        code
    }
}

/// Every `co` command, each from the area that owns it.
#[derive(Debug, Subcommand)]
pub enum Area {
    /// `task`, `queue` and `publish`: the task store's commands.
    #[command(flatten)]
    Task(TaskArgs),
    /// `decision`, `needs`, `remind` and `recall`.
    #[command(flatten)]
    Ledger(LedgerArgs),
    /// `cut`: the staff-cut judge over sessions' usage stops.
    #[command(flatten)]
    Limits(LimitsArgs),
    /// `shims` and `gh-app`: the gh and git shims and the GitHub App token.
    #[command(flatten)]
    Shims(ShimsArgs),
    /// The search for the company in what strangers may read: a push, a text or a folder of code.
    #[command(subcommand)]
    Names(NamesArgs),
    /// Runs a command and stops it, with every process of its group, once it ran too long: exit 124 then, the
    /// command's own code otherwise. `bin/shims/timeout` hands its arguments over.
    Timeout(TimeoutArgs),
    /// Starts Claude Code with the arguments given, signed in as every claude that co starts, by `[claude]` in
    /// `company.toml`.
    Claude(ClaudeArgs),
    /// `hook`: Claude Code's hooks into co.
    #[command(flatten)]
    Hook(HookArgs),
    /// `msg`: the company's messages.
    #[command(flatten)]
    Msg(MsgArgs),
    /// The owner's list: what waits on the owner now. A manager adds an item and takes it off.
    #[command(subcommand)]
    Wait(WaitCommand),
    /// Ask a question of a task: it goes to whom your role escalates to, and the task stays open until it is answered.
    Ask(AskArgs),
    /// Tell the owner what happened in a task you work on: a note in its talk on their page.
    Tell(TellArgs),
    /// Answer a question that is with you, pass it on, or take back your own.
    Answer(AnswerArgs),
    /// The owner's words from the page, looked up by their number.
    #[command(subcommand)]
    Word(WordCommand),
    /// The company's application in Slack, and what the team does in its threads.
    Slack(SlackArgs),
    /// `next`, `github` and `webhook`: what waits on the caller, what the daemon asked of GitHub, and GitHub's webhook
    /// deliveries.
    #[command(flatten)]
    Watch(WatchArgs),
    /// `assign`, `take`, `unassign`, `handover`, `plan`, `route`, `step`, `pr`,
    /// `thread`, `verdict`, `block`, `resolve` and `run`: task actions.
    #[command(flatten)]
    Company(CompanyArgs),
    /// The server that answers co's requests on the company store's socket.
    Daemon(DaemonArgs),
    /// The server of the owner's page, which its proxy hands each request to on a Unix socket.
    Page(PageArgs),
    /// Installs the co that main names as bin/co-current.
    Update(UpdateArgs),
    /// Bring a version of co live, or go back to the one before, as far as the approvals allow; run it again to go on.
    Version(VersionArgs),
    /// Switch the lock of macOS that members' commands start under on or off.
    Lock(LockArgs),
    /// Every command this binary serves, one a line, which `co update` asks a new binary for.
    #[command(hide = true)]
    Commands(CommandsArgs),
    /// The free functions of the Rust files on standard input, before and after a change, a line for each file: the daemon
    /// starts it, since a text that nests deep enough ends whoever parses it.
    #[command(hide = true)]
    FreeFunctions(FreeFunctionsArgs),
    /// The settings the services read at their start, each read as they read it, which
    /// `co update` asks before a restart.
    #[command(hide = true)]
    Settings(SettingsArgs),
    /// `staff`, `harness` and `join`: members and their sessions.
    #[command(flatten)]
    Staff(StaffArgs),
    /// `roles`: role cards and their exports.
    #[command(flatten)]
    Roles(RolesArgs),
    /// `knowledge`: product repositories' playbooks.
    #[command(flatten)]
    Knowledge(KnowledgeArgs),
    /// The tokens each task used and what for, per UTC day, and each member's live state, for the tasks and staff on
    /// standard input.
    Usage(UsageArgs),
    /// Where each pull request whose link is on standard input stands: its state, its head's checks, and how old an
    /// answer GitHub did not renew is.
    Prs(PrsArgs),
    /// Which merge lines merge by themselves.
    #[command(subcommand)]
    SelfMerge(SelfMergeCommand),
    /// Who calls what a change changes, up to the commands, hooks, duties, routes and files that reach it.
    #[command(subcommand)]
    Callers(CallersArgs),
    /// What could go from this machine's disk because it can be built or fetched again: old build folders and caches.
    /// It deletes nothing.
    Disk(DiskArgs),
    /// The virtual machine Docker runs in: whether it is on, and who holds it until when. It runs only while held.
    Docker(DockerArgs),
    /// Short sessions of the company's AWS accounts, cut to what `aws.toml` allows.
    Aws(AwsArgs),
    /// The machine's one queue of builds and tests.
    #[command(subcommand)]
    Run(RunCommand),
    /// `cargo` and `forge`: each with its own words, queued where they compile.
    #[command(flatten)]
    Start(StartCommand),
    /// One narrow job, read on standard input, handed to a small agent with only the tools it needs; prints only
    /// the agent's answer.
    Agent(AgentArgs),
    /// `memory`: the notes members write for each other.
    #[command(flatten)]
    Memory(MemoryArgs),
}

impl Command for Area {
    fn queue(&self) -> QueueCheck {
        match self {
            Area::Task(args) => args.queue(),
            Area::Ledger(args) => args.queue(),
            Area::Limits(args) => args.queue(),
            Area::Shims(args) => args.queue(),
            Area::Names(args) => args.queue(),
            Area::Timeout(args) => args.queue(),
            Area::Claude(args) => args.queue(),
            Area::Hook(args) => args.queue(),
            Area::Msg(args) => args.queue(),
            Area::Wait(args) => args.queue(),
            Area::Ask(args) => args.queue(),
            Area::Tell(args) => args.queue(),
            Area::Answer(args) => args.queue(),
            Area::Word(args) => args.queue(),
            Area::Slack(args) => args.queue(),
            Area::Watch(args) => args.queue(),
            Area::Company(args) => args.queue(),
            Area::Daemon(args) => args.queue(),
            Area::Page(args) => args.queue(),
            Area::Update(args) => args.queue(),
            Area::Version(args) => args.queue(),
            Area::Lock(args) => args.queue(),
            Area::Aws(args) => args.queue(),
            Area::Commands(args) => args.queue(),
            Area::FreeFunctions(args) => args.queue(),
            Area::Settings(args) => args.queue(),
            Area::Staff(args) => args.queue(),
            Area::Roles(args) => args.queue(),
            Area::Knowledge(args) => args.queue(),
            Area::Usage(args) => args.queue(),
            Area::Prs(args) => args.queue(),
            Area::SelfMerge(args) => args.queue(),
            Area::Callers(args) => args.queue(),
            Area::Disk(args) => args.queue(),
            Area::Docker(args) => args.queue(),
            Area::Run(args) => args.queue(),
            Area::Start(args) => args.queue(),
            Area::Agent(args) => args.queue(),
            Area::Memory(args) => args.queue(),
        }
    }

    fn passes(&self, item: &Item) -> bool {
        match self {
            Area::Company(args) => args.passes(item),
            _ => false,
        }
    }

    fn about(&self) -> Option<About> {
        match self {
            Area::Company(args) => args.about(),
            Area::Ledger(args) => args.about(),
            _ => None,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match self {
            Area::Task(args) => checked.hand(ctx, args),
            Area::Ledger(args) => checked.hand(ctx, args),
            Area::Limits(args) => checked.hand(ctx, args),
            Area::Shims(args) => checked.hand(ctx, args),
            Area::Names(args) => checked.hand(ctx, args),
            Area::Timeout(args) => checked.hand(ctx, args),
            Area::Claude(args) => checked.hand(ctx, args),
            Area::Hook(args) => checked.hand(ctx, args),
            Area::Msg(args) => checked.hand(ctx, args),
            Area::Wait(args) => checked.hand(ctx, args),
            Area::Ask(args) => checked.hand(ctx, args),
            Area::Tell(args) => checked.hand(ctx, args),
            Area::Answer(args) => checked.hand(ctx, args),
            Area::Word(args) => checked.hand(ctx, args),
            Area::Slack(args) => checked.hand(ctx, args),
            Area::Watch(args) => checked.hand(ctx, args),
            Area::Company(args) => checked.hand(ctx, args),
            Area::Daemon(args) => checked.hand(ctx, args),
            Area::Page(args) => checked.hand(ctx, args),
            Area::Update(args) => checked.hand(ctx, args),
            Area::Version(args) => checked.hand(ctx, args),
            Area::Lock(args) => checked.hand(ctx, args),
            Area::Aws(args) => checked.hand(ctx, args),
            Area::Commands(args) => checked.hand(ctx, args),
            Area::FreeFunctions(args) => checked.hand(ctx, args),
            Area::Settings(args) => checked.hand(ctx, args),
            Area::Staff(args) => checked.hand(ctx, args),
            Area::Roles(args) => checked.hand(ctx, args),
            Area::Knowledge(args) => checked.hand(ctx, args),
            Area::Usage(args) => checked.hand(ctx, args),
            Area::Prs(args) => checked.hand(ctx, args),
            Area::SelfMerge(args) => checked.hand(ctx, args),
            Area::Callers(args) => checked.hand(ctx, args),
            Area::Disk(args) => checked.hand(ctx, args),
            Area::Docker(args) => checked.hand(ctx, args),
            Area::Run(args) => checked.hand(ctx, args),
            Area::Start(args) => checked.hand(ctx, args),
            Area::Agent(args) => checked.hand(ctx, args),
            Area::Memory(args) => checked.hand(ctx, args),
        }
    }
}
