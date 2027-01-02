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
    pub(crate) mod changed;
    pub mod check;
    pub mod claude;
    pub mod code;
    pub mod company;
    pub mod compiles;
    mod counted;
    pub mod daemon;
    pub mod disk;
    pub mod docker;
    mod doers;
    pub mod env_file;
    pub mod findings;
    pub mod hook;
    pub mod init;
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
    pub mod research;
    pub mod roles;
    pub mod run;
    pub mod self_merge;
    pub mod server;
    pub mod settings;
    pub mod shims;
    pub mod slack;
    pub mod staff;
    pub mod start;
    pub mod task;
    pub mod tell;
    pub mod timeout;
    pub mod toolchain;
    pub mod unreleased;
    pub mod update;
    pub mod usage;
    pub mod watch;
    pub mod word;
    pub mod yes;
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
mod caller;
mod gate;
mod git_in;
mod handing;
pub mod happened;
mod landing;
pub mod main_head;
mod own_chat;
pub mod piped;
pub mod provenance;
mod row_runs;
mod served;
pub mod unwound;
pub mod wake;

use std::{
    cell::{
        Cell,
        OnceCell,
    },
    collections::BTreeSet,
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fmt,
    path::{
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
    Args as _,
    CommandFactory as _,
    Error as ClapError,
    FromArgMatches as _,
    Parser,
    Subcommand,
};
use cmd::{
    agent::AgentArgs,
    awaited::WaitCommand,
    aws::AwsArgs,
    callers::CallersArgs,
    check::CheckArgs,
    claude::ClaudeArgs,
    code::CodeArgs,
    company::{
        CompanyArgs,
        PrArgs,
    },
    daemon::{
        DaemonArgs,
        calls::Calls,
        compiler::Carried,
        hearing::StoreHearing,
    },
    disk::DiskArgs,
    docker::DockerArgs,
    findings::FindingsArgs,
    hook::HookArgs,
    init::InitArgs,
    knowledge::KnowledgeArgs,
    ledger::LedgerArgs,
    limits::LimitsArgs,
    lints::{
        FreeFunctionsArgs,
        kept::KeptChecksArgs,
    },
    lock::LockArgs,
    memory::MemoryArgs,
    msg::{
        Desk,
        Msg,
        MsgArgs,
        outbox::Outbox,
    },
    names::NamesArgs,
    page::PageArgs,
    prs::PrsArgs,
    question::{
        AnswerArgs,
        AskArgs,
    },
    research::ResearchCommand,
    roles::RolesArgs,
    run::{
        RunCommand,
        start::{
            StartArgs as ProgramArgs,
            StartCommand,
        },
    },
    self_merge::SelfMergeCommand,
    server::ServerCommand,
    settings::SettingsArgs,
    shims::ShimsArgs,
    slack::SlackArgs,
    staff::StaffArgs,
    start::StartArgs,
    task::TaskArgs,
    tell::TellArgs,
    timeout::TimeoutArgs,
    unreleased::UnreleasedArgs,
    update::{
        CommandsArgs,
        UpdateArgs,
        version::VersionArgs,
    },
    usage::UsageArgs,
    watch::WatchArgs,
    word::WordCommand,
    yes::YesArgs,
};
use co_core::{
    Build,
    Clock,
    Config,
    EachWay,
    Env,
    Home,
    Refusal,
    RoleSettings,
    SettingsReader,
    System,
    SystemClock,
    company::{
        Settings,
        SettingsError,
    },
    daemon::{
        NoSocket,
        Socket,
        StoreId,
        StoreKind,
    },
};
use co_github::Work;
use co_messages::{
    files::{
        Files,
        Handing,
    },
    members::KeptStaff,
    msg::acted::LeftOf,
    queue::{
        Item,
        QueueCheck,
    },
};
use co_review::own_piece::ActOn;
use co_run::Lanes;
use co_staff::profile::Profile;
use co_store::{
    publish::{
        Logs,
        Spawn,
    },
    roster::Session,
    store::{
        LiveStore,
        ReadStore,
    },
};
use co_sys::Used;
use co_watch::costs::Ran;
use jiff::Timestamp;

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

    /// What this command does for a piece of its caller's work, which it does from the chat of that piece alone; none for one
    /// that any chat may run.
    fn acts_on(&self) -> Option<ActOn> {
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

    fn acts_on(&self) -> Option<ActOn> {
        (**self).acts_on()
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

pub use gate::{
    Checked,
    Lands,
};

/// What refuses a caller's forward step.
struct Held {
    /// The messages the refusal printed, read by now.
    shown: Vec<Item>,
    /// The unread messages that a hook of the caller's brings.
    coming: Vec<Item>,
    /// The other items still open.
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
        if !self.coming.is_empty() {
            write!(
                f,
                "you have {} unread message(s), and this step waits for them. Their text comes with the result of this call or \
                 of your next one: act on them, then run this again",
                self.coming.len()
            )?;
            for item in &self.coming {
                if let Item::Unread { id, from, at, .. } = item {
                    write!(
                        f,
                        "\n- {id} from {from} at {at}: where it does not come, co msg show {id} prints it"
                    )?;
                }
            }
        }
        if !(self.shown.is_empty() && self.coming.is_empty() || self.open.is_empty()) {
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
                Item::Ask {
                    id, from, at, left, ..
                } => write!(
                    f,
                    "\n- ask {id} from {from} at {at}{}: answer it (co msg send {from} --re {id}); where it came to you \
                     by name, you may also say only that you have it (co msg taken {id}), hand it on (co msg hand {id} \
                     <lead or manager>) or park it (co msg park {id} --until <event> --reason <why>)",
                    LeftOf(left),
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
    /// The folder of the chat that the daemon runs the command for, in the place of the member of `session`; none for a command
    /// that somebody typed.
    chat: Option<PathBuf>,
    config: OnceCell<Config>,
    daemon: OnceCell<Socket>,
    /// Whether the command printed something that asks its caller for more, so that it is not the turn's last act.
    leaves_more: Cell<bool>,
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
            chat: None,
            config: OnceCell::new(),
            daemon: OnceCell::new(),
            leaves_more: Cell::new(false),
        }
    }

    /// The same for what the daemon runs in the place of the member of `session`, whose chat is in `folder`.
    pub(crate) fn in_chat(self, session: Session, folder: PathBuf) -> Company<'a> {
        Company {
            session: OnceCell::from(session),
            chat: Some(folder),
            ..self
        }
    }

    /// The folder that the command works in.
    pub(crate) fn folder(&self) -> &Path {
        self.chat.as_deref().unwrap_or(Path::new("."))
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
    /// End your turn with this call once it went through: write nothing after it, and call nothing beside it. The turn goes on
    /// where something still waits for you, and behind `co msg inbox` and `co pr link`, whose answers are for you to act on.
    /// What you wrote before the call is not looked through for questions to the owner.
    #[arg(long, global = true)]
    last: bool,
}

/// A command that runs, for the record of how long each takes.
pub struct Timed {
    /// Its name, without what it was given: `pr state`; none for one that waits.
    name: Option<String>,
    began: Instant,
    /// Tells whose command it is; none without settings that read.
    build: Option<Build>,
}

impl Timed {
    /// The record of the company that the command ran in.
    fn record(build: &Build) -> Result<Ran, Refusal> {
        let id = StoreId::of(&Desk::tasks(&Env::current(), build)?)?;
        Ok(Ran::of(&Home::of_env().map_err(Refusal::of)?, &id))
    }

    /// Adds how long it ran to the record, and whether it ended with `code` for a success. That it can't stops no command.
    pub fn note(self, code: ExitCode) {
        let (Some(name), Some(build)) = (self.name, self.build) else {
            return;
        };
        let time = self.began.elapsed();
        let noted = Timed::record(&build).and_then(|ran| {
            let version = Provenance::here().to_string();
            ran.note(&version, &name, time, code == ExitCode::SUCCESS)
                .map_err(Refusal::of)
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
        let args = env::args_os().collect();
        // Without settings that read there is no company whose table could name a program.
        let build = Settings::check().is_ok().then(Build::compiled);
        let (cli, words) = Cli::of(args, build.as_ref()).unwrap_or_else(|error| {
            // Help and a version are no failure.
            if let Some(build) = build.clone().filter(|_| error.use_stderr()) {
                Company::new(&Env::current(), build, SystemClock).note_goes_on();
            }
            error.exit()
        });
        let name = (!cli.waits()).then(|| words.join(" "));
        (cli, Timed { name, began, build })
    }

    /// The command line `args`, this program's name first, and the words that name its command. `lanes.toml` of `build` is
    /// read only where the command is neither co's own nor a program that co ships a row of; without `build` co knows those
    /// two alone.
    pub fn of(
        args: Vec<OsString>,
        build: Option<&Build>,
    ) -> Result<(Cli, Vec<String>), ClapError> {
        let mut programs = Cli::shipped();
        let mut command = Cli::with(&programs);
        let first = args.get(1).and_then(|word| word.to_str());
        let is_unknown = |word: &str| {
            !word.starts_with('-') && !Cli::has(word) && !programs.contains(word)
        };
        if let Some(build) = build
            && first.is_some_and(is_unknown)
        {
            programs = Cli::programs(build);
            command = Cli::with(&programs);
        }
        let matches = command.try_get_matches_from_mut(args)?;
        let cli = match matches.subcommand() {
            Some((name, words)) if programs.contains(name) => {
                let last = matches.get_flag("last");
                ProgramArgs::from_arg_matches(words).map(|args| Cli {
                    command: Area::Start(StartCommand {
                        name: name.to_owned(),
                        args,
                        last,
                    }),
                    last,
                })
            }
            _ => Cli::from_arg_matches(&matches),
        }
        .map_err(|error| error.format(&mut command))?;
        let mut words = Vec::new();
        let mut at = &matches;
        while let Some((word, below)) = at.subcommand() {
            words.push(word.to_owned());
            at = below;
        }
        Ok((cli, words))
    }

    /// Whether `name` is a command of co, which goes before a program of that name.
    pub fn has(name: &str) -> bool {
        name == "help" || Cli::command().find_subcommand(name).is_some()
    }

    /// The command line with each program that `co` starts for the company of `build`.
    pub fn of_company(build: &Build) -> clap::Command {
        Cli::with(&Cli::programs(build))
    }

    fn shipped() -> BTreeSet<String> {
        Lanes::shipped_programs().map(str::to_owned).collect()
    }

    /// The names of the programs that co starts by its own rows and by `lanes.toml` of `build`.
    fn programs(build: &Build) -> BTreeSet<String> {
        let mut programs = Cli::shipped();
        match Lanes::if_there(build) {
            Ok(lanes) => {
                let own = lanes.iter().flat_map(Lanes::own_programs);
                let own = own.map(|(name, _)| name.to_string());
                programs.extend(own.filter(|name| !Cli::has(name)));
            }
            Err(error) => {
                tracing::warn!(%error, "the programs that lanes.toml names are not known");
            }
        }
        programs
    }

    /// The command line with a command for each of `programs`, whose words behind the name are its own.
    fn with(programs: &BTreeSet<String>) -> clap::Command {
        let started = programs.iter().map(|name| {
            let program = clap::Command::new(name.clone())
                .about(format!(
                    "{name} with its own words, read by no shell: what the queue starts goes into it, a light command starts \
                     at once, and the rest is refused, or runs as typed where the program's row says so"
                ))
                .disable_help_flag(true)
                .disable_version_flag(true);
            ProgramArgs::augment_args(program)
        });
        Cli::command().subcommands(started)
    }

    /// Whether what the command prints is for its caller to act on, so that no turn ends with it: messages that it marks read,
    /// and the questions on a request.
    pub fn is_read_on(&self) -> bool {
        match &self.command {
            Area::Msg(MsgArgs::Msg(msg)) => {
                matches!(**msg, Msg::Inbox(_))
            }
            Area::Company(CompanyArgs::Pr(pr)) => matches!(pr, PrArgs::Link(_)),
            _ => false,
        }
    }

    /// Whether the command lasts as long as what it waits for, starts or serves, so that its time tells nothing of co.
    pub fn waits(&self) -> bool {
        if let Area::Msg(MsgArgs::Msg(msg)) = &self.command {
            return matches!(**msg, Msg::Wait(_));
        }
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
                        | RunCommand::Call(_)
                        | RunCommand::Again(_)
                        | RunCommand::Stop(_)
                )
                | Area::Callers(CallersArgs::Make(_))
                | Area::Server(ServerCommand::Run(_) | ServerCommand::Prepare(_))
                | Area::Start(_)
                | Area::Agent(_)
                | Area::Research(ResearchCommand::Run { .. })
                | Area::Watch(WatchArgs::Webhook)
        )
    }

    /// Runs the command: the exit code it ended with ([`NO`] where the answer is no), or 1 with `co: <why>` on
    /// standard error when co refused it.
    pub fn run(self) -> ExitCode {
        // It writes the settings: none are read before.
        if let Area::Init(args) = &self.command {
            return args.run();
        }
        // The fence around it keeps the settings closed.
        if let Area::FreeFunctions(args) = &self.command {
            let code = args.alone();
            Cli::tell_used();
            return code;
        }
        // What the daemon hands it is all that it reads.
        if let Area::KeptChecks(args) = &self.command {
            let code = args.alone();
            Cli::tell_used();
            return code;
        }
        if let Area::CarriedClippy = &self.command {
            let code = Carried::OURS.tell();
            Cli::tell_used();
            return code;
        }
        // It reads code by its own words alone, on a machine without a company too.
        if let Area::Callers(CallersArgs::Make(args)) = &self.command {
            let code = args.run();
            Cli::tell_used();
            return code;
        }
        // The machine that builds for others has no company.
        if let Area::Server(ServerCommand::Run(args)) = &self.command {
            let code = args.alone();
            Cli::tell_used();
            return code;
        }
        if let Area::Server(ServerCommand::Picked(args)) = &self.command {
            let code = args.alone();
            Cli::tell_used();
            return code;
        }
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
        // What the daemon tells its parts by: the first one given stays.
        System::tell_ended(Work::ended);
        let env = Env::current();
        let (is_last, is_read_on) = (self.last, self.is_read_on());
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
        if code != ExitCode::SUCCESS || is_read_on || ctx.company.leaves_more.get() {
            ctx.company.note_goes_on();
        } else if is_last {
            ctx.company.note_last_act();
        }
        Cli::tell_used();
        code
    }

    /// Logs what this process asked of the system.
    fn tell_used() {
        let used = Used::by_the_process();
        tracing::debug!(
            programs = used.programs,
            files = used.files,
            bytes = used.bytes,
            looks = used.looks,
            tallies = used.tallies,
            "what the command asked of the system"
        );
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
    /// Starts a program in this terminal as a member. What it and the programs below it run of `co`, they run as that
    /// member; the same name can be started again once it ended.
    #[command(name = "start")]
    Member(StartArgs),
    /// Approve a change where one member is the whole staff, as you, the owner: in a terminal of your own, for the one
    /// commit you name. With several members they review each other's changes.
    Yes(YesArgs),
    /// Starts Claude Code with the arguments given, signed in as every claude that co starts, by `[claude]` in
    /// `company.toml`. In the company's checkout or a worktree of it, it reads the user's settings and the main checkout's,
    /// as a member that co wakes does: not the folder's own settings, `CLAUDE.md`, skills and agents. Give `--settings` or
    /// `--setting-sources` to choose others.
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
    /// Makes a company of an empty folder below the home folder: its git repository, the sample's tables, its settings
    /// and a copy of this program.
    Init(InitArgs),
    /// Installs the co that main names as bin/co-current.
    Update(UpdateArgs),
    /// Bring a version of co live, or go back to the one before, as far as the approvals allow; run it again to go on.
    Version(VersionArgs),
    /// What is built and does not serve yet: switched off, on trial, or merged and waiting for a version; each with why and who
    /// turns it on.
    Unreleased(UnreleasedArgs),
    /// What the reviews of merged requests left: known issues, and what waits for a row.
    Findings(FindingsArgs),
    /// Switch the lock of macOS that members' commands start under on or off.
    Lock(LockArgs),
    /// Every command this binary serves, one a line, which `co update` asks a new binary for.
    #[command(hide = true)]
    Commands(CommandsArgs),
    /// The free functions of the Rust files on standard input, before and after a change, a line for each file: the daemon
    /// starts it, since a text that nests deep enough ends whoever parses it.
    #[command(hide = true)]
    FreeFunctions(FreeFunctionsArgs),
    /// What the checks that a repository keeps say of a change, by what standard input names, a line as each ends: the daemon
    /// starts it, since the facts of both ends take much memory.
    #[command(hide = true)]
    KeptChecks(KeptChecksArgs),
    /// The SHA-256 of the packed clippy that this program carries, by the bytes in it: a release compares it with the one that
    /// it built.
    #[command(hide = true)]
    CarriedClippy,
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
    /// Code by its name: a function, a type or a constant whole, with who calls it, its types and its tests.
    Code(CodeArgs),
    /// What must hold in the code, asked of each place by a program: a check on standard input, in a small language.
    Check(CheckArgs),
    /// What could go from this machine's disk because it can be built or fetched again: old build folders and caches.
    /// It deletes nothing without `--free`.
    Disk(DiskArgs),
    /// The virtual machine Docker runs in: whether it is on, and who holds it until when. It runs only while held.
    Docker(DockerArgs),
    /// Short sessions of the company's AWS accounts, cut to what `aws.toml` allows.
    Aws(AwsArgs),
    /// The machine's one queue of builds and tests.
    #[command(subcommand)]
    Run(RunCommand),
    /// The rented machine for builds and tests: set one up, or see what it lacks.
    #[command(subcommand)]
    Server(ServerCommand),
    /// A program with its own words, as [`Cli::of`] reads its name from the table of started programs.
    #[command(skip)]
    Start(StartCommand),
    /// One narrow job, read on standard input, handed to a small agent with only the tools it needs; prints only
    /// the agent's answer.
    Agent(AgentArgs),
    /// A research on which text makes an agent do better: its plan, its rounds
    /// of agents with a judge for each answer, and the table of what each text reached.
    #[command(subcommand)]
    Research(ResearchCommand),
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
            Area::Member(args) => args.queue(),
            Area::Yes(args) => args.queue(),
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
            // All run before any settings, store or queue are read.
            Area::Init(_)
            | Area::FreeFunctions(_)
            | Area::KeptChecks(_)
            | Area::CarriedClippy => QueueCheck::Read,
            Area::Update(args) => args.queue(),
            Area::Version(args) => args.queue(),
            Area::Unreleased(args) => args.queue(),
            Area::Findings(args) => args.queue(),
            Area::Lock(args) => args.queue(),
            Area::Aws(args) => args.queue(),
            Area::Commands(args) => args.queue(),
            Area::Settings(args) => args.queue(),
            Area::Staff(args) => args.queue(),
            Area::Roles(args) => args.queue(),
            Area::Knowledge(args) => args.queue(),
            Area::Usage(args) => args.queue(),
            Area::Prs(args) => args.queue(),
            Area::SelfMerge(args) => args.queue(),
            Area::Callers(args) => args.queue(),
            Area::Code(args) => args.queue(),
            Area::Check(args) => args.queue(),
            Area::Disk(args) => args.queue(),
            Area::Docker(args) => args.queue(),
            Area::Server(args) => args.queue(),
            Area::Run(args) => args.queue(),
            Area::Start(args) => args.queue(),
            Area::Agent(args) => args.queue(),
            Area::Research(args) => args.queue(),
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

    fn acts_on(&self) -> Option<ActOn> {
        match self {
            Area::Company(args) => args.acts_on(),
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
            Area::Member(args) => checked.hand(ctx, args),
            Area::Yes(args) => checked.hand(ctx, args),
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
            // `Cli::run` makes the company before anything is read.
            Area::Init(args) => Ok(args.run()),
            // `Cli::run` answers it before the settings are read.
            Area::FreeFunctions(args) => Ok(args.alone()),
            Area::KeptChecks(args) => Ok(args.alone()),
            Area::CarriedClippy => Ok(Carried::OURS.tell()),
            Area::Update(args) => checked.hand(ctx, args),
            Area::Version(args) => checked.hand(ctx, args),
            Area::Unreleased(args) => checked.hand(ctx, args),
            Area::Findings(args) => checked.hand(ctx, args),
            Area::Lock(args) => checked.hand(ctx, args),
            Area::Aws(args) => checked.hand(ctx, args),
            Area::Commands(args) => checked.hand(ctx, args),
            Area::Settings(args) => checked.hand(ctx, args),
            Area::Staff(args) => checked.hand(ctx, args),
            Area::Roles(args) => checked.hand(ctx, args),
            Area::Knowledge(args) => checked.hand(ctx, args),
            Area::Usage(args) => checked.hand(ctx, args),
            Area::Prs(args) => checked.hand(ctx, args),
            Area::SelfMerge(args) => checked.hand(ctx, args),
            Area::Callers(args) => checked.hand(ctx, args),
            Area::Code(args) => checked.hand(ctx, args),
            Area::Check(args) => checked.hand(ctx, args),
            Area::Disk(args) => checked.hand(ctx, args),
            Area::Docker(args) => checked.hand(ctx, args),
            Area::Server(args) => checked.hand(ctx, args),
            Area::Run(args) => checked.hand(ctx, args),
            Area::Start(args) => checked.hand(ctx, args),
            Area::Agent(args) => checked.hand(ctx, args),
            Area::Research(args) => checked.hand(ctx, args),
            Area::Memory(args) => checked.hand(ctx, args),
        }
    }
}
