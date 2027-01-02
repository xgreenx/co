//! `daemon`: the server that answers co's requests on the company store's socket, one handler per route.

pub mod calls;
pub mod chat;
pub mod closedplaces;
pub mod common;
pub mod compiler;
pub mod contentseats;
pub mod copies;
pub mod decided;
pub mod deciding;
pub mod described;
pub mod designs;
pub mod draftreviews;
pub mod duties;
pub mod exchanging;
pub mod fencetests;
pub mod fits;
pub mod footprint;
pub mod free;
pub mod fresh;
pub mod gaps;
mod givesback;
pub mod guardruns;
mod have_rows;
pub mod headtests;
pub mod hearing;
pub mod idlelints;
pub mod installed;
mod lacking;
pub mod localmerge;
pub mod locked;
pub mod managers;
pub mod memory;
pub mod moving;
pub mod needing;
pub mod news;
pub mod now;
mod open_files;
pub mod opening;
pub mod overview;
pub mod own_runs;
mod own_terminal;
mod owners_yes;
pub mod parts;
pub mod pieces;
pub mod present;
pub mod pressing;
pub mod questions;
pub mod readies;
pub mod reads;
pub mod relaying;
pub mod removable;
pub mod rests;
pub mod ringer;
pub mod routes;
pub mod serves;
pub mod sessions;
pub mod spent;
pub mod staffed;
mod starter;
pub mod starts;
pub mod states;
pub mod taking;
pub mod together;
pub mod tokens;
pub mod train;
pub mod untaken;
pub mod writes;

use std::{
    env,
    ffi::OsStr,
    fmt,
    fs,
    io,
    iter,
    os::unix::net::UnixListener,
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    sync::{
        Arc,
        atomic::AtomicBool,
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use clap::Args;
use co_command::{
    aws::Sessions,
    ghapp::{
        App,
        AppConfig,
        Asked,
        Signals,
        Waits,
    },
    reads::OwnersGh,
};
use co_core::{
    At,
    Build,
    CLAUDE_CHILD,
    Clock,
    Command,
    CommandRunner,
    Env,
    Home,
    Live,
    PrState,
    PullRequestRef,
    Refusal,
    SessionRecords,
    Sha,
    System,
    SystemClock,
    Wakes,
    company::{
        LAUNCHD_PREFIX,
        places,
    },
    daemon::{
        Handler,
        Socket,
        StoreId,
        StoreKind,
    },
};
use co_github::{
    Carry,
    Copies,
    Counts,
    Forks,
    Gh,
    Head,
    KeptCarry,
    Known,
    Mirrors,
    Part,
    TellsChecks,
    TellsCompares,
    Work,
};
use co_memory::finder::LookPrograms;
use co_messages::{
    answer::{
        Identify,
        Served,
    },
    members::KeptStaff,
    messages::{
        mailroom::{
            History,
            Mailroom,
            Writer,
        },
        room::Room,
    },
    msg::{
        notices::WatcherSends,
        runs::Runs,
        stamps::Stamps,
    },
    queue::QueueCheck,
    server::Server,
    word::Words,
};
use co_reader::ReportReader;
use co_review::{
    company::Company,
    step::Seen,
    theirs::TheirRequest,
};
use co_session::conversation::Reads;
use co_shown::PageFile;
use co_slack::Doorkeeper;
use co_staff::{
    harness::Launchers,
    staff::Standings,
};
use co_store::{
    called,
    publish::{
        Logs,
        Spawn,
    },
    roster::StartedPrograms,
    settings::Settings,
    store::{
        ReadStore,
        Store,
        Writers,
    },
    task::Task,
};
use co_sys::ThisThread;
use co_usage::{
    Prices,
    Tally,
};
use co_watch::{
    checks::OwnChecks,
    dockerkeep::{
        self,
        DockerKeep,
        Keeping,
    },
    duty::Running,
    headchecks::{
        HeadChecks,
        LiveChecks,
    },
    hook::{
        GitHubPorts,
        Ledgers,
        Notices,
        Reports,
        Reviews,
        RoomNotices,
        TaskSettles,
        Unlinked,
        Wakeable,
        WorkerReads,
    },
    lints::{
        HeadLooks,
        KeptRuns,
        Linter,
    },
    mergelooks::HearsComplete,
    moves::{
        Moves,
        Sources,
    },
    openchanges::Here,
    ownlogin::Refused,
    resolved::Resolved,
    ring::RingState,
    theirs::{
        OpensReviews,
        TheirRequests,
    },
    turns::OrderlyEnd,
    unnamed::StoreScreens,
};

use self::untaken::LeftFree;
use super::{
    listening::Listening,
    msg::ring::Machine,
    offer::LiveOffers,
    slack::{
        members::Members,
        merged::{
            Merged,
            RULES,
            SETTINGS,
            TellsRules,
            TellsSettings,
        },
        posted::DOOR,
        shelf::TellsShelf,
        tasks::{
            CancelsTasks,
            ChatTasks,
            TakesQuestions,
            TakesTasks,
            TellsForgotten,
            TellsForgottenTalk,
            TellsNews,
            TellsWhichForgotten,
        },
        try_answers::{
            BasisRoute,
            TellsBasis,
        },
    },
};
use calls::{
    Calls,
    Refusals,
};
use common::Common;
use copies::{
    CopyUse,
    StateCopies,
};
use duties::Starting;
use hearing::StoreHearing;
use installed::Installed;
use now::Now;
use open_files::OpenFiles;
use own_runs::OwnRuns;
use parts::{
    Parts,
    PartsOf,
};
use pressing::{
    LiveStages,
    Tended,
};
use reads::{
    Counting,
    OwnersReads,
};
use ringer::OwnRinger;
use serves::{
    GitHubParts,
    Serves,
};
use sessions::{
    AwsSessions,
    LastRead,
};
use starter::Starter;
use tokens::Tokens;

use crate::{
    Checked,
    Command as CliCommand,
    Context,
    cmd::{
        doers::FetchesAs as _,
        hook::settings::SETTINGS as CLAUDE_SETTINGS,
        lints::{
            FreeFunctionsArgs,
            kept::KeptChecksArgs,
        },
        msg::Print,
        update::Job,
    },
    happened::Happened,
    unwound::Unwound,
};

/// The store's message log, which the daemon's log starts from.
const MESSAGES: &str = "messages";
/// What the stop judgements read of the transcripts, in the daemon's state folder, saved as it ends.
const READS: &str = "transcript-reads";
/// The file of GitHub's news that is taken and not told, in the daemon's state.
const UNTOLD: &str = "github-untold.json";
/// The settings folder of the main checkout, whose roles name their weekly runs.
const BUILD: &str = "build";
/// How long the read of the tasks branch's commit may take.
const GIT: Duration = Duration::from_secs(30);

/// The tasks in the store, where the watcher records a linked PR's state on GitHub and takes the steps it decides,
/// as co-watch.
struct StoreSettles {
    settings: Settings,
    store: Arc<Store>,
    room: Arc<Room>,
}

impl TaskSettles for StoreSettles {
    fn settled(
        &self,
        task: &Task,
        (pr, head): (&PullRequestRef, &Sha),
        state: PrState,
    ) -> Result<(), Refusal> {
        let set = self.settings.now();
        let company = Company {
            questions: Box::new(&*self.room),
            ..Company::watcher(&set.config, &set.build, self.store.as_ref())
        };
        company.advance(&task.id, &Seen::reported(task, [(pr, state)]).at(pr, head))?;
        Ok(())
    }

    fn reviewed(&self, task: &Task, pr: &PullRequestRef) -> Result<(), Refusal> {
        let set = self.settings.now();
        let company = Company {
            questions: Box::new(&*self.room),
            ..Company::watcher(&set.config, &set.build, self.store.as_ref())
        };
        company.ends_review(task, pr)?;
        Ok(())
    }
}

impl OpensReviews for StoreSettles {
    fn opens(
        &self,
        pr: &PullRequestRef,
        head: &Head,
        led: (&str, &str),
    ) -> Result<Option<String>, Refusal> {
        let set = self.settings.now();
        let theirs = TheirRequest {
            pr,
            title: &head.title,
            author: &head.author.to_string(),
        };
        let mut company = Company::watcher(&set.config, &set.build, self.store.as_ref());
        Ok(company.review_theirs(&theirs, led)?.map(|task| task.id))
    }
}

/// `co daemon`: serves co's requests on the company store's socket until stopped.
#[derive(Debug, Args)]
pub struct DaemonArgs {
    /// The store to serve, such as a copy for a test; the company's `.tasks` by default.
    #[arg(long)]
    tasks: Option<PathBuf>,
    /// Runs the watcher's duties over that copy, under a HOME of its own: without GitHub, a model or a merge. It ends with
    /// what started it.
    #[arg(long, requires = "tasks")]
    rehearse: bool,
    /// Rings and wakes the members of that copy, under a HOME of its own: for the trial of a version.
    #[arg(long, hide = true, requires = "tasks", conflicts_with = "rehearse")]
    rings: bool,
}

impl CliCommand for DaemonArgs {
    /// The daemon serves the queue, so it never waits on one.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs the daemon; it returns when its socket fails or its log does not open, or on SIGTERM or SIGHUP with the
    /// signal's exit status.
    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        // What the company's daemon keeps decides which approvals count.
        if self.tasks.is_none()
            && ctx.company.env().0.contains_key(OsStr::new(CLAUDE_CHILD))
        {
            return Err(Refusal::new(
                "co daemon: launchd or a terminal of your own starts the company's daemon, no session. For a trial, name a \
                 copy of the store: `co daemon --tasks <folder>`",
            ));
        }
        let unwound = Unwound::hold()
            .map_err(|e| Refusal::new(format!("co daemon: the signals: {e}")))?;
        let starter = (self.rehearse || self.rings)
            .then(Starter::followed)
            .transpose()
            .map_err(|e| Refusal::new(format!("co daemon: what started it: {e}")))?;
        if self.tasks.is_none() {
            Job::Daemon.begin(ctx.company.build());
        }
        let build = ctx.company.build();
        let home = Daemon::home_of_env()?;
        // One that may not serve this store takes no lock of its daemon and writes nothing beside it.
        let serves = match self.tasks.clone() {
            Some(tasks) if self.rehearse => Serves::rehearsal(build, &home, tasks)?,
            Some(tasks) => {
                if self.rings {
                    // The members of the home that the company's checkout stands in are no part of a copy.
                    Serves::rehearsal(build, &home, tasks.clone())?;
                }
                Serves::Copy(tasks)
            }
            None => Serves::of(None)?,
        };
        let store = match &self.tasks {
            Some(tasks) => tasks.clone(),
            None => Store::company_folder(&crate::Company::main_checkout_of(build)?),
        };
        let kind = match &self.tasks {
            None => StoreKind::Company,
            Some(_) => StoreKind::Copy(&home),
        };
        let id =
            StoreId::of(&store).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let state = Daemon::home_of(kind)?.state_dir(&id);
        let writer = Daemon::writer(&state.join(MESSAGES))?;
        // Before its settings are read, whose faults are the first that it can meet.
        if let Err(error) = Happened::begin(&state) {
            tracing::warn!(%error, "co daemon: a look at this version reads its log, not what happened");
        }
        let daemon = Daemon::serving(build, home, serves)?;
        let daemon = match self.rings {
            true => daemon.ringing(),
            false => daemon,
        };
        if daemon.lacks_app() {
            ctx.out.print(format_args!("{NO_APP}\n"))?;
        }
        let started = daemon.start_as(writer)?;
        tracing::info!("co daemon: serving on {}", started.socket.display());
        started.serve(&unwound)?;
        drop(starter);
        Ok(unwound
            .exit_code()
            .and_then(|code| u8::try_from(code).ok())
            .map_or(ExitCode::SUCCESS, ExitCode::from))
    }
}

/// What the daemon of a company without a GitHub App prints at its start.
const NO_APP: &str = "co daemon: the company has no GitHub App (no build/app.toml), so it looks for no review request and \
                      no missed event of GitHub";

/// The GitHub App whose events the webhook listener hands on, asked at the daemon's start, after the listener missed
/// some, and once none came for a while, for those whose delivery failed since the last ask.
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

/// The company's side of the chat, for the application at its door and for members at the daemon's socket.
struct Chat {
    /// What an answer keeps to.
    rules: Arc<TellsRules>,
    /// What answers are drawn from.
    shelf: Arc<TellsShelf<Gh>>,
    /// The tasks and questions from there.
    tasks: Arc<ChatTasks>,
}

impl Chat {
    /// What it answers to members; `identify` names each.
    fn handlers(&self, identify: &Arc<dyn Identify>) -> Vec<Arc<dyn Handler>> {
        let members = Members {
            tasks: Arc::clone(&self.tasks),
        };
        let basis = TellsBasis {
            settings: Arc::clone(&self.tasks.settings),
            rules: Arc::clone(&self.rules),
            shelf: Arc::clone(&self.shelf),
        };
        let mut handlers = members.handlers(identify);
        handlers.push(Arc::new(Served::<BasisRoute, _>::of(
            basis,
            Arc::clone(identify),
        )));
        handlers
    }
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
    /// The door to the other machine; the company's daemon's alone.
    calls: Option<(Calls, UnixListener)>,
    /// The owner's words, whose files that waited too long go once the log is open: it names those of answers.
    words: Arc<Words>,
    log: Log,
    listener: UnixListener,
    socket: PathBuf,
    writer: Writer,
    /// The watcher's timed duties, the company's daemon's alone.
    duties: Option<Running>,
    /// What rings and wakes the members; none for a daemon that does not.
    ringer: Option<OwnRinger>,
    /// The keeper of Docker's machine, the company's daemon's alone.
    docker: Option<DockerKeep>,
    /// What counts the changes no message tells of.
    moves: Moves,
    /// What tells the room who runs which action, and opens the log into it.
    runs: Runs,
    /// The judgements of members' stops, whose transcript reads it saves to `reads` as it ends.
    hearing: Arc<StoreHearing>,
    reads: PathBuf,
    /// The tokens each task used, whose first pass reads every member's logs once it serves.
    tally: Arc<Tally>,
    /// What the tally counts tokens at: another table has it read every log again.
    prices: Live<Prices>,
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
            calls,
            words,
            log,
            listener,
            socket,
            writer,
            duties,
            ringer,
            docker,
            moves,
            runs,
            hearing,
            reads,
            tally,
            prices,
            missed,
            tended,
        } = self;
        let rings = ringer.map(OwnRinger::runs).transpose()?;
        let opens = runs.clone();
        let (ended, end) = mpsc::channel();
        let unopened = ended.clone();
        let signalled = ended.clone();
        let waiting = unwound.notify(move |_| drop(signalled.send(Ok(()))));
        thread::Builder::new()
            .name("co log".to_owned())
            .spawn(move || {
                Work::of_this_thread();
                let opened: Result<(), Refusal> =
                    panic::catch_unwind(AssertUnwindSafe(move || {
                        let opening = Instant::now();
                        opens.open(log.open()?);
                        tracing::debug!(
                            "co daemon: the mailroom opened in {} ms",
                            opening.elapsed().as_millis()
                        );
                        if let Err(error) = words.room() {
                            tracing::warn!(%error, "the files that waited too long stay");
                        }
                        if let Some(tended) = tended {
                            tended.follow().map_err(|e| {
                                Refusal::new(format!(
                                    "co daemon: the presses' thread: {e}"
                                ))
                            })?;
                        }
                        if let Some(missed) = missed {
                            thread::Builder::new()
                                .name("co missed".to_owned())
                                .spawn(move || {
                                    missed.app.follow(
                                        &missed.asked,
                                        &missed.signals,
                                        Waits::DAEMON,
                                    )
                                })
                                .map_err(|e| {
                                    Refusal::new(format!(
                                        "co daemon: the missed deliveries' thread: {e}"
                                    ))
                                })?;
                        }
                        Ok(())
                    }))
                    .unwrap_or_else(|_| {
                        Err(Refusal::new("co daemon: the log's open panicked"))
                    });
                if let Err(e) = opened {
                    // The daemon ends at a log that does not open; once it ended, there is no one left to tell.
                    let _ = unopened.send(Err(e));
                }
            })
            .map_err(|e| Refusal::new(format!("co daemon: the log's thread: {e}")))?;
        let (reprice, repriced) = mpsc::channel();
        prices.on_change(move || {
            // Once the usage thread ended, nobody counts.
            let _ = reprice.send(());
        });
        thread::Builder::new()
            .name("co usage".to_owned())
            .spawn(move || {
                Work::of_this_thread();
                if let Err(e) = ThisThread::background() {
                    tracing::warn!("co daemon: the usage tally reads at the daemon's own priority: {e}");
                }
                // The prices may change before it listens, and the pass takes those of its time.
                for () in iter::once(()).chain(repriced) {
                    if panic::catch_unwind(AssertUnwindSafe(|| tally.first_pass())).is_err() {
                        tracing::error!("co daemon: a pass of the usage tally panicked; answers count what it read");
                    }
                }
            })
            .map_err(|e| Refusal::new(format!("co daemon: the usage tally's thread: {e}")))?;
        thread::Builder::new()
            .name("co actions".to_owned())
            .spawn(move || {
                Work::of_this_thread();
                runs.follow();
            })
            .map_err(|e| {
                Refusal::new(format!("co daemon: the thread of who runs what: {e}"))
            })?;
        thread::Builder::new()
            .name("co server".to_owned())
            .spawn(move || {
                let served =
                    panic::catch_unwind(AssertUnwindSafe(|| server.serve(&listener)))
                        .unwrap_or_else(|_| Err(io::Error::other("it panicked")))
                        .map_err(|e| {
                            Refusal::new(format!("co daemon: {}: {e}", socket.display()))
                        });
                let _ = ended.send(served);
            })
            .map_err(|e| Refusal::new(format!("co daemon: the server's thread: {e}")))?;
        if let Some((calls, listener)) = calls {
            thread::Builder::new()
                .name("co calls".to_owned())
                .spawn(move || {
                    if let Err(error) = calls.serve(&listener) {
                        tracing::error!(
                            %error,
                            machine_door = "shut",
                            "co daemon: the other machine reaches nothing here"
                        );
                    }
                })
                .map_err(|e| {
                    Refusal::new(format!(
                        "co daemon: the thread of the other machine's door: {e}"
                    ))
                })?;
        }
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
                    if let Err(error) = server.serve(&listener) {
                        tracing::error!(
                            %error,
                            slack_door = "shut",
                            "co daemon: the application in Slack reaches nothing here"
                        );
                    }
                })
                .map_err(|e| {
                    Refusal::new(format!("co daemon: the thread of Slack's door: {e}"))
                })?;
        }
        let served = end.recv().unwrap_or_else(|_| {
            Err(Refusal::new(
                "co daemon: the server and the log's open ended unheard",
            ))
        });
        drop(waiting);
        drop(rings);
        if let Err(e) = hearing.save(&reads) {
            tracing::warn!(
                "co daemon: {}: {e}; the next daemon reads each transcript from its start",
                reads.display()
            );
        }
        // The duties are told to stop before what tells them of news ends, which is a fault while they run.
        drop(duties);
        if let Some(state) = reads.parent()
            && let Err(error) = LookPrograms::below(state).end()
        {
            tracing::warn!(%error, "co daemon: a look for memories may run on until the next daemon starts");
        }
        if let Some(state) = reads.parent()
            && let Err(error) = OwnChecks::programs(state).end()
        {
            tracing::warn!(%error, "co daemon: a check's program may run on until the next daemon starts");
        }
        if served.is_ok()
            && let Some(state) = reads.parent()
            && let Err(error) = OrderlyEnd::below(state).mark()
        {
            tracing::warn!(%error, "co daemon: the request whose index is built loses its turn");
        }
        drop(docker);
        drop(moves);
        drop(writer);
        served
    }
}

/// A store and the folders its daemon keeps for it. Its state, its socket, and the session records and transcripts it
/// knows its callers by, are all under the home [`StoreKind::home`] names for the store, where every client looks.
pub struct Daemon {
    /// Where it keeps its state and reads what Claude Code records of each session.
    home: Home,
    /// What it read of commits, for each of its parts that judges a pull request.
    known: Known,
    /// Reads what a request adds, from the copies that commits are compared in.
    linter: Linter,
    /// Where two commits part, as any of its copies told it.
    forks: Arc<Forks>,
    /// Which earlier verdicts count at a head, for each of its parts that only tells of them.
    carry: Arc<KeptCarry>,
    /// What tells how far the rows are, for each of its parts that asks who is at work; empty until the daemon reads them.
    stages: LiveStages,
    /// The members' runs, for each of its parts that asks who is at work.
    own_runs: Arc<OwnRuns>,
    /// How the checks of each head stand, for each client of GitHub that it opens; empty until it keeps them.
    live_checks: LiveChecks,
    /// What the lints said of each open request.
    head_looks: HeadLooks,
    /// Runs the checks that a repository keeps, and remembers what they said.
    kept_runs: Arc<KeptRuns>,
    /// Where it binds its socket.
    socket: PathBuf,
    /// The settings of its company.
    build: Build,
    /// Those of them that it takes as one set: the routing, the approvals, the roles and the limits.
    settings: Settings,
    store: Arc<Store>,
    id: StoreId,
    /// The main checkout, whose `gh` the daemon reads GitHub through.
    main: PathBuf,
    /// Which settings the members' sessions run with.
    stamps: Arc<Stamps>,
    /// The accounts the App gave it no reading token for.
    refused: Refused,
    /// The calls its readers asked of GitHub.
    asked: Counts,
    /// Whose store it serves, and so what it may reach.
    serves: Serves,
    /// What the settings of its optional parts say; nothing for a copy of a store, which must watch and tell nobody, and
    /// for a rehearsal what reaches nothing outside it.
    parts: Arc<Parts>,
    /// Whether it rings and wakes the members.
    rings: bool,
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

    /// The home that the daemon of a store of `kind` keeps its state under.
    fn home_of(kind: StoreKind<'_>) -> Result<Home, Refusal> {
        kind.home()
            .map_err(|e| Refusal::new(format!("co daemon: no home: {e}")))
    }

    /// The writer lock of the mailroom in `folder`; refused while another daemon of the store holds it.
    fn writer(folder: &Path) -> Result<Writer, Refusal> {
        Writer::hold(folder).map_err(|e| Refusal::new(format!("co daemon: {e}")))
    }

    /// [`Daemon::of`] started with `HOME` at `home`, under which a copy's daemon keeps all it keeps.
    pub fn at(
        build: &Build,
        home: Home,
        tasks: Option<PathBuf>,
    ) -> Result<Daemon, Refusal> {
        Daemon::serving(build, home, Serves::of(tasks)?)
    }

    /// [`Daemon::at`] without asking whether this binary may open a company's own store.
    pub fn over(
        build: &Build,
        home: Home,
        tasks: Option<PathBuf>,
    ) -> Result<Daemon, Refusal> {
        Daemon::serving(build, home, tasks.map_or(Serves::Company, Serves::Copy))
    }

    /// The daemon that `serves` one store, from the main checkout `build` lies in. For a copy of a store it keeps all it
    /// keeps under `home`.
    pub fn serving(build: &Build, home: Home, serves: Serves) -> Result<Daemon, Refusal> {
        let kind = match serves.copy() {
            None => StoreKind::Company,
            Some(_) => StoreKind::Copy(&home),
        };
        let home = Daemon::home_of(kind)?;
        let settings =
            Settings::of(build).map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let main = crate::Company::main_checkout_of(build)?;
        let store = match serves.copy() {
            Some(tasks) => {
                Store::branch(tasks.to_owned(), Writers::Any, System::default())
            }
            None => {
                Store::company(&main, &settings.now().config.approvals, System::default())
            }
        };
        let store = store.applying();
        let id = StoreId::of(store.root())
            .map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let socket = Socket::of(&id, kind)
            .map_err(|e| Refusal::new(format!("co daemon: {e}")))?
            .path()
            .to_owned();
        let store = Arc::new(if serves == Serves::Company {
            let program = env::current_exe().map_err(|e| {
                Refusal::new(format!("co daemon: this binary's path: {e}"))
            })?;
            store.publishing(Spawn::new(program, Logs::of(&home, &id).daemon))
        } else {
            store
        });
        let reader = FreeFunctionsArgs::reader()
            .map_err(|e| Refusal::new(format!("co daemon: this binary's path: {e}")))?;
        let kept_runs = KeptChecksArgs::runs()
            .map_err(|e| Refusal::new(format!("co daemon: this binary's path: {e}")))?;
        let state = home.state_dir(&id);
        let guests = FreeFunctionsArgs::guests(state.join("guests"))
            .map_err(|e| Refusal::new(format!("co daemon: this binary's path: {e}")))?;
        let forks = Arc::<Forks>::default();
        let copies = Arc::new(Copies::of(Mirrors {
            folder: StateCopies::of(state.clone()).at(CopyUse::Compares),
            source: serves.source(build.fetches_as(), &home),
            forks: Arc::clone(&forks),
        }));
        let known =
            Known::new(state).compared_by(Arc::clone(&copies) as Arc<dyn TellsCompares>);
        let (refused, asked) = (Refused::logged(), Counts::default());
        let parts = Parts::of(match serves {
            Serves::Company => PartsOf::Company {
                main: Build::at(main.join(BUILD)),
                own: build.clone(),
            },
            Serves::Copy(_) => PartsOf::Copy(build.clone()),
            Serves::Rehearsal(_) => PartsOf::Rehearsal(Build::at(main.join(BUILD))),
        });
        let github = Arc::new(serves.github(
            &main,
            GitHubParts {
                watched: &parts.watched,
                refused: &refused,
                asked: &asked,
                copies: &copies,
            },
        ));
        let carry = KeptCarry::new(github, known.clone(), Carry::monotonic())
            .told_by(parts.hooks())
            .looking(parts.second_look.clone());
        Ok(Daemon {
            known,
            forks,
            linter: Linter {
                copies,
                reader,
                guests: Arc::new(guests),
                state: home.state_dir(&id),
                build: build.clone(),
            },
            refused,
            asked,
            carry: Arc::new(carry),
            stages: LiveStages::default(),
            own_runs: Arc::new(OwnRuns::of(home.clone())),
            live_checks: LiveChecks::default(),
            head_looks: HeadLooks::default(),
            kept_runs: Arc::new(kept_runs),
            home,
            socket,
            build: build.clone(),
            settings,
            store,
            id,
            parts: Arc::new(parts),
            stamps: Arc::new(Stamps::of(main.join(CLAUDE_SETTINGS))),
            main,
            rings: serves == Serves::Company,
            serves,
        })
    }

    /// The same daemon, which rings and wakes the members of its home, over a copy too.
    pub fn ringing(self) -> Daemon {
        Daemon {
            rings: true,
            ..self
        }
    }

    /// Takes the mailroom's writer lock, then binds the socket; [`Started::serve`] opens or starts the log. A second
    /// daemon of the store is refused before it touches either, so it can neither cut the running daemon's log nor
    /// replace its socket.
    pub fn start(&self) -> Result<Started, Refusal> {
        self.start_as(Daemon::writer(&self.folder())?)
    }

    /// [`Daemon::start`] by who holds the lock already.
    fn start_as(&self, writer: Writer) -> Result<Started, Refusal> {
        let began = Instant::now();
        if let Err(error) = OpenFiles::raise() {
            tracing::warn!(%error, "co daemon: the limit of open files stays as it was");
        }
        System::tell_ended(Work::ended);
        System::count_beside(Part::counts_beside);
        let room = Arc::new(Room::opening());
        let called =
            called::names().map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
        let kept = Arc::new(
            KeptStaff::of(Arc::clone(self.store.reading())).calling(called.clone()),
        );
        let (arriving, arrived) = mpsc::sync_channel(1);
        let (missing, missed) = mpsc::sync_channel(1);
        let docker = self.docker(&room, &kept)?;
        let common = Common::of(self, Arc::clone(&room), kept, docker.as_ref())?;
        let chat = (self.serves == Serves::Company)
            .then(|| self.chat(common.now(), Arc::clone(&common.words)));
        let chat = chat.map(|tasks| Chat {
            rules: Arc::new(TellsRules(Merged::of(
                Env::current(),
                self.main.clone(),
                RULES,
            ))),
            shelf: Arc::new(TellsShelf::of(
                Arc::clone(&tasks.settings),
                common.slack_sources(),
                Arc::new(common.released()),
                Arc::new(SystemClock),
            )),
            tasks,
        });
        let handlers = chat.as_ref().map(|chat| chat.handlers(&common.identify));
        let (server, tended) =
            common.server(arriving, missing, handlers.unwrap_or_default())?;
        let moves = Moves::start(Arc::clone(&room), self.sources()?).map_err(|e| {
            Refusal::new(format!(
                "co daemon: what follows the company's changes: {e}"
            ))
        })?;
        let listener = Listening {
            command: "co daemon",
            another: "another daemon",
            socket: self.socket(),
        }
        .bind()?;
        let runs = common.runs_told();
        let slack = chat.map(|chat| self.slack_door(chat)).transpose()?;
        let sends = self.sends(&common.room, &common.staff, Arc::clone(&common.clock));
        let calls = self.calls_door(&common, sends)?;
        // Behind each bind: a daemon that is refused its socket ran no duty, and who sees what a duty wrote is answered.
        let duties = Starting::over(&common)?;
        tracing::debug!(
            "co daemon: bound {} ms after its start",
            began.elapsed().as_millis()
        );
        Ok(Started {
            server: Arc::new(server),
            slack,
            calls,
            words: common.words,
            log: Log {
                folder: self.folder(),
                store: Arc::clone(&self.store),
            },
            listener,
            socket: self.socket(),
            writer,
            duties,
            ringer: common.ringer,
            docker,
            moves,
            runs,
            hearing: common.hearing,
            reads: self.reads(),
            tally: common.tally,
            prices: self.parts.prices.clone(),
            missed: self.missed(Signals { arrived, missed }),
            tended,
        })
    }

    /// The tasks from the chat, for the company as it is `now`.
    fn chat(&self, now: Now, words: Arc<Words>) -> Arc<ChatTasks> {
        Arc::new(ChatTasks {
            file: Arc::clone(&now.chat),
            words,
            settings: Arc::new(Merged::of(Env::current(), self.main.clone(), SETTINGS)),
            tables: self.settings.clone(),
            now,
            clock: Arc::new(SystemClock),
        })
    }

    /// The door to the other machine; none but in the company's own daemon.
    fn calls_door(
        &self,
        common: &Common,
        sends: WatcherSends,
    ) -> Result<Option<(Calls, UnixListener)>, Refusal> {
        if self.serves != Serves::Company {
            return Ok(None);
        }
        let program = env::current_exe()
            .map_err(|e| Refusal::new(format!("co daemon: this binary's path: {e}")))?;
        let compiler = Arc::clone(&common.compiler);
        let calls = Calls {
            refusals: Refusals {
                sends,
                told: AtomicBool::new(false),
            },
            installed: Installed {
                identify: Arc::clone(&common.identify),
            },
            program,
            brings: Arc::new(move |co| compiler.brings(co)),
        };
        let listener = Listening {
            command: "co daemon",
            another: "another daemon",
            socket: Calls::socket(&self.home, &self.id),
        }
        .bind()?;
        let begun = Arc::clone(&common.compiler).begins();
        begun.map_err(|e| {
            Refusal::new(format!("co daemon: what brings the program there: {e}"))
        })?;
        Ok(Some((calls, listener)))
    }

    /// The door of the company's application in Slack, bound beside the daemon's socket.
    fn slack_door(&self, chat: Chat) -> Result<SlackDoor, Refusal> {
        let Chat {
            rules,
            shelf,
            tasks,
        } = chat;
        let handlers = [
            kept(TellsSettings(Arc::clone(&tasks.settings))),
            kept(rules),
            kept(shelf),
            kept(TakesTasks(Arc::clone(&tasks))),
            kept(TakesQuestions(Arc::clone(&tasks))),
            kept(CancelsTasks(Arc::clone(&tasks))),
            kept(TellsForgotten(Arc::clone(&tasks))),
            kept(TellsWhichForgotten(Arc::clone(&tasks))),
            kept(TellsForgottenTalk(Arc::clone(&tasks))),
            kept(TellsNews(Arc::clone(&tasks))),
        ];
        let server = Server::of(handlers, DOOR)
            .map_err(|e| Refusal::new(format!("co daemon: {e}")))?;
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
    /// reopening recorded in its tasks. `complete` hears of each request whose reviews are all in.
    /// It reads the tasks and the roster through `staff`, the copy every other route reads.
    fn notices(
        &self,
        room: &Arc<Room>,
        staff: Arc<KeptStaff>,
        checks: Arc<HeadChecks<Gh>>,
        complete: Arc<dyn HearsComplete>,
    ) -> Result<Notices, Refusal> {
        let clock = Arc::new(SystemClock);
        let reach = Arc::new(Wakeable {
            processes: Arc::new(Machine::of(
                self.home.clone(),
                Arc::clone(&staff),
                clock.clone(),
            )),
            ringer: RingState::file(&self.home),
        });
        let unlinked = Unlinked {
            reviews: self.reviews(room, &staff),
            reports: self.reports(room, &staff, clock.clone())?,
            mains: self.parts.watched.clone(),
        };
        let sends = self.sends(room, &staff, clock.clone());
        let settles = Arc::new(RoomNotices {
            room: Arc::clone(room),
            clock: clock.clone(),
        });
        let records = self.records(room);
        let ports = GitHubPorts {
            reads: WorkerReads {
                staff,
                plans: Arc::clone(self.store.reading()),
                checks,
                settings: self.settings.clone(),
                build: self.build.clone(),
                reach,
                carry: Arc::clone(&self.carry),
                yes: self.yes(),
                clock,
            },
            ledgers: Ledgers {
                notices: Arc::new(sends),
                settles,
                records,
                complete,
                untold: self.home.state_dir(&self.id).join(UNTOLD),
            },
            unlinked,
        };
        Notices::start(ports, &self.home).map_err(|e| {
            Refusal::new(format!(
                "co daemon: the watch.github worker did not start: {e}"
            ))
        })
    }

    /// What makes the review tasks of the requests that people open.
    pub(crate) fn theirs(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
    ) -> TheirRequests {
        TheirRequests {
            opens: Arc::new(self.settles(room)),
            staff: Arc::clone(staff),
            room: Arc::clone(room),
            settings: self.settings.clone(),
            standing: self.parts.reviews.clone(),
        }
    }

    /// Where the state of a linked PR on GitHub is recorded in its tasks, and the task of a person's request is opened.
    fn settles(&self, room: &Arc<Room>) -> StoreSettles {
        StoreSettles {
            settings: self.settings.clone(),
            store: Arc::clone(&self.store),
            room: Arc::clone(room),
        }
    }

    /// Where the state of a linked PR on GitHub is recorded in its tasks.
    pub(crate) fn records(&self, room: &Arc<Room>) -> Arc<dyn TaskSettles> {
        Arc::new(self.settles(room))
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
    fn reviews(&self, room: &Arc<Room>, staff: &Arc<KeptStaff>) -> Option<Reviews> {
        Some(Reviews {
            theirs: self.theirs(room, staff),
            task: self.parts.reviews.clone(),
            owners: self
                .parts
                .app
                .as_ref()?
                .installations
                .keys()
                .cloned()
                .collect(),
        })
    }

    /// The issues `issues.toml` has somebody told of; none where the daemon's parts have none.
    fn reports(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
        clock: Arc<SystemClock>,
    ) -> Result<Option<Reports>, Refusal> {
        if self.serves != Serves::Company {
            return Ok(None);
        }
        let sends = Arc::new(self.sends(room, staff, clock.clone()));
        let reader = ReportReader {
            runner: Arc::new(System::default()),
            program: self.home.claude(),
            env: Env::current(),
            folder: PathBuf::from("/"),
            prices: self.parts.prices.clone(),
        };
        Ok(Some(Reports {
            watched: self.parts.issues.clone(),
            reader,
            sends,
            clock,
        }))
    }

    /// The keeper of the machine Docker runs in, for the company's daemon alone: a test's copy of a store must stop
    /// nobody's. None without `docker.toml`.
    fn docker(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
    ) -> Result<Option<DockerKeep>, Refusal> {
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
            sends: self.sends(room, staff, clock.clone()),
            secrets: Arc::new(self.settings.clone()),
            clock,
        };
        let keep = DockerKeep::start(keeping);
        keep.map(Some).map_err(|e| {
            Refusal::new(format!("co daemon: the keeper of Docker's machine: {e}"))
        })
    }

    /// The watcher's own messages to an address, logged in `room` and resolved by `staff`, the copy every route reads.
    fn sends(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
        clock: Arc<SystemClock>,
    ) -> WatcherSends {
        WatcherSends {
            room: Arc::clone(room),
            staff: Arc::<KeptStaff>::clone(staff),
            clock,
            settings: self.settings.clone(),
        }
    }

    /// The standing members with their state, their unread messages counted in `room`.
    fn standings(&self, room: &Arc<Room>) -> Standings {
        Standings {
            store: Arc::clone(self.store.reading()),
            room: Arc::clone(room),
            records: SessionRecords(self.home.claude_sessions()),
            wakes: Wakes::of(&self.home),
            launchers: Launchers::of(&self.home),
            started: StartedPrograms::of(&self.home.state_dir(&self.id)),
            settings: self.settings.clone(),
            stamps: Arc::clone(&self.stamps),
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
            journal: journal.map_err(|e| {
                Refusal::new(format!("co daemon: the store's journal: {e}"))
            })?,
            list: PageFile::path(&Build::at(self.main.join(BUILD))),
            quiet: self.quiet_file(),
            sessions: SessionRecords(self.home.claude_sessions()),
        })
    }

    /// The duty that offers the free rows and tells of those that wait no more, over `room` and the members of `kept`.
    pub fn resolved(
        &self,
        room: &Arc<Room>,
        kept: &Arc<KeptStaff>,
    ) -> Resolved<LiveOffers> {
        Resolved {
            store: Arc::clone(self.store.reading()),
            staff: Arc::clone(kept),
            settings: self.settings.clone(),
            room: Arc::clone(room),
            offers: self.offers(room, kept),
            co: self.home.co(),
            again: None,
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
    pub(crate) fn offers(&self, room: &Arc<Room>, kept: &Arc<KeptStaff>) -> LiveOffers {
        LiveOffers {
            looks: self.looks(room, &self.github(), Arc::clone(kept) as _),
            build: self.build.clone(),
            store: Arc::clone(&self.store),
            machine: self.machine(kept),
            co: self.home.co(),
            launchers: Launchers::of(&self.home),
        }
    }

    /// The sessions of this computer, for the members of `kept`.
    pub(crate) fn machine(&self, kept: &Arc<KeptStaff>) -> Machine {
        Machine::of(self.home.clone(), Arc::clone(kept), Arc::new(SystemClock))
    }

    /// The folders of the copies in the daemon's state.
    pub(crate) fn copies(&self) -> StateCopies {
        StateCopies::of(self.home.state_dir(&self.id))
    }

    /// The repositories that stand on this computer.
    pub(crate) fn here(&self) -> Here {
        Here {
            places: places().to_vec(),
        }
    }

    /// The copies of the repositories for `used`, signed in as the App where it is installed.
    pub fn mirrors(&self, used: CopyUse) -> Mirrors {
        Mirrors {
            folder: self.copies().at(used),
            source: self.serves.source(self.build.fetches_as(), &self.home),
            forks: Arc::clone(&self.forks),
        }
    }

    /// The judge of what the owner's page shows, over the main checkout's `page.toml` as it stands at each ask.
    fn screens(&self, staff: Arc<KeptStaff>, room: Arc<Room>) -> Arc<StoreScreens> {
        let build = Build::at(self.main.join(BUILD));
        Arc::new(StoreScreens::of(
            build,
            self.settings.clone(),
            staff,
            Arc::clone(self.store.reading()),
            room,
        ))
    }

    /// What hands out the App's tokens, to the callers that `identify` names in the log.
    pub fn tokens(&self, identify: Arc<dyn Identify>) -> Tokens {
        Tokens {
            mint: self.serves.app(&self.build),
            build: self.build.clone(),
            installed: Installed { identify },
            counts: self.asked.clone(),
        }
    }

    /// What hands out sessions of the company's AWS accounts, to the members that `identify` names; over a copy of the
    /// store it signs in nowhere.
    pub fn aws_sessions(
        &self,
        identify: Arc<dyn Identify>,
    ) -> AwsSessions<System, SystemClock> {
        AwsSessions {
            sessions: (self.serves == Serves::Company)
                .then(|| Sessions::of(System::default(), SystemClock)),
            main: self.main.clone(),
            env: Env::current(),
            installed: Installed { identify },
            read: LastRead::default(),
        }
    }

    /// What reads on the owner's login for the members that `identify` names; over a copy of the store it reads nothing.
    pub fn owners_reads(
        &self,
        identify: Arc<dyn Identify>,
    ) -> OwnersReads<Counting<System>, SystemClock> {
        let gh = Env::current().real_tool("gh", &self.main);
        let runner = Counting {
            runner: System::default(),
            counts: self.asked.clone(),
        };
        let gh = OwnersGh::of(runner, SystemClock, gh, self.home.path().to_owned());
        OwnersReads {
            gh: (self.serves == Serves::Company).then_some(gh),
            // A verdict waits for no limit of the App's.
            github: self
                .serves
                .github(&self.main, self.github_parts())
                .checked_by(self.checks_kept())
                .with_reserve(),
            compares: Arc::clone(&self.linter.copies) as Arc<dyn TellsCompares>,
            build: Build::at(self.main.join(BUILD)),
            installed: Installed { identify },
        }
    }

    fn github_parts(&self) -> GitHubParts<'_> {
        GitHubParts {
            watched: &self.parts.watched,
            refused: &self.refused,
            asked: &self.asked,
            copies: &self.linter.copies,
        }
    }

    /// GitHub, as what it serves may reach it; how the checks of a head stand is asked of those that it keeps.
    pub fn github(&self) -> Arc<Gh> {
        let github = self.serves.github(&self.main, self.github_parts());
        Arc::new(github.checked_by(self.checks_kept()))
    }

    /// How the checks of each head stand, kept over `room` for every client of GitHub from now on.
    fn keep_checks(&self, room: &Arc<Room>) -> Arc<HeadChecks<Gh>> {
        let github = self.serves.github(&self.main, self.github_parts());
        let checks = HeadChecks::of(Arc::new(github), Arc::clone(room));
        let checks = Arc::new(checks.told_by(self.parts.hooks()));
        self.live_checks.follow(Arc::clone(&checks));
        checks
    }

    fn checks_kept(&self) -> Arc<dyn TellsChecks> {
        Arc::new(self.live_checks.clone())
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
        let unread = |e: &dyn fmt::Display| {
            Refusal::new(format!("co daemon: {}: {e}", folder.display()))
        };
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
        let refused = |e: &dyn fmt::Display| {
            Refusal::new(format!("co daemon: the tasks branch's commit: {e}"))
        };
        let command = Command::git(["rev-parse", "--show-toplevel", "HEAD"], GIT)
            .cwd(root)
            .env(Env::current().real().for_repo());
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
