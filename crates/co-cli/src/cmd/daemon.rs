//! `daemon`: the server that answers co's requests on the company store's socket, one handler per route.

pub mod hearing;
pub mod managers;
pub mod spent;
pub mod staffed;

use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use clap::Args;
use co_command::ghapp::{App, AppConfig, Asked};
use co_core::daemon::{Handler, Socket, StoreId, StoreKind};
use co_core::{
    At, Build, Clock, Command, CommandRunner, Config, Env, Home, LauncherRoots, Refusal, SessionRecords, StaffLimits,
    System, SystemClock, Unwound, WATCHER, Wakes,
};
use co_github::{Carry, Gh, Known, PrState};
use co_messages::answer::Served;
use co_messages::envelope::{
    EndedRoute, HeldRoute, InboxRoute, PostRoute, PromptRoute, ReadRoute, SendRoute, ShowRoute, StandsRoute,
    UnreadRoute, WaitRoute, WhoamiRoute,
};
use co_messages::members::{KeptStaff, Staff, Walk};
use co_messages::messages::mailroom::{History, Mailroom, Writer};
use co_messages::messages::room::Room;
use co_messages::msg::delivered::Deliveries;
use co_messages::msg::due::Ringing;
use co_messages::msg::held::HoldNotices;
use co_messages::msg::notices::{WakeNotices, WatcherSends};
use co_messages::msg::prompt::Prompting;
use co_messages::msg::reads::Reading;
use co_messages::msg::stands::Standing;
use co_messages::msg::wait::Wait;
use co_messages::msg::whoami::Whoami;
use co_messages::queue::{GateRoute, OpenRoute, QueueCheck, ResolveRoute};
use co_messages::send::Sending;
use co_messages::server::{Limits, Server};
use co_reader::{ReaderToml, ReportReader};
use co_review::company::{Company, CompanyError};
use co_review::decided::holding_counts;
use co_review::step::Seen;
use co_session::conversation::Reads;
use co_staff::harness::Launchers;
use co_staff::staff::Standings;
use co_staff::wake::COMPACT_WINDOW;
use co_store::board::Boards;
use co_store::publish::{LOG, Spawn};
use co_store::queue::Queues;
use co_store::roster::Session;
use co_store::store::{Store, Writers};
use co_store::task::Task;
use co_sys::ThisThread;
use co_usage::{Places, Tally};
use co_watch::alertwatch::{AlertSource, DailyLine, Kubectl, SiteAlerts};
use co_watch::approved::Approved;
use co_watch::checks::{Check, Checks};
use co_watch::diskspace::{DiskOf, DiskSpace};
use co_watch::drillwatch::DrillWatch;
use co_watch::duerows::DueRows;
use co_watch::duty::{Duties, Records, Running};
use co_watch::hook::{
    Arrivals, GitHubPorts, GitHubSettlements, Ledgers, Notices, Reports, Reviews, RoomNotices, TaskSettles, Unlinked,
    Wakeable,
};
use co_watch::notesources::NoteSources;
use co_watch::pace::{Budget, Pace};
use co_watch::power::{Pmset, Power};
use co_watch::prs::Prs;
use co_watch::reminders::DueReminders;
use co_watch::ring::RingState;
use co_watch::runwatch::{Runs, Watched};
use co_watch::safeguards::Safeguards;
use co_watch::storelink::StoreLink;
use co_watch::weekly::WeeklyRuns;

use super::msg::ring::Machine;
use hearing::StoreHearing;
use managers::Managers;
use spent::TallySpending;
use staffed::StoreStaffed;

use crate::{Checked, Command as CliCommand, Context};

/// The store's message log, which the daemon's log starts from.
const MESSAGES: &str = "messages";
/// What the stop judgements read of the transcripts, in the daemon's state folder, saved as it ends.
const READS: &str = "transcript-reads";
/// The clusters and alerts the site alerts and the daily line read, in the main checkout.
const ALERTS: &str = "build/alerts.toml";
/// The company's own checks, in the main checkout.
const CHECKS: &str = "build/checks.toml";
/// Where the weekly budget's use is read, in the main checkout.
const BUDGET: &str = "build/budget.toml";
/// The workflows whose failed and recovered runs the run watch tells, in the main checkout.
const RUNS: &str = "build/runs.toml";
/// The settings folder of the main checkout, whose roles name their weekly runs.
const BUILD: &str = "build";
/// How long the read of the tasks branch's commit may take.
const GIT: Duration = Duration::from_secs(30);

/// The tasks in the store, where the watcher records a linked PR's state on GitHub and takes the steps it decides,
/// as co-watch.
struct StoreSettles {
    config: Config,
    build: Build,
    store: Arc<Store>,
}

impl TaskSettles for StoreSettles {
    fn settled(&self, task: &Task, states: &[(&str, PrState)]) -> Result<(), Refusal> {
        let company = Company {
            config: &self.config,
            build: &self.build,
            store: self.store.as_ref(),
            session: Session {
                id: WATCHER.to_owned(),
                claude: None,
            },
            carry: Box::new(None::<Carry<'_>>),
        };
        company.advance(&task.id, &Seen::reported(task, states.iter().copied()))?;
        Ok(())
    }
}

/// `co daemon`: serves co's requests on the company store's socket until stopped.
#[derive(Debug, Args)]
pub struct DaemonArgs {
    /// The store to serve, such as a copy for a test; the company's `.tasks` by default.
    #[arg(long)]
    tasks: Option<PathBuf>,
}

impl CliCommand for DaemonArgs {
    /// The daemon serves the queue, so it never waits on one.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs the daemon; it returns when its socket fails or its log does not open, or on SIGTERM or SIGHUP with the
    /// signal's exit status.
    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let unwound = Unwound::hold().map_err(|e| Refusal::new(format!("co daemon: the signals: {e}")))?;
        let started = Daemon::of(ctx.company.build(), self.tasks)?.start()?;
        tracing::info!("co daemon: serving on {}", started.socket.display());
        started.serve(&unwound)?;
        Ok(unwound
            .exit_code()
            .and_then(|code| u8::try_from(code).ok())
            .map_or(ExitCode::SUCCESS, ExitCode::from))
    }
}

/// The GitHub App whose events the webhook listener hands on, asked at the daemon's start for those whose delivery
/// failed since the last ask.
struct Missed {
    app: App,
    asked: Asked,
    /// Each event the listener hands on, at which a failed ask runs again.
    arrived: Receiver<()>,
}

/// A daemon that holds its mailroom's writer lock and its socket bound, until it is dropped; it opens its log once it
/// serves.
pub struct Started {
    server: Arc<Server>,
    /// The room every answer reads, which the log opens into.
    room: Arc<Room>,
    log: Log,
    listener: UnixListener,
    socket: PathBuf,
    writer: Writer,
    /// The watcher's timed duties, the company's daemon's alone.
    duties: Option<Running>,
    /// The judgements of members' stops, whose transcript reads it saves to `reads` as it ends.
    hearing: Arc<StoreHearing>,
    reads: PathBuf,
    /// The tokens each task used, whose first pass reads every member's logs once it serves.
    tally: Arc<Tally>,
    /// GitHub's events whose delivery failed, asked for once the log is open; the company's daemon's alone.
    missed: Option<Missed>,
}

impl Started {
    /// Serves the socket, opening the log into the room beside it, holding the writer lock throughout, until the socket
    /// fails, the log does not open, or `unwound` hears a signal; the daemon's process ends with the first, once it
    /// saved its transcript reads.
    pub fn serve(self, unwound: &Unwound) -> Result<(), Refusal> {
        let Started {
            server,
            room,
            log,
            listener,
            socket,
            writer,
            duties,
            hearing,
            reads,
            tally,
            missed,
        } = self;
        let (ended, end) = mpsc::channel();
        let unopened = ended.clone();
        let signalled = ended.clone();
        let waiting = unwound.notify(move |_| drop(signalled.send(Ok(()))));
        thread::Builder::new()
            .name("co log".to_owned())
            .spawn(move || {
                let opened: Result<(), Refusal> = panic::catch_unwind(AssertUnwindSafe(move || {
                    let opening = Instant::now();
                    room.open(log.open()?);
                    tracing::debug!("co daemon: the mailroom opened in {} ms", opening.elapsed().as_millis());
                    if let Some(missed) = missed {
                        missed.app.bring(&missed.asked, &missed.arrived);
                    }
                    Ok(())
                }))
                .unwrap_or_else(|_| Err(Refusal::new("co daemon: the log's open panicked")));
                if let Err(e) = opened {
                    // The daemon ends at a log that does not open; once it ended, there is no one left to tell.
                    let _ = unopened.send(Err(e));
                }
            })
            .map_err(|e| Refusal::new(format!("co daemon: the log's thread: {e}")))?;
        thread::Builder::new()
            .name("co usage".to_owned())
            .spawn(move || {
                if let Err(e) = ThisThread::background() {
                    tracing::warn!("co daemon: the usage tally reads at the daemon's own priority: {e}");
                }
                if panic::catch_unwind(AssertUnwindSafe(|| tally.first_pass())).is_err() {
                    tracing::error!("co daemon: the usage tally's first pass panicked; answers count what it read");
                }
            })
            .map_err(|e| Refusal::new(format!("co daemon: the usage tally's thread: {e}")))?;
        thread::Builder::new()
            .name("co server".to_owned())
            .spawn(move || {
                let served = panic::catch_unwind(AssertUnwindSafe(|| server.serve(&listener)))
                    .unwrap_or_else(|_| Err(io::Error::other("it panicked")))
                    .map_err(|e| Refusal::new(format!("co daemon: {}: {e}", socket.display())));
                let _ = ended.send(served);
            })
            .map_err(|e| Refusal::new(format!("co daemon: the server's thread: {e}")))?;
        let served = end
            .recv()
            .unwrap_or_else(|_| Err(Refusal::new("co daemon: the server and the log's open ended unheard")));
        drop(waiting);
        if let Err(e) = hearing.save(&reads) {
            tracing::warn!(
                "co daemon: {}: {e}; the next daemon reads each transcript from its start",
                reads.display()
            );
        }
        drop(duties);
        drop(writer);
        served
    }
}

/// A store and the folders its daemon keeps for it. Its state, its socket, and the session records and transcripts it
/// knows its callers by, are all under the home [`StoreKind::home`] names for the store, where every client looks.
pub struct Daemon {
    /// Where it keeps its state and reads what Claude Code records of each session.
    home: Home,
    /// Where it binds its socket.
    socket: PathBuf,
    /// The settings of its company.
    build: Build,
    config: Config,
    store: Arc<Store>,
    id: StoreId,
    /// The main checkout, whose `gh` the daemon reads GitHub through.
    main: PathBuf,
    /// Whether it serves the company's own store, not a copy for a test: only then does it run the watcher's duties.
    company: bool,
}

impl Daemon {
    /// The store in `tasks`, the top of a tasks branch's work tree such as a copy for a test, else the company's,
    /// from the main checkout `build` lies in.
    pub fn of(build: &Build, tasks: Option<PathBuf>) -> Result<Daemon, Refusal> {
        let home = Home::of_env().map_err(|e| Refusal::new(format!("co daemon: no home: {e}")))?;
        Daemon::at(build, home, tasks)
    }

    /// [`Daemon::of`] started with `HOME` at `home`, under which a copy's daemon keeps all it keeps.
    pub fn at(build: &Build, home: Home, tasks: Option<PathBuf>) -> Result<Daemon, Refusal> {
        if tasks.is_none() {
            crate::Company::serves_one()?;
        }
        Daemon::over(build, home, tasks)
    }

    /// [`Daemon::at`] without asking whether this binary may open a company's own store.
    pub fn over(build: &Build, home: Home, tasks: Option<PathBuf>) -> Result<Daemon, Refusal> {
        let company = tasks.is_none();
        let kind = match company {
            true => StoreKind::Company,
            false => StoreKind::Copy(&home),
        };
        let home = kind
            .home()
            .map_err(|e| Refusal::new(format!("co daemon: no home: {e}")))?;
        let config = Config::load(build).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let main = build
            .main_checkout(&System::default())
            .map_err(|e| Refusal::new(format!("co daemon: no main checkout: {e}")))?;
        let store = match tasks {
            Some(tasks) => Store::branch(tasks, Writers::Any, System::default()),
            None => Store::company(&main, &config.approvals, System::default()),
        };
        let id = StoreId::of(store.root()).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let socket = Socket::of(&id, kind)
            .map_err(|e| Refusal::new(format!("co daemon: {e}")))?
            .path()
            .to_owned();
        let store = Arc::new(if company {
            let program =
                env::current_exe().map_err(|e| Refusal::new(format!("co daemon: this binary's path: {e}")))?;
            store.publishing(Spawn::new(program, home.state_dir(&id).join(LOG)))
        } else {
            store
        });
        Ok(Daemon {
            home,
            socket,
            build: build.clone(),
            config,
            store,
            id,
            main,
            company,
        })
    }

    /// Takes the mailroom's writer lock, then binds the socket; [`Started::serve`] opens or starts the log. A second
    /// daemon of the store is refused before it touches either, so it can neither cut the running daemon's log nor
    /// replace its socket.
    pub fn start(&self) -> Result<Started, Refusal> {
        let began = Instant::now();
        let writer = Writer::hold(&self.folder()).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let room = Arc::new(Room::opening());
        let tally = Arc::new(Tally::new(Places::of(
            &self.home,
            &self.main,
            self.folder(),
            &self.home.state_dir(&self.id),
        )));
        let kept = Arc::new(KeptStaff::of(self.store.clone()));
        let (arriving, arrived) = mpsc::sync_channel(1);
        let (server, hearing) = self.server(&room, &tally, &kept, arriving)?;
        let duties = self.duties(&room, kept, &tally)?;
        let listener = self.listener()?;
        tracing::debug!("co daemon: bound {} ms after its start", began.elapsed().as_millis());
        Ok(Started {
            server: Arc::new(server),
            room,
            log: Log {
                folder: self.folder(),
                store: Arc::clone(&self.store),
            },
            listener,
            socket: self.socket(),
            writer,
            duties,
            hearing,
            reads: self.reads(),
            tally,
            missed: self.missed(arrived),
        })
    }

    /// The socket it serves.
    pub fn socket(&self) -> PathBuf {
        self.socket.clone()
    }

    /// The daemon's mailroom folder.
    pub fn folder(&self) -> PathBuf {
        self.home.state_dir(&self.id).join(MESSAGES)
    }

    /// The file the daemon saves its transcript reads to as it ends, and reads them back from as it starts.
    pub fn reads(&self) -> PathBuf {
        self.home.state_dir(&self.id).join(READS)
    }

    /// The transcript reads an earlier daemon saved; none, with a warning naming the file, when they do not read.
    fn saved_reads(&self) -> Reads {
        let file = self.reads();
        Reads::saved(&file).unwrap_or_else(|e| {
            tracing::warn!(
                "co daemon: {}: {e}; each transcript is read from its start",
                file.display()
            );
            Reads::default()
        })
    }

    /// Every route's handler over one room, and the judgements of members' stops among them.
    fn server(
        &self,
        room: &Arc<Room>,
        tally: &Arc<Tally>,
        kept: &Arc<KeptStaff>,
        arrived: SyncSender<()>,
    ) -> Result<(Server, Arc<StoreHearing>), Refusal> {
        let clock = Arc::new(SystemClock);
        let github = self.github();
        let kept = Arc::clone(kept);
        let notices = self.notices(room, Arc::clone(&kept), Arc::clone(&github), clock.clone())?;
        let prs = Arc::new(Prs::of(Arc::clone(&kept), Arc::clone(&github), clock.clone()));
        let staff: Arc<dyn Staff> = kept.clone();
        let callers = SessionRecords(self.home.claude_sessions())
            .with_launchers(LauncherRoots::of(&self.home, Arc::new(System::default())));
        let identify = Arc::new(Walk::of(callers, Arc::clone(&staff), clock.clone()));
        let deliveries = Arc::new(Deliveries::open(
            self.home.state_dir(&self.id).join(Deliveries::FILE),
            self.home.claude_sessions().with_file_name("projects"),
        ));
        let reading = Reading {
            room: Arc::clone(room),
            staff: Arc::clone(&staff),
            owing: kept.clone(),
            deliveries: Arc::clone(&deliveries),
            clock: clock.clone(),
        };
        let ringing = Ringing {
            room: Arc::clone(room),
            staff: Arc::clone(&staff),
            clock: clock.clone(),
        };
        let wake_notices = WakeNotices {
            room: Arc::clone(room),
            staff: Arc::clone(&staff),
            clock: clock.clone(),
            compact: COMPACT_WINDOW,
            store: self.store.clone(),
            publish_log: self.home.state_dir(&self.id).join(LOG),
            told: Arc::default(),
        };
        let hearing = Arc::new(StoreHearing::of(&self.home, kept, clock.clone()).keeping(self.saved_reads()));
        let wait = Wait::new(
            Arc::clone(room),
            hearing.clone(),
            Arc::clone(&deliveries),
            clock.clone(),
        );
        let prompting = Prompting {
            room: Arc::clone(room),
            staff: Arc::clone(&staff),
            hearing: hearing.clone(),
            deliveries,
            clock: clock.clone(),
        };
        let standing = Standing {
            store: self.store.clone(),
            stops: hearing.clone(),
        };
        let held = HoldNotices {
            room: Arc::clone(room),
            staff: Arc::clone(&staff),
            store: self.store.clone(),
            present: hearing.clone(),
            clock: clock.clone(),
            turn: Mutex::new(()),
        };
        let limits = Arc::new(self.limits()?);
        let build = self.build.clone();
        let boards = Boards {
            store: self.store.clone(),
            github: github.clone(),
            publish_log: self.home.state_dir(&self.id).join(LOG),
            limits: StaffLimits::clone(&limits),
            decisions: Box::new(move |store| {
                let counts = build.projects().map_err(CompanyError::from);
                let counts = counts.and_then(|projects| holding_counts(store, &projects));
                counts.unwrap_or_else(|error| {
                    tracing::warn!(%error, "co daemon: the board shows no count of decisions");
                    BTreeMap::new()
                })
            }),
        };
        let queues = Queues {
            store: self.store.clone(),
            github: github.clone(),
            known: Known::home(&self.home),
            limits: StaffLimits::clone(&limits),
        };
        let standings = self.standings(room, StaffLimits::clone(&limits));
        let sending = Sending {
            room: Arc::clone(room),
            staff,
            secrets: Arc::new(self.config.approvals.clone()),
            settlements: Arc::new(GitHubSettlements(github)),
            hearing: hearing.clone(),
            clock,
            limits,
        };
        let managers = Managers::of(&sending, &self.home, &self.home.state_dir(&self.id));
        let handlers: [Arc<dyn Handler>; 24] = [
            Arc::new(Served::<WhoamiRoute, _>::of(Whoami, identify.clone())),
            Arc::new(Served::<WaitRoute, _>::of(wait, identify.clone())),
            Arc::new(Served::<PromptRoute, _>::of(prompting.clone(), identify.clone())),
            Arc::new(Served::<PostRoute, _>::of(prompting, identify.clone())),
            Arc::new(Served::<StandsRoute, _>::of(standing, identify.clone())),
            Arc::new(Served::<HeldRoute, _>::of(held, identify.clone())),
            Arc::new(Served::<SendRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<ResolveRoute, _>::of(sending.clone(), identify.clone())),
            Arc::new(Served::<GateRoute, _>::of(sending, identify.clone())),
            Arc::new(Served::<InboxRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<ShowRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<ReadRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<UnreadRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<EndedRoute, _>::of(reading.clone(), identify.clone())),
            Arc::new(Served::<OpenRoute, _>::of(reading, identify)),
            Arc::new(ringing),
            Arc::new(Arrivals {
                route: notices,
                prs: prs.clone(),
                arrived,
            }),
            prs,
            Arc::new(wake_notices),
            Arc::new(boards),
            Arc::new(queues),
            Arc::new(standings),
            Arc::new(managers),
            tally.clone(),
        ];
        let server = Server::of(handlers, Limits::DAEMON).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        Ok((server, hearing))
    }

    /// The `watch.github` route: GitHub's events the webhook listener hands on, told as the watcher's notices in
    /// `room` after a read of GitHub through `gh`, and each linked PR's merge, close or reopening recorded in its tasks.
    /// It reads the tasks and the roster through `staff`, the copy every other route reads.
    fn notices(
        &self,
        room: &Arc<Room>,
        staff: Arc<KeptStaff>,
        github: Arc<Gh>,
        clock: Arc<SystemClock>,
    ) -> Result<Notices, Refusal> {
        let reach = Arc::new(Wakeable {
            processes: Arc::new(Machine::of(self.home.clone(), Arc::clone(&staff), clock.clone())),
            ringer: RingState::file(&self.home),
        });
        let unlinked = Unlinked {
            reviews: self.reviews(),
            reports: self.reports(room, clock.clone())?,
        };
        let notify = Arc::new(RoomNotices {
            room: Arc::clone(room),
            clock,
        });
        let records = Arc::new(StoreSettles {
            config: self.config.clone(),
            build: self.build.clone(),
            store: Arc::clone(&self.store),
        });
        let ports = GitHubPorts {
            staff,
            limits: self.limits()?,
            github,
            ledgers: Ledgers {
                notices: notify.clone(),
                settles: notify,
                records,
            },
            unlinked,
            reach,
        };
        Notices::start(ports, &self.home)
            .map_err(|e| Refusal::new(format!("co daemon: the watch.github worker did not start: {e}")))
    }

    /// The task that reviews the PRs requesting the owner's review, over the accounts the App is installed on, for the
    /// company's daemon alone: a test's copy of a store must search no account. None where `reviews.toml` names no
    /// task; where it or `app.toml` does not read, the log says why.
    fn reviews(&self) -> Option<Reviews> {
        if !self.company {
            return None;
        }
        let task = self
            .build
            .review_task()
            .inspect_err(|error| tracing::error!(%error, "co daemon: no review request is told"))
            .ok()??;
        let app = AppConfig::load(&self.build)
            .inspect_err(|error| tracing::error!(%error, "co daemon: no review request is told"))
            .ok()?;
        Some(Reviews {
            task,
            owners: app.installations.into_keys().collect(),
        })
    }

    /// The issues `issues.toml` has somebody told of, for the company's daemon alone: a test's copy of a store must
    /// tell nobody. None where the file does not read; the log says why.
    fn reports(&self, room: &Arc<Room>, clock: Arc<SystemClock>) -> Result<Option<Reports>, Refusal> {
        if !self.company {
            return Ok(None);
        }
        let rows = self
            .build
            .issue_watch()
            .inspect_err(|error| tracing::error!(%error, "co daemon: no watched issue is told"));
        let Ok(rows) = rows else {
            return Ok(None);
        };
        let sends = Arc::new(self.sends(room, clock.clone())?);
        let config = ReaderToml::of(&self.build)
            .inspect_err(|error| tracing::error!(%error, "co daemon: no watched issue is told"));
        let Ok(config) = config else {
            return Ok(None);
        };
        let reader = ReportReader {
            runner: Arc::new(System::default()),
            program: self.home.claude(),
            model: config.model,
            env: Env::current(),
            folder: PathBuf::from("/"),
        };
        Ok(Some(Reports {
            rows,
            reader,
            sends,
            clock,
        }))
    }

    /// The watcher's own messages to an address, logged in `room`.
    fn sends(&self, room: &Arc<Room>, clock: Arc<SystemClock>) -> Result<WatcherSends, Refusal> {
        Ok(WatcherSends {
            room: Arc::clone(room),
            staff: self.store.clone(),
            clock,
            limits: Arc::new(self.limits()?),
        })
    }

    /// What the members never take, as this co carries it.
    fn limits(&self) -> Result<StaffLimits, Refusal> {
        self.build.limits().map_err(|e| Refusal::new(format!("co daemon: {e}")))
    }

    /// The standing members with their state, their unread messages counted in `room`.
    fn standings(&self, room: &Arc<Room>, limits: StaffLimits) -> Standings {
        Standings {
            store: self.store.clone(),
            room: Arc::clone(room),
            records: SessionRecords(self.home.claude_sessions()),
            wakes: Wakes(self.home.watcher().join("wakes")),
            launchers: Launchers::of(&self.home),
            limits,
        }
    }

    /// The App `app.toml` names, for the company's daemon alone: only its listener takes GitHub's events. None, and an
    /// error in the log, where the App's config does not load.
    fn missed(&self, arrived: Receiver<()>) -> Option<Missed> {
        if !self.company {
            return None;
        }
        let config = AppConfig::load(&self.build)
            .inspect_err(|error| tracing::error!(%error, "co daemon: no failed delivery is asked for again"))
            .ok()?;
        Some(Missed {
            app: App::new(config),
            asked: Asked::of(&self.home.state_dir(&self.id)),
            arrived,
        })
    }

    /// The watcher's timed duties over `room`, each on its thread, for the company's daemon alone: a test's copy of a
    /// store must reach no cluster. A message waits for the room's log to open. A duty whose settings do not read does
    /// not start, and the log says why. The safeguard stops, the due rows, the weekly runs and the approved PRs read
    /// the members and their plans through `kept`, the store's one fold.
    fn duties(&self, room: &Arc<Room>, kept: Arc<KeptStaff>, tally: &Arc<Tally>) -> Result<Option<Running>, Refusal> {
        if !self.company {
            return Ok(None);
        }
        let runner: Arc<dyn CommandRunner + Send + Sync> = Arc::new(System::default());
        let clock = Arc::new(SystemClock);
        let duties = Arc::new(Duties {
            store: self.store.clone(),
            sends: self.sends(room, clock.clone())?,
            records: Records::of(&self.home, &self.id),
            clock,
        });
        let mut running = Running::default();
        let started = |e: io::Error| Refusal::new(format!("co daemon: a duty's thread: {e}"));
        match AlertSource::load(&self.main.join(ALERTS)) {
            Ok(source) => {
                let (source, kube) = (Arc::new(source), Kubectl { runner });
                let alerts = SiteAlerts {
                    source: Arc::clone(&source),
                    kube: kube.clone(),
                };
                running.start(&duties, alerts).map_err(started)?;
                running.start(&duties, DailyLine { source, kube }).map_err(started)?;
            }
            Err(error) => tracing::error!(%error, "co daemon: the site alerts and the daily line do not run"),
        }
        match Watched::load(&self.main.join(RUNS)) {
            Ok(rows) => running
                .start(&duties, Runs::new(rows, self.github()))
                .map_err(started)?,
            Err(error) => tracing::error!(%error, "co daemon: the run watch does not run"),
        }
        match WeeklyRuns::of(&Build::at(self.main.join(BUILD)), Arc::clone(&kept)) {
            Ok(weekly) => running.start(&duties, weekly).map_err(started)?,
            Err(error) => tracing::error!(%error, "co daemon: the weekly runs are not told"),
        }
        match Check::load(&self.main.join(CHECKS)) {
            Ok(checks) => {
                let checks = Checks::new(checks, self.main.clone(), System::default(), Env::current());
                running.start(&duties, checks).map_err(started)?;
            }
            Err(error) => tracing::error!(%error, "co daemon: the company's own checks do not run"),
        }
        match Budget::load(&self.main.join(BUDGET)) {
            Ok(Budget { accounts: Some(file) }) => {
                let limits = self.limits()?;
                let spending = TallySpending {
                    tally: Arc::clone(tally),
                    standings: self.standings(room, limits.clone()),
                    limits,
                };
                let file = self.home.path().join(file);
                running.start(&duties, Pace { file, spending }).map_err(started)?;
            }
            Ok(Budget { accounts: None }) => {}
            Err(error) => tracing::error!(%error, "co daemon: the weekly budget's pace is not told"),
        }
        let staff = StoreStaffed::of(&self.home, Arc::clone(&kept), self.store.clone());
        running.start(&duties, Safeguards { staff }).map_err(started)?;
        let store = self.store.clone();
        running
            .start(&duties, StoreLink { store: store.clone() })
            .map_err(started)?;
        let approved = Approved {
            staff: Arc::clone(&kept),
            merge: self.config.approvals.merge.clone(),
            github: self.github(),
            known: Known::home(&self.home),
        };
        running.start(&duties, approved).map_err(started)?;
        running.start(&duties, DrillWatch::of(&self.home)).map_err(started)?;
        running
            .start(&duties, DueReminders { store: store.clone() })
            .map_err(started)?;
        running
            .start(
                &duties,
                NoteSources {
                    store: store.clone(),
                    github: self.github(),
                    approvals: self.config.approvals.clone(),
                },
            )
            .map_err(started)?;
        running
            .start(&duties, DueRows { staff: kept, store })
            .map_err(started)?;
        let work = self.home.work();
        let disk = DiskOf(work.clone());
        running.start(&duties, DiskSpace { disk, work }).map_err(started)?;
        if cfg!(target_os = "macos") {
            let supply = Pmset {
                runner: System::default(),
            };
            running.start(&duties, Power { supply }).map_err(started)?;
        }
        Ok(Some(running))
    }

    /// GitHub through the main checkout's real `gh` and `git`, past the shims.
    fn github(&self) -> Arc<Gh> {
        let real = Env::current().real();
        let tool = |name: &str| real.which_real(name, &self.main).unwrap_or_else(|| PathBuf::from(name));
        Arc::new(Gh::new(tool("gh"), tool("git")))
    }

    /// The tasks branch's commit the store's work tree is at. A store that is not the top of its own work tree, such
    /// as a folder inside another repository, is refused: its commit would be that repository's.
    pub fn commit(&self) -> Result<String, Refusal> {
        Log::commit(&self.store)
    }

    /// The socket, bound in a folder only this user reads under a name of this process's, then renamed over the
    /// socket's name: a client the folder's change wakes finds it listening, never bound and not yet listening. A file
    /// a stopped daemon left is replaced; one a live daemon answers on refuses this one.
    fn listener(&self) -> Result<UnixListener, Refusal> {
        let socket = self.socket();
        let refused = |e: io::Error| Refusal::new(format!("co daemon: {}: {e}", socket.display()));
        if let Some(folder) = socket.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)
                .map_err(refused)?;
        }
        if UnixStream::connect(&socket).is_ok() {
            return Err(Refusal::new(format!(
                "co daemon: another daemon answers on {}",
                socket.display()
            )));
        }
        let staged = socket.with_extension(format!("sock.{}", process::id()));
        match fs::remove_file(&staged) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(refused(e)),
            _ => {}
        }
        let listener = UnixListener::bind(&staged).map_err(refused)?;
        if let Err(e) = fs::rename(&staged, &socket) {
            if let Err(left) = fs::remove_file(&staged) {
                tracing::warn!(path = %staged.display(), error = %left, "co daemon: the staged socket stays");
            }
            return Err(refused(e));
        }
        Ok(listener)
    }
}

/// The daemon's message log, in its mailroom folder, and the store whose message log it starts from.
struct Log {
    folder: PathBuf,
    store: Arc<Store>,
}

impl Log {
    /// The log: opened where a start finished, else started from the store's message log as the tasks branch's
    /// commit holds it.
    fn open(&self) -> Result<Mailroom, Refusal> {
        let folder = &self.folder;
        let unread = |e: &dyn fmt::Display| Refusal::new(format!("co daemon: {}: {e}", folder.display()));
        if Mailroom::started(folder) {
            return Mailroom::open(folder).map_err(|e| unread(&e));
        }
        let tasks = Log::commit(&self.store)?;
        let log = self.store.read_log_at(MESSAGES, &tasks);
        let history = History {
            log: log.map_err(|e| unread(&e))?.into_bytes(),
            tasks,
        };
        let at: At = SystemClock.now().into();
        Mailroom::start(folder, &history, at).map_err(|e| unread(&e))
    }

    /// The tasks branch's commit `store`'s work tree is at; refused for a store that is not the top of its own work
    /// tree.
    fn commit(store: &Store) -> Result<String, Refusal> {
        let root = store.root();
        let refused = |e: &dyn fmt::Display| Refusal::new(format!("co daemon: the tasks branch's commit: {e}"));
        let argv = ["git", "rev-parse", "--show-toplevel", "HEAD"].map(String::from);
        let command = Command::new(argv, GIT).cwd(root).env(Env::current().real().for_repo());
        let done = System::default()
            .run(&command)
            .and_then(|done| done.checked())
            .map_err(|e| refused(&e))?;
        let out = String::from_utf8_lossy(&done.stdout);
        let mut lines = out.lines();
        let (Some(top), Some(head)) = (lines.next(), lines.next()) else {
            return Err(refused(&"git named no work tree and commit"));
        };
        let real = fs::canonicalize(root).map_err(|e| refused(&e))?;
        if Path::new(top) != real {
            return Err(Refusal::new(format!(
                "co daemon: {} is no work tree's top: its work tree is {top}",
                root.display()
            )));
        }
        Ok(head.to_owned())
    }
}
