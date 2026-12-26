//! `daemon`: the server that answers co's requests on the company store's socket, one handler per route.

pub mod closedplaces;
pub mod deciding;
pub mod fresh;
mod givesback;
pub mod hearing;
pub mod locked;
pub mod managers;
pub mod moving;
mod needing;
pub mod news;
pub mod now;
mod open_files;
pub mod own_runs;
pub mod parts;
pub mod pieces;
pub mod present;
pub mod pressing;
pub mod rests;
pub mod routes;
pub mod serves;
pub mod spent;
pub mod staffed;
pub mod states;
pub mod train;
pub mod untaken;

use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::net::UnixListener;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use clap::Args;
use co_command::ghapp::{App, AppConfig, Asked, Signals, Waits};
use co_core::company::{LAUNCHD_PREFIX, PROGRAM_REPOSITORY, REPOSITORY};
use co_core::daemon::{Handler, Socket, StoreId, StoreKind};
use co_core::{
    At, Build, Clock, Command, CommandRunner, Config, Env, Home, PrState, PullRequestRef, Refusal, SessionRecords,
    SettingsReader, StaffLimits, System, SystemClock, WATCHER, Wakes,
};
use co_github::{Carry, Gh, KeptCarry, Known, Mirrors, SecondLook};
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::{History, Mailroom, Writer};
use co_messages::messages::room::Room;
use co_messages::msg::begun::Begun;
use co_messages::msg::notices::WatcherSends;
use co_messages::msg::question::Questioning;
use co_messages::queue::QueueCheck;
use co_messages::send::Sending;
use co_messages::server::{Limits, Server};
use co_messages::underway::Underway;
use co_messages::word::Words;
use co_reader::{DayReader, ReportReader};
use co_review::company::Company;
use co_review::holds::Untold;
use co_review::step::Seen;
use co_run::Runs as Queue;
use co_session::conversation::Reads;
use co_shown::PageFile;
use co_slack::Doorkeeper;
use co_staff::harness::Launchers;
use co_staff::staff::Standings;
use co_store::called;
use co_store::publish::{LOG, Spawn};
use co_store::roster::Session;
use co_store::store::{ReadStore, Store, Writers};
use co_store::task::Task;
use co_sys::ThisThread;
use co_usage::{Places, Tally};
use co_watch::alertwatch::{DailyLine, Kubectl, SiteAlerts};
use co_watch::approved::Approved;
use co_watch::authorless::Authorless;
use co_watch::calls::{self, CallBoard, CallNews, Calls};
use co_watch::checks::{Checks, OwnChecks, OwnCosts, TestsOf};
use co_watch::conflicts::{ConflictNews, Conflicts, ConflictsHeard};
use co_watch::dayreader::ReadDays;
use co_watch::deploys::{DeployRow, Deploys, Heard, RunNews};
use co_watch::diskspace::{DiskOf, DiskSpace};
use co_watch::dockerkeep::{self, DockerHeard, DockerKeep, Keeping};
use co_watch::drillwatch::DrillWatch;
use co_watch::duty::{Duties, Records, Running};
use co_watch::gripes::TopGripes;
use co_watch::headchecks::HeadChecks;
use co_watch::hook::{
    GitHubPorts, Ledgers, Notices, Reports, Reviews, RoomNotices, TaskSettles, Unlinked, Wakeable, WorkerReads,
};
use co_watch::lastmerge::LastMerge;
use co_watch::leadlast::{LeadLast, Looked};
use co_watch::leadless::Leadless;
use co_watch::leftrows::LeftRows;
use co_watch::moves::{Moves, Sources};
use co_watch::notesources::NoteSources;
use co_watch::offers::{OfferNews, Offers};
use co_watch::overtime::Overtime;
use co_watch::pace::{Budget, Pace};
use co_watch::passedkeys::PassedKeys;
use co_watch::power::{Pmset, Power};
use co_watch::published::Releases;
use co_watch::quiet::SlowBuilds;
use co_watch::recalls::Pushes;
use co_watch::reminders::DueReminders;
use co_watch::resolved::Resolved;
use co_watch::ring::RingState;
use co_watch::rowfree::Rowfree;
use co_watch::runends::RunEnds;
use co_watch::runsover::RunsOver;
use co_watch::runwatch::Runs;
use co_watch::safeguards::Safeguards;
use co_watch::selfmerge::Unmerged;
use co_watch::stillneeded::StillNeeded;
use co_watch::storelink::StoreLink;
use co_watch::stuck::Stuck;
use co_watch::toolless::{Read, Toolless};
use co_watch::train::{Train, TrainBell, TrainNews};
use co_watch::unbegun::{Clocks, Unbegun};
use co_watch::unjudged::Unjudged;
use co_watch::unnamed::{LostEntries, StoreScreens};
use co_watch::weekly::WeeklyRuns;

use self::untaken::LeftFree;
use super::listening::Listening;
use super::msg::ring::Machine;
use super::offer::LiveOffers;
use super::slack::handed::HandedFile;
use super::slack::members::Members;
use super::slack::merged::{Merged, RULES, SETTINGS, TellsRules, TellsSettings};
use super::slack::released::ReleasedTasks;
use super::slack::shelf::{ShelfSources, TellsShelf};
use super::slack::tasks::{CancelsTasks, ChatTasks, TakesTasks, TellsNews};
use closedplaces::ClosedPlaces;
use hearing::StoreHearing;
use locked::LockedSessions;
use needing::Needing;
use now::Now;
use open_files::OpenFiles;
use parts::Parts;
use present::{AtLimits, Present};
use pressing::Tended;
use routes::{Followed, Routes};
use serves::{Rehearsal, Serves};
use spent::TallySpending;
use staffed::{StoreStaffed, WakeGiven};

use crate::cmd::doers::FetchesAs as _;
use crate::cmd::hook::repaired::ShellToml;
use crate::cmd::msg::Print;
use crate::cmd::settings::Setting;
use crate::cmd::update::Job;
use crate::cmd::update::duties::OldRehearsals;
use crate::provenance::Provenance;
use crate::unwound::Unwound;
use crate::{Checked, Command as CliCommand, Context};

/// The store's message log, which the daemon's log starts from.
const MESSAGES: &str = "messages";
/// What the stop judgements read of the transcripts, in the daemon's state folder, saved as it ends.
const READS: &str = "transcript-reads";
/// The folder of the repositories' copies in the daemon's state.
pub const MIRRORS: &str = "mirrors";
/// The file of GitHub's news that is taken and not told, in the daemon's state.
const UNTOLD: &str = "github-untold.json";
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
    room: Arc<Room>,
}

impl TaskSettles for StoreSettles {
    fn settled(&self, task: &Task, states: &[(&PullRequestRef, PrState)]) -> Result<(), Refusal> {
        let company = Company {
            config: &self.config,
            build: &self.build,
            store: self.store.as_ref(),
            session: Session {
                id: WATCHER.to_owned(),
                claude: None,
            },
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(Untold),
            questions: Box::new(&*self.room),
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
    /// Runs the watcher's duties over that copy, under a HOME of its own: without GitHub, a model or a merge.
    #[arg(long, requires = "tasks")]
    rehearse: bool,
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
        if self.tasks.is_none() {
            Job::Daemon.begin(ctx.company.build());
        }
        let build = ctx.company.build();
        let daemon = match self.tasks {
            Some(tasks) if self.rehearse => Daemon::rehearsing(build, Daemon::home_of_env()?, tasks)?,
            tasks => Daemon::of(build, tasks)?,
        };
        if daemon.lacks_app() {
            ctx.out.print(format_args!("{NO_APP}\n"))?;
        }
        let started = daemon.start()?;
        tracing::info!("co daemon: serving on {}", started.socket.display());
        started.serve(&unwound)?;
        Ok(unwound
            .exit_code()
            .and_then(|code| u8::try_from(code).ok())
            .map_or(ExitCode::SUCCESS, ExitCode::from))
    }
}

/// What the daemon of a company without a GitHub App prints at its start.
const NO_APP: &str = "co daemon: the company has no GitHub App (no build/app.toml), so it looks for no review request and \
                      no missed event of GitHub";

/// The GitHub App whose events the webhook listener hands on, asked at the daemon's start, and after the listener took
/// none for a while, for those whose delivery failed since the last ask.
struct Missed {
    app: App,
    asked: Asked,
    signals: Signals,
}

/// The door of the company's application in Slack: a socket that answers it alone.
struct SlackDoor {
    server: Arc<Server>,
    listener: UnixListener,
    /// What is handed in there.
    tasks: Arc<ChatTasks>,
}

/// `handler`, for the company's application in Slack alone.
fn kept(handler: impl Handler + 'static) -> Arc<dyn Handler> {
    Arc::new(Doorkeeper {
        label: format!("{LAUNCHD_PREFIX}.slack"),
        runner: System::default(),
        handler,
    })
}

/// A daemon that holds its mailroom's writer lock and its socket bound, until it is dropped; it opens its log once it
/// serves.
pub struct Started {
    server: Arc<Server>,
    /// The door of the company's application in Slack; the company's daemon's alone.
    slack: Option<SlackDoor>,
    /// The room every answer reads, which the log opens into.
    room: Arc<Room>,
    /// The owner's words, whose files that waited too long go once the log is open: it names those of answers.
    words: Arc<Words>,
    log: Log,
    listener: UnixListener,
    socket: PathBuf,
    writer: Writer,
    /// The watcher's timed duties, the company's daemon's alone.
    duties: Option<Running>,
    /// The keeper of Docker's machine, the company's daemon's alone.
    docker: Option<DockerKeep>,
    /// What counts the changes no message tells of.
    moves: Moves,
    /// The judgements of members' stops, whose transcript reads it saves to `reads` as it ends.
    hearing: Arc<StoreHearing>,
    reads: PathBuf,
    /// The tokens each task used, whose first pass reads every member's logs once it serves.
    tally: Arc<Tally>,
    /// GitHub's events whose delivery failed, asked for once the log is open; the company's daemon's alone.
    missed: Option<Missed>,
    /// The presses of the owner's page, whose acts it goes on with once the log is open; the company's daemon's alone.
    tended: Option<Tended>,
}

impl Started {
    /// Serves the socket, opening the log into the room beside it, holding the writer lock throughout, until the socket
    /// fails, the log does not open, or `unwound` hears a signal; the daemon's process ends with the first, once it
    /// saved its transcript reads.
    pub fn serve(self, unwound: &Unwound) -> Result<(), Refusal> {
        let Started {
            server,
            slack,
            room,
            words,
            log,
            listener,
            socket,
            writer,
            duties,
            docker,
            moves,
            hearing,
            reads,
            tally,
            missed,
            tended,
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
                    if let Err(error) = words.room() {
                        tracing::warn!(%error, "the files that waited too long stay");
                    }
                    if let Some(tended) = tended {
                        tended
                            .follow()
                            .map_err(|e| Refusal::new(format!("co daemon: the presses' thread: {e}")))?;
                    }
                    if let Some(missed) = missed {
                        thread::Builder::new()
                            .name("co missed".to_owned())
                            .spawn(move || missed.app.follow(&missed.asked, &missed.signals, Waits::DAEMON))
                            .map_err(|e| Refusal::new(format!("co daemon: the missed deliveries' thread: {e}")))?;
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
        if let Some(SlackDoor {
            server,
            listener,
            tasks,
        }) = slack
        {
            thread::Builder::new()
                .name("co slack door".to_owned())
                .spawn(move || {
                    // What the last daemon took and did not send.
                    tasks.tend();
                    if let Err(e) = server.serve(&listener) {
                        tracing::error!("co daemon: the door of the application in Slack is shut: {e}");
                    }
                })
                .map_err(|e| Refusal::new(format!("co daemon: the thread of Slack's door: {e}")))?;
        }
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
        // The duties are told to stop before what tells them of news ends, which is a fault while they run.
        drop(duties);
        drop(docker);
        drop(moves);
        drop(writer);
        served
    }
}

/// What the duties hold together with the routes.
struct Shared {
    /// The store's one fold of the members and their plans.
    kept: Arc<KeptStaff>,
    /// The judge of the page's entries.
    screens: Arc<StoreScreens>,
    tally: Arc<Tally>,
    /// Which asks their members have begun, as the routes mark them.
    begun: Arc<Begun>,
    /// The workflows whose runs deploy something, and what the routes heard of their runs.
    deploys: Vec<DeployRow>,
    runs: Heard,
    /// Those that go on, for the page.
    underway: Arc<Underway>,
    /// What the routes heard of the requests and their bases.
    conflicts: ConflictsHeard,
    /// What the routes heard that may bring the next version.
    train: TrainBell,
    /// What the routes heard of the pull requests with a merge line, and what puts a merge on the owner's list.
    offers: OfferNews,
    /// The same for the lines that merge by themselves.
    merges: OfferNews,
    /// What the routes heard of the requests whose reviewers are called, and where their open seats are shown.
    calls: CallNews,
    board: CallBoard,
    sending: Sending,
    /// The questions of the tasks, for the one whether a task is still needed.
    questions: Questioning,
    /// What is heard of Docker; none without its keeper.
    docker: Option<DockerHeard>,
}

/// A store and the folders its daemon keeps for it. Its state, its socket, and the session records and transcripts it
/// knows its callers by, are all under the home [`StoreKind::home`] names for the store, where every client looks.
pub struct Daemon {
    /// Where it keeps its state and reads what Claude Code records of each session.
    home: Home,
    /// What it read of commits, for each of its parts that judges a pull request.
    known: Known,
    /// Which earlier verdicts count at a head, for each of its parts that only tells of them.
    carry: Arc<KeptCarry>,
    /// Where it binds its socket.
    socket: PathBuf,
    /// The settings of its company.
    build: Build,
    config: Config,
    store: Arc<Store>,
    id: StoreId,
    /// The main checkout, whose `gh` the daemon reads GitHub through.
    main: PathBuf,
    /// Whose store it serves, and so what it may reach.
    serves: Serves,
    /// What the settings of its optional parts say; nothing for a copy of a store, which must watch and tell nobody, and
    /// for a rehearsal what reaches nothing outside it.
    parts: Parts,
}

impl Daemon {
    /// The store in `tasks`, the top of a tasks branch's work tree such as a copy for a test, else the company's,
    /// from the main checkout `build` lies in.
    pub fn of(build: &Build, tasks: Option<PathBuf>) -> Result<Daemon, Refusal> {
        Daemon::at(build, Daemon::home_of_env()?, tasks)
    }

    /// The home that `HOME` names.
    fn home_of_env() -> Result<Home, Refusal> {
        Home::of_env().map_err(|e| Refusal::new(format!("co daemon: no home: {e}")))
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
        Daemon::serving(build, home, tasks.map_or(Serves::Company, Serves::Copy))
    }

    /// The copy `tasks` of a store with the watcher's duties, under `home`.
    pub fn rehearsing(build: &Build, home: Home, tasks: PathBuf) -> Result<Daemon, Refusal> {
        let rehearsal = Rehearsal::of(tasks, &home, &crate::Company::main_checkout_of(build)?)?;
        Daemon::serving(build, home, Serves::Rehearsal(rehearsal))
    }

    fn serving(build: &Build, home: Home, serves: Serves) -> Result<Daemon, Refusal> {
        let kind = match serves.copy() {
            None => StoreKind::Company,
            Some(_) => StoreKind::Copy(&home),
        };
        let home = kind
            .home()
            .map_err(|e| Refusal::new(format!("co daemon: no home: {e}")))?;
        let config = Config::load(build).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let main = crate::Company::main_checkout_of(build)?;
        let store = match serves.copy() {
            Some(tasks) => Store::branch(tasks.to_owned(), Writers::Any, System::default()),
            None => Store::company(&main, &config.approvals, System::default()),
        };
        let id = StoreId::of(store.root()).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let socket = Socket::of(&id, kind)
            .map_err(|e| Refusal::new(format!("co daemon: {e}")))?
            .path()
            .to_owned();
        let store = Arc::new(if serves == Serves::Company {
            let program =
                env::current_exe().map_err(|e| Refusal::new(format!("co daemon: this binary's path: {e}")))?;
            store.publishing(Spawn::new(program, home.state_dir(&id).join(LOG)))
        } else {
            store
        });
        let known = Known::home(&home);
        let second_look = SecondLook::of(build).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let carry = KeptCarry::new(serves.github(&main), known.clone(), Carry::monotonic()).looking(second_look);
        Ok(Daemon {
            known,
            carry: Arc::new(carry),
            home,
            socket,
            build: build.clone(),
            config,
            store,
            id,
            parts: match serves {
                Serves::Company => Parts::of(&Build::at(main.join(BUILD))).with_app(build),
                Serves::Copy(_) => Parts::default(),
                Serves::Rehearsal(_) => Parts::rehearsed(&Build::at(main.join(BUILD))),
            },
            main,
            serves,
        })
    }

    /// Takes the mailroom's writer lock, then binds the socket; [`Started::serve`] opens or starts the log. A second
    /// daemon of the store is refused before it touches either, so it can neither cut the running daemon's log nor
    /// replace its socket.
    pub fn start(&self) -> Result<Started, Refusal> {
        let began = Instant::now();
        if let Err(error) = OpenFiles::raise() {
            tracing::warn!(%error, "co daemon: the limit of open files stays as it was");
        }
        let writer = Writer::hold(&self.folder()).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let room = Arc::new(Room::opening());
        let tally = Arc::new(Tally::new(Places::of(
            &self.home,
            &self.main,
            self.folder(),
            &self.home.state_dir(&self.id),
        )));
        let called = called::names().map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let kept = Arc::new(KeptStaff::of(Arc::clone(self.store.reading())).calling(called.clone()));
        let (arriving, arrived) = mpsc::sync_channel(1);
        let (missing, missed) = mpsc::sync_channel(1);
        let screens = self.screens(Arc::clone(&kept), Arc::clone(&room));
        let deploys = self.parts.deploys.clone();
        let underway = Arc::new(Underway::of(Arc::clone(&room)));
        let (news, runs) = RunNews::of(&deploys, Arc::clone(&underway));
        let (conflicts, conflicts_heard) = ConflictNews::of();
        let (train, train_bell) = TrainNews::of(PROGRAM_REPOSITORY.parse()?, REPOSITORY.parse()?);
        let offers = OfferNews::of(Arc::clone(&room));
        let merges = OfferNews::of(Arc::clone(&room));
        let calls = CallNews::of(Arc::clone(&room));
        let board = CallBoard::default();
        let docker = self.docker(&room, &kept)?;
        let followed = Followed {
            runs: Arc::new(news),
            underway: Arc::clone(&underway),
            conflicts: Arc::new(conflicts),
            train: Arc::new(train),
            offers: offers.clone(),
            merges: merges.clone(),
            calls: calls.clone(),
            board: board.clone(),
            docker: docker.as_ref().map(DockerKeep::desk),
        };
        let staff = Arc::clone(&kept);
        let routes = Routes::of(self, Arc::clone(&room), staff, Arc::clone(&screens), followed)?;
        let chat = (self.serves == Serves::Company).then(|| self.chat(routes.now()));
        let members = chat.as_ref().map(|tasks| Members {
            tasks: Arc::clone(tasks),
        });
        let (server, tended) = routes.server(Arc::clone(&tally), arriving, missing, members)?;
        let shared = Shared {
            kept,
            screens,
            tally: Arc::clone(&tally),
            begun: routes.begun(),
            deploys,
            runs,
            underway,
            conflicts: conflicts_heard,
            train: train_bell,
            offers,
            merges,
            calls,
            board,
            sending: routes.sending(),
            questions: routes.questioning(),
            docker: docker.as_ref().map(DockerKeep::heard),
        };
        let duties = self.duties(&room, shared)?;
        let moves = Moves::start(Arc::clone(&room), self.sources()?)
            .map_err(|e| Refusal::new(format!("co daemon: what follows the company's changes: {e}")))?;
        let listener = Listening {
            command: "co daemon",
            another: "another daemon",
            socket: self.socket(),
        }
        .bind()?;
        let slack = chat
            .map(|tasks| self.slack_door(routes.slack_sources(), routes.released(), tasks))
            .transpose()?;
        tracing::debug!("co daemon: bound {} ms after its start", began.elapsed().as_millis());
        Ok(Started {
            server: Arc::new(server),
            slack,
            room,
            words: routes.words(),
            log: Log {
                folder: self.folder(),
                store: Arc::clone(&self.store),
            },
            listener,
            socket: self.socket(),
            writer,
            duties,
            docker,
            moves,
            hearing: routes.hearing(),
            reads: self.reads(),
            tally,
            missed: self.missed(Signals { arrived, missed }),
            tended,
        })
    }

    /// The tasks from the chat, for the company as it is `now`.
    fn chat(&self, now: Now) -> Arc<ChatTasks> {
        Arc::new(ChatTasks {
            file: HandedFile::of(&self.home.state_dir(&self.id)),
            settings: Arc::new(Merged::of(Env::current(), self.main.clone(), SETTINGS)),
            approvals: self.config.approvals.clone(),
            now,
            clock: Arc::new(SystemClock),
        })
    }

    /// The door of the company's application in Slack, bound beside the daemon's socket, where it answers from
    /// `sources` and what is `released`, and takes `tasks`.
    fn slack_door(
        &self,
        sources: ShelfSources<Gh>,
        released: ReleasedTasks,
        tasks: Arc<ChatTasks>,
    ) -> Result<SlackDoor, Refusal> {
        let settings = Arc::clone(&tasks.settings);
        let rules = Merged::of(Env::current(), self.main.clone(), RULES);
        let shelf = TellsShelf::of(
            Arc::clone(&settings),
            sources,
            Arc::new(released),
            Arc::new(SystemClock),
        );
        let handlers = [
            kept(TellsSettings(settings)),
            kept(TellsRules(rules)),
            kept(shelf),
            kept(TakesTasks(Arc::clone(&tasks))),
            kept(CancelsTasks(Arc::clone(&tasks))),
            kept(TellsNews(Arc::clone(&tasks))),
        ];
        let server = Server::of(handlers, Limits::DAEMON).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let listener = Listening {
            command: "co daemon",
            another: "another daemon",
            socket: self.home.slack_socket(&self.id),
        }
        .bind()?;
        Ok(SlackDoor {
            server: Arc::new(server),
            listener,
            tasks,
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

    /// The `watch.github` route: GitHub's events the webhook listener hands on, told as the watcher's notices in
    /// `room` after a read of the GitHub of `checks`, and each linked PR's merge, close or
    /// reopening recorded in its tasks.
    /// It reads the tasks and the roster through `staff`, the copy every other route reads.
    fn notices(
        &self,
        room: &Arc<Room>,
        staff: Arc<KeptStaff>,
        checks: Arc<HeadChecks<Gh>>,
        clock: Arc<SystemClock>,
    ) -> Result<Notices, Refusal> {
        let reach = Arc::new(Wakeable {
            processes: Arc::new(Machine::of(self.home.clone(), Arc::clone(&staff), clock.clone())),
            ringer: RingState::file(&self.home),
        });
        let unlinked = Unlinked {
            reviews: self.reviews(),
            reports: self.reports(room, &staff, clock.clone())?,
            mains: self.parts.mains.clone(),
        };
        let notify = Arc::new(RoomNotices {
            room: Arc::clone(room),
            clock: clock.clone(),
        });
        let records = Arc::new(StoreSettles {
            config: self.config.clone(),
            build: self.build.clone(),
            store: Arc::clone(&self.store),
            room: Arc::clone(room),
        });
        let ports = GitHubPorts {
            reads: WorkerReads {
                staff,
                plans: Arc::clone(self.store.reading()),
                limits: self.limits()?,
                checks,
                config: self.config.clone(),
                roles: self.config.roles.clone(),
                build: self.build.clone(),
                reach,
                carry: Arc::clone(&self.carry),
                clock,
            },
            ledgers: Ledgers {
                notices: notify.clone(),
                settles: notify,
                records,
                untold: self.home.state_dir(&self.id).join(UNTOLD),
            },
            unlinked,
        };
        Notices::start(ports, &self.home)
            .map_err(|e| Refusal::new(format!("co daemon: the watch.github worker did not start: {e}")))
    }

    /// Whether it serves a company that has no GitHub App.
    pub fn lacks_app(&self) -> bool {
        self.serves == Serves::Company && !AppConfig::named(&self.build)
    }

    /// Whether it serves a copy of a store, which takes the owner's words and starts nothing.
    pub(crate) fn is_copy(&self) -> bool {
        matches!(self.serves, Serves::Copy(_))
    }

    /// The task that reviews the PRs requesting the owner's review, over the accounts the App is installed on, for the
    /// company's daemon alone: a test's copy of a store must search no account. None where `reviews.toml` names no
    /// task or the company has no App.
    fn reviews(&self) -> Option<Reviews> {
        Some(Reviews {
            task: self.parts.reviews.clone()?,
            owners: self.parts.app.as_ref()?.installations.keys().cloned().collect(),
        })
    }

    /// The issues `issues.toml` has somebody told of; none where the daemon's parts have none.
    fn reports(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
        clock: Arc<SystemClock>,
    ) -> Result<Option<Reports>, Refusal> {
        let Some((rows, config)) = self.parts.issues.clone() else {
            return Ok(None);
        };
        let sends = Arc::new(self.sends(room, staff, clock.clone())?);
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

    /// The keeper of the machine Docker runs in, for the company's daemon alone: a test's copy of a store must stop
    /// nobody's. None without `docker.toml`.
    fn docker(&self, room: &Arc<Room>, staff: &Arc<KeptStaff>) -> Result<Option<DockerKeep>, Refusal> {
        let Some(rules) = self.parts.docker.clone() else {
            return Ok(None);
        };
        let clock = Arc::new(SystemClock);
        let keeping = Keeping {
            rules,
            runner: Arc::new(System::default()),
            home: self.home.clone(),
            file: self.home.state_dir(&self.id).join(dockerkeep::FILE),
            store: Arc::clone(self.store.reading()),
            sends: self.sends(room, staff, clock.clone())?,
            secrets: Arc::new(self.config.approvals.clone()),
            clock,
        };
        let keep = DockerKeep::start(keeping);
        keep.map(Some)
            .map_err(|e| Refusal::new(format!("co daemon: the keeper of Docker's machine: {e}")))
    }

    /// The watcher's own messages to an address, logged in `room` and resolved by `staff`, the copy every route reads.
    fn sends(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
        clock: Arc<SystemClock>,
    ) -> Result<WatcherSends, Refusal> {
        Ok(WatcherSends {
            room: Arc::clone(room),
            staff: Arc::<KeptStaff>::clone(staff),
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
            store: Arc::clone(self.store.reading()),
            room: Arc::clone(room),
            records: SessionRecords(self.home.claude_sessions()),
            wakes: Wakes::of(&self.home),
            launchers: Launchers::of(&self.home),
            limits,
        }
    }

    /// The App `app.toml` names, for the company's daemon alone: only its listener takes GitHub's events. None where
    /// the company has no App.
    fn missed(&self, signals: Signals) -> Option<Missed> {
        let config = self.parts.app.clone()?;
        Some(Missed {
            app: App::new(config),
            asked: Asked::of(&self.home.state_dir(&self.id)),
            signals,
        })
    }

    /// The file that keeps this machine's builds quiet while it stands; none where the settings name none, and with an
    /// error in the log where they do not read.
    fn quiet_file(&self) -> Option<PathBuf> {
        PageFile::quiet(&Build::at(self.main.join(BUILD)))
            .inspect_err(
                |error| tracing::error!(%error, "co daemon: the page does not show whether the builds are quiet"),
            )
            .ok()?
    }

    /// Where the changes no message tells of show.
    fn sources(&self) -> Result<Sources, Refusal> {
        let journal = self.store.journal();
        Ok(Sources {
            journal: journal.map_err(|e| Refusal::new(format!("co daemon: the store's journal: {e}")))?,
            list: PageFile::path(&Build::at(self.main.join(BUILD))),
            quiet: self.quiet_file(),
            sessions: SessionRecords(self.home.claude_sessions()),
        })
    }

    /// The duty that offers the free rows and tells of those that wait no more, over `room` and the members of `kept`.
    pub fn resolved(&self, room: &Arc<Room>, kept: &Arc<KeptStaff>) -> Resolved<LiveOffers> {
        Resolved {
            store: Arc::clone(self.store.reading()),
            room: Arc::clone(room),
            offers: self.offers(room, kept),
        }
    }

    /// The duty over the free rows that nobody took, over `room` and the members of `kept`.
    pub fn left_free(&self, room: &Arc<Room>, kept: &Arc<KeptStaff>) -> LeftFree {
        LeftFree {
            offers: self.offers(room, kept),
            next: None,
        }
    }

    /// The offers of the free rows, over `room` and the members of `kept`.
    fn offers(&self, room: &Arc<Room>, kept: &Arc<KeptStaff>) -> LiveOffers {
        LiveOffers {
            looks: self.looks(room, &self.github()),
            build: self.build.clone(),
            store: Arc::clone(&self.store),
            machine: Machine::of(self.home.clone(), Arc::clone(kept), Arc::new(SystemClock)),
            co: self.home.co(),
        }
    }

    /// The watcher's timed duties over `room`, each on its thread, for the company's daemon and a rehearsal alone: a
    /// test's copy of a store must reach no cluster. A message waits for the room's log to open. A duty whose settings
    /// do not read does not start: the log says why, and a team lead hears of it. The safeguard stops, the rows that closed tasks left, the
    /// weekly runs and the approved PRs read the members and their plans through what the routes hold too, `shared`.
    fn duties(&self, room: &Arc<Room>, shared: Shared) -> Result<Option<Running>, Refusal> {
        if self.is_copy() {
            return Ok(None);
        }
        let Shared {
            kept,
            screens,
            tally,
            begun,
            deploys,
            runs,
            underway,
            conflicts,
            offers,
            merges,
            train,
            calls,
            board,
            sending,
            questions,
            docker,
        } = shared;
        let runner: Arc<dyn CommandRunner + Send + Sync> = Arc::new(System::default());
        let clock = Arc::new(SystemClock);
        let duties = Arc::new(Duties {
            store: Arc::clone(self.store.reading()),
            sends: self.sends(room, &kept, clock.clone())?,
            records: Records::of(&self.home, &self.id),
            clock,
        });
        let mut running = Running::default();
        let started = |e: io::Error| Refusal::new(format!("co daemon: a duty's thread: {e}"));
        let build = Build::at(self.main.join(BUILD));
        if let Some(source) = self.parts.alerts.clone() {
            let (source, kube) = (Arc::new(source), Kubectl { runner });
            let alerts = SiteAlerts {
                source: Arc::clone(&source),
                kube: kube.clone(),
                tried: Vec::new(),
            };
            running.start(&duties, alerts).map_err(started)?;
            running.start(&duties, DailyLine { source, kube }).map_err(started)?;
        }
        if !self.parts.runs.is_empty() {
            running
                .start(&duties, Runs::new(self.parts.runs.clone(), self.github()))
                .map_err(started)?;
        }
        let mut starts = self.parts.starts.clone();
        let queue = Queue::home(&self.home).map_err(|error| Refusal::new(format!("co daemon: {error}")))?;
        let weekly = WeeklyRuns::of(&build, Arc::clone(&kept), Arc::clone(self.store.reading()), queue).map(Some);
        if let Some(weekly) = starts.part("the weekly runs are not told", weekly) {
            running.start(&duties, weekly).map_err(started)?;
        }
        if !self.parts.checks.is_empty() {
            let shell = starts.part(
                "no container of a closed task is removed",
                ShellToml::of(&build).map(Some),
            );
            let tests = TestsOf {
                home: self.home.clone(),
                store: Arc::clone(self.store.reading()),
                labels: shell.and_then(|shell| shell.container),
            };
            let checks = Checks::new(
                self.parts.checks.clone(),
                self.main.clone(),
                System::default(),
                Env::current(),
                OwnChecks {
                    tests,
                    costs: Box::new(OwnCosts),
                    github: self.github(),
                },
            );
            let checks = checks.hearing(docker);
            running.start(&duties, checks).map_err(started)?;
        }
        if let Budget {
            accounts: Some(file),
            counted,
        } = self.parts.budget.clone()
        {
            let limits = self.limits()?;
            let spending = TallySpending {
                tally,
                standings: self.standings(room, limits.clone()),
                limits,
            };
            let pace = Pace {
                file: self.home.path().join(file),
                counted: counted.map(|counted| self.home.path().join(counted)),
                spending,
            };
            running.start(&duties, pace).map_err(started)?;
        }
        let list = PageFile::path(&Build::at(self.main.join(BUILD)));
        running
            .start(
                &duties,
                LostEntries {
                    screens: screens.clone(),
                    list,
                },
            )
            .map_err(started)?;
        let unbegun = Unbegun {
            sends: duties.sends.clone(),
            begun,
            staff: Arc::clone(&kept),
            attendance: Present(self.standings(room, self.limits()?)),
            clocks: Clocks::default(),
        };
        running.start(&duties, unbegun).map_err(started)?;
        let stuck = Stuck {
            attendance: Present(self.standings(room, self.limits()?)),
            staff: StoreStaffed::of(&self.home, Arc::clone(&kept), Arc::clone(self.store.reading())),
            room: Arc::clone(room),
            due: None,
        };
        running.start(&duties, stuck).map_err(started)?;
        let toolless = Toolless {
            staff: StoreStaffed::of(&self.home, Arc::clone(&kept), Arc::clone(self.store.reading())),
            given: WakeGiven(self.build.clone()),
            read: Read::default(),
        };
        running.start(&duties, toolless).map_err(started)?;
        let leads = LeadLast {
            staff: Arc::clone(&kept),
            sends: duties.sends.clone(),
            github: self.github(),
            carry: Arc::clone(&self.carry),
            routing: self.config.routing.clone(),
            looked: Looked::default(),
        };
        running.start(&duties, leads).map_err(started)?;
        if self.config.routing.reviewers_called.is_some() {
            let calls = Calls {
                staff: Arc::clone(&kept),
                store: Arc::clone(self.store.reading()),
                sends: duties.sends.clone(),
                github: self.github(),
                carry: Arc::clone(&self.carry),
                config: self.config.clone(),
                attendance: Present(self.standings(room, self.limits()?)),
                news: calls,
                board,
                pushes: Pushes(Records::of(&self.home, &self.id).folder.join(Pushes::FILE)),
                looked: calls::Looked::default(),
            };
            running.start(&duties, calls).map_err(started)?;
        }
        let needed = StillNeeded {
            store: self.store.clone(),
            sends: duties.sends.clone(),
            routing: self.config.routing.clone(),
            owner: Needing {
                questions,
                staff: Arc::clone(&kept),
                screens: Arc::clone(&screens),
                build: self.build.clone(),
            },
        };
        running.start(&duties, needed).map_err(started)?;
        let last = LastMerge::new(
            Arc::clone(&kept),
            Arc::clone(self.store.reading()),
            duties.sends.clone(),
            self.github(),
            Provenance::here().commit().map(str::to_owned),
        );
        running.start(&duties, last).map_err(started)?;
        let staff = StoreStaffed::of(&self.home, Arc::clone(&kept), Arc::clone(self.store.reading()));
        running.start(&duties, Safeguards { staff }).map_err(started)?;
        let store = self.store.clone();
        running
            .start(
                &duties,
                StoreLink {
                    store: Arc::clone(store.reading()),
                },
            )
            .map_err(started)?;
        let keys = PassedKeys {
            build: self.build.clone(),
            files: Setting::ALL.map(Setting::file).to_vec(),
            reader: SettingsReader::here(),
        };
        running.start(&duties, keys).map_err(started)?;
        let approved = Approved {
            staff: Arc::clone(&kept),
            room: Arc::clone(room),
            config: self.config.clone(),
            github: self.github(),
            known: self.known.clone(),
        };
        running.start(&duties, approved).map_err(started)?;
        running.start(&duties, DrillWatch::of(&self.home)).map_err(started)?;
        let closed = ClosedPlaces {
            main: self.main.clone(),
            home: self.home.clone(),
            state: self.home.state_dir(&self.id),
            walk: None,
        };
        running.start(&duties, closed).map_err(started)?;
        let locked = LockedSessions {
            build: self.main.join(BUILD),
            home: self.home.clone(),
            staff: Arc::clone(&kept),
        };
        running.start(&duties, locked).map_err(started)?;
        if !deploys.is_empty() {
            let deploys = Deploys {
                rows: deploys,
                github: self.github(),
                staffed: StoreStaffed::of(&self.home, Arc::clone(&kept), Arc::clone(store.reading())),
                staff: Arc::clone(&kept),
                store: store.clone(),
                routing: self.config.routing.clone(),
                heard: runs,
                underway,
                tried: Vec::new(),
            };
            running.start(&duties, deploys).map_err(started)?;
        }
        let mirrors = self.mirrors(MIRRORS);
        let conflicts = Conflicts::of(self.github(), Arc::clone(&kept), mirrors, conflicts, Arc::clone(room));
        running.start(&duties, conflicts).map_err(started)?;
        let merging = match self.serves {
            Serves::Rehearsal(_) => None,
            Serves::Company | Serves::Copy(_) => Some(self.self_merging(room, &kept, sending.clone(), merges.clone())),
        };
        match merging {
            // A rehearsal merges nothing, and that is no news.
            None => {}
            Some(Ok(merging)) => running.start(&duties, merging).map_err(started)?,
            Some(Err(error)) => {
                tracing::error!(%error, "co daemon: no merge line merges by itself");
                let unmerged = Unmerged {
                    sending: sending.clone(),
                    why: error.to_string(),
                    news: merges,
                };
                running.start(&duties, unmerged).map_err(started)?;
            }
        }
        if let Some(train) = self.train(room, duties.sends.clone(), train)? {
            running.start(&duties, train).map_err(started)?;
        }
        if self.serves == Serves::Company {
            match self.left_approvals() {
                Ok(Some(left)) => running.start(&duties, left).map_err(started)?,
                Ok(None) => {}
                Err(error) => tracing::error!(%error, "co daemon: no approval that a dead run left is taken back"),
            }
        }
        let judge = self.looks(room, &self.github());
        let offers = Offers::of(Arc::clone(&kept), sending, self.github(), judge, offers);
        running.start(&duties, offers).map_err(started)?;
        running.start(&duties, self.resolved(room, &kept)).map_err(started)?;
        running.start(&duties, self.left_free(room, &kept)).map_err(started)?;
        let unjudged = Unjudged {
            store: Arc::clone(self.store.reading()),
            sends: duties.sends.clone(),
            attendance: Present(self.standings(room, self.limits()?)),
        };
        running.start(&duties, unjudged).map_err(started)?;
        let overtime = Overtime {
            store: Arc::clone(self.store.reading()),
            room: Arc::clone(room),
            runs: Queue::home(&self.home).map_err(|error| Refusal::new(format!("co daemon: {error}")))?,
            build,
        };
        running.start(&duties, overtime).map_err(started)?;
        let rowfree = Rowfree {
            store: Arc::clone(self.store.reading()),
            sends: duties.sends.clone(),
            attendance: AtLimits {
                present: Present(self.standings(room, self.limits()?)),
                machine: Machine::of(self.home.clone(), Arc::clone(&kept), Arc::new(SystemClock)),
            },
            gives: self.looks(room, &self.github()),
            runs: Queue::home(&self.home).map_err(|error| Refusal::new(format!("co daemon: {error}")))?,
            work: self.home.work(),
            runner: Arc::new(System::default()),
            co: self.home.co(),
        };
        running.start(&duties, rowfree).map_err(started)?;
        let authorless = Authorless {
            staff: Arc::clone(&kept),
            sends: duties.sends.clone(),
            limits: self.limits()?,
            github: self.github(),
            known: self.known.clone(),
        };
        running.start(&duties, authorless).map_err(started)?;
        let leadless = Leadless {
            store: Arc::clone(self.store.reading()),
            room: Arc::clone(room),
        };
        running.start(&duties, leadless).map_err(started)?;
        running
            .start(
                &duties,
                DueReminders {
                    store: Arc::clone(store.reading()),
                },
            )
            .map_err(started)?;
        let gripes = TopGripes {
            store: Arc::clone(store.reading()),
            build: self.build.clone(),
        };
        running.start(&duties, gripes).map_err(started)?;
        if let Some((model, day)) = self.parts.days.clone() {
            let days = ReadDays {
                staff: StoreStaffed::of(&self.home, Arc::clone(&kept), Arc::clone(store.reading())),
                store: Arc::clone(store.reading()),
                room: Arc::clone(room),
                build: self.build.clone(),
                home: self.home.clone(),
                model,
                day,
                reader: DayReader {
                    runner: Arc::new(System::default()),
                    program: self.home.claude(),
                    env: Env::current(),
                    folder: PathBuf::from("/"),
                },
            };
            running.start(&duties, days).map_err(started)?;
        }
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
            .start(
                &duties,
                Releases {
                    store: store.clone(),
                    github: self.github(),
                    room: Arc::clone(room),
                    routing: self.config.routing.clone(),
                },
            )
            .map_err(started)?;
        let runs = Queue::home(&self.home).map(Some);
        if let Some(runs) = starts.part("no member is told how its run ended", runs) {
            let staff = Arc::clone(&kept);
            let over = RunsOver {
                runs: runs.clone(),
                store: store.clone(),
                room: Arc::clone(room),
                routing: self.config.routing.clone(),
            };
            running.start(&duties, over).map_err(started)?;
            let room = Arc::clone(room);
            running
                .start(
                    &duties,
                    RunEnds {
                        runs,
                        staff,
                        room,
                        due: None,
                    },
                )
                .map_err(started)?;
        }
        running.start(&duties, starts).map_err(started)?;
        running
            .start(
                &duties,
                LeftRows {
                    staff: kept,
                    store: Arc::clone(store.reading()),
                    tried: Vec::new(),
                },
            )
            .map_err(started)?;
        let work = self.home.work();
        let disk = DiskOf(work.clone());
        running.start(&duties, DiskSpace { disk, work }).map_err(started)?;
        if let Some(file) = self.quiet_file() {
            let store = self.store.clone();
            running
                .start(
                    &duties,
                    SlowBuilds {
                        store: Arc::clone(store.reading()),
                        file,
                    },
                )
                .map_err(started)?;
        }
        if cfg!(target_os = "macos") && self.serves == Serves::Company {
            let supply = Pmset {
                runner: System::default(),
            };
            running.start(&duties, Power { supply }).map_err(started)?;
            running.start(&duties, OldRehearsals::of(&self.home)).map_err(started)?;
        }
        Ok(Some(running))
    }

    /// The copies of the repositories in which git tries merges, in the folder `name` of the daemon's state, signed in as
    /// the App where it is installed.
    pub fn mirrors(&self, name: &str) -> Mirrors {
        Mirrors {
            folder: self.home.state_dir(&self.id).join(name),
            source: self.serves.source(self.build.fetches_as()),
        }
    }

    /// The judge of what the owner's page shows, over the main checkout's `page.toml` as it stands at each ask.
    fn screens(&self, staff: Arc<KeptStaff>, room: Arc<Room>) -> Arc<StoreScreens> {
        let build = Build::at(self.main.join(BUILD));
        let approvals = self.config.approvals.clone();
        Arc::new(StoreScreens::of(
            build,
            approvals,
            staff,
            Arc::clone(self.store.reading()),
            room,
        ))
    }

    /// GitHub, as what it serves may reach it.
    pub fn github(&self) -> Arc<Gh> {
        self.serves.github(&self.main)
    }

    /// The tasks branch's commit the store's work tree is at. A store that is not the top of its own work tree, such
    /// as a folder inside another repository, is refused: its commit would be that repository's.
    pub fn commit(&self) -> Result<String, Refusal> {
        Log::commit(&self.store)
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
    fn commit(store: &ReadStore) -> Result<String, Refusal> {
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
