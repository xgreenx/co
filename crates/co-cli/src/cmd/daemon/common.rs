//! What the daemon's duties and routes share.

use std::{
    env,
    sync::{
        Arc,
        Mutex,
    },
};

use co_callers::Bounds;
use co_core::{
    Build,
    Env,
    LauncherRoots,
    Refusal,
    SessionRecords,
    System,
    SystemClock,
    company::{
        BOARD_ACCOUNTS,
        PROGRAM_REPOSITORY,
        REPOSITORY,
    },
};
use co_disk::RunLog;
use co_github::{
    Commit,
    Gh,
    KeptCarry,
};
use co_ledger::decisions::KeptLedger;
use co_messages::{
    answer::Identify,
    members::{
        KeptStaff,
        Walk,
    },
    messages::room::Room,
    msg::{
        asleep::Sleepers,
        delivered::Deliveries,
        due::Dues,
        question::{
            Deciding,
            Questioning,
        },
        traffic::Carried,
    },
    send::Sending,
    underway::Underway,
    word::Words,
};
use co_page::{
    disk::{
        DiskLooker,
        DiskLooks,
    },
    seen::Seen,
    written::Written,
};
use co_run::{
    Calls,
    GITHUB,
    Runs,
};
use co_store::roster::{
    Callers,
    StartedPrograms,
};
use co_usage::{
    Places,
    Tally,
};
use co_watch::{
    appapprovals::ApprovalNews,
    callersindex::{
        IndexHeard,
        IndexNews,
    },
    calls::{
        CallBoard,
        CallNews,
        KnowsIdle,
    },
    conflicts::{
        ConflictNews,
        ConflictsHeard,
    },
    conversations::stirs::Stirs,
    coworkers::CoworkerNews,
    crowded::{
        Crowd,
        OpenPulls,
    },
    deploys::{
        Heard,
        RunNews,
    },
    dockerkeep::{
        DockerDesk,
        DockerHeard,
        DockerKeep,
    },
    duty::news::{
        Bell,
        BellNews,
    },
    fencetests::ChecksNews,
    followmain::MainNews,
    headchecks::HeadChecks,
    hook::GitHubSettlements,
    hostedends::HostedNews,
    mergelooks::MergeLooks,
    offers::OfferNews,
    openchanges::OpenChanges,
    placeline::PlaceLine,
    program::{
        Built,
        Program,
    },
    rowruns::RowRuns,
    standings::OpenRequests,
    train::TrainNews,
    turns::TurnServed,
    unnamed::StoreScreens,
    waiting::Waiting,
};

use super::{
    BUILD,
    Daemon,
    compiler::{
        Carried as Lints,
        OwnCompiler,
        away::AwayCompiler,
    },
    copies::CopyUse,
    deciding::LedgerDecides,
    described::{
        Memories,
        Nearby,
    },
    exchanging::{
        ChatProcesses,
        IdleChats,
    },
    hearing::StoreHearing,
    now::Now,
    opening::{
        OwnSeat,
        WithOwnSeat,
    },
    pressing::LiveLines,
    readies::Readies,
    removable::LockedPaths,
    ringer::OwnRinger,
};
use crate::{
    cmd::{
        slack::handed::HandedFile,
        toolchain::OwnToolchains,
        update::{
            BUILDS,
            fetch::Release,
        },
    },
    provenance::{
        self,
        Provenance,
    },
};

/// What the daemon's duties and routes share, built once: one room, one read of the staff and one clock, and what the
/// routes hear for the duties.
pub struct Common<'d> {
    /// Whose parts share it.
    pub daemon: &'d Daemon,
    /// The messages.
    pub room: Arc<Room>,
    /// The machine's disk: one for the page's look, for the press that deletes and for a run without a press, so that no
    /// two of them go on at once.
    pub disk: DiskLooks,
    /// The store's one fold of the members and their plans.
    pub staff: Arc<KeptStaff>,
    /// What the routes read GitHub through.
    pub github: Arc<Gh>,
    /// Which commits of co's code this program holds; none for a development build.
    pub program: Option<Arc<dyn Program>>,
    /// The time.
    pub clock: Arc<SystemClock>,
    /// What names the member behind a request.
    pub identify: Arc<dyn Identify>,
    /// The member in whose place the daemon runs a command.
    pub own_seat: OwnSeat,
    /// Whose session runs a process.
    pub callers: Callers,
    /// What each session was delivered and may not have read.
    pub deliveries: Arc<Deliveries>,
    /// The judgements of members' stops.
    pub hearing: Arc<StoreHearing>,
    /// Which members sleep.
    pub sleepers: Sleepers,
    /// What rings and wakes the members; none for a daemon that does not.
    pub ringer: Option<OwnRinger>,
    /// What the routes have read of GitHub to tell which earlier verdicts count.
    pub carry: Arc<KeptCarry>,
    /// The judge of what the owner's page shows.
    pub screens: Arc<StoreScreens>,
    /// The owner's words from the page.
    pub words: Arc<Words>,
    /// What came from the chat.
    pub chat: Arc<HandedFile>,
    /// How far the owner read the talk of each task.
    pub seen: Arc<Seen>,
    /// When the lines of the plans were written.
    pub written: Arc<Written>,
    /// The decisions, as the page reads them.
    pub ledger: Arc<KeptLedger>,
    /// Who wrote to whom, as the page shows it.
    pub carried: Arc<Carried>,
    /// The texts of the memory, by what each is for.
    pub nearby: Arc<Nearby>,
    /// What GitHub last told of the open requests.
    pub standings: Arc<OpenRequests>,
    /// Tells those, and the open changes of the repositories of this computer.
    pub open_changes: Arc<OpenChanges>,
    /// Whose index is built next.
    pub turns: Arc<TurnServed>,
    /// How the checks of each request stand.
    pub checks: Arc<HeadChecks<Gh>>,
    /// What GitHub last told of all that can wait on the owner.
    pub waiting: Arc<Waiting>,
    /// The tokens each task used.
    pub tally: Arc<Tally>,
    /// What hears of the runs of the workflows that deploy something.
    pub runs: Arc<RunNews>,
    /// What it heard, for the duty.
    pub runs_heard: Heard,
    /// Those that go on.
    pub underway: Arc<Underway>,
    /// What hears of a push to a base and of a pull request.
    pub conflicts: Arc<ConflictNews>,
    /// What it heard, for the duty.
    pub conflicts_heard: ConflictsHeard,
    /// What hears of a run that made an index of callers.
    pub indexes: Arc<IndexNews>,
    /// What it heard, for the duty.
    pub indexes_heard: IndexHeard,
    /// What makes those indexes, for the duty and for what is about to be pushed.
    pub compiler: Arc<AwayCompiler>,
    /// What hears that GitHub ended the tests of a run on its Mac; none where the queue's folder can't be had.
    pub hosted: Option<Arc<HostedNews>>,
    /// What it heard, for the duty.
    pub hosted_heard: Option<BellNews>,
    /// What hears of a release's workflow and of a push that may name another version.
    pub train: Arc<TrainNews>,
    /// What it heard, for the duty.
    pub train_heard: BellNews,
    /// What hears that the checks of a commit on `co`'s main ended.
    pub proven: Arc<ChecksNews>,
    /// What it heard, for the duty.
    pub proven_heard: BellNews,
    /// What hears of a push to main of the company's repository.
    pub main: Arc<MainNews>,
    /// What it heard, for the duty.
    pub main_heard: BellNews,
    /// Rings when a chat's next piece begins, whose conversation is exchanged.
    pub next: Bell,
    /// What it heard, for the duty.
    pub next_heard: BellNews,
    /// What hears of a pull request with a merge line, and what puts a merge on the owner's list.
    pub offers: OfferNews,
    /// The same for the lines that merge by themselves: each duty takes what it hears.
    pub merges: OfferNews,
    /// What hears of a push to a pull request and of a person's review.
    pub approvals: ApprovalNews,
    /// What hears of anything that happens to a request, for what coworkers are owed there.
    pub coworkers: CoworkerNews,
    /// What keeps each request from merging by itself, as it was judged last.
    pub merge_looks: MergeLooks<LiveLines>,
    /// What hears of the requests whose reviewers are called.
    pub calls: CallNews,
    /// In whose chat a review is opened, as the calls and a turn that ends ask it.
    pub idle: Arc<dyn KnowsIdle>,
    /// Their open seats, by which an ask by hand is refused.
    pub board: CallBoard,
    /// Held while who runs which action is read, by [`Runs::turn`](co_messages::msg::runs::Runs::turn).
    pub runs_turn: Arc<Mutex<()>>,
    /// The judge of how many requests are open, for who opens one more and for the duty.
    pub crowd: Arc<Crowd<Gh>>,
    /// When the runs of each row waited and went.
    pub row_runs: Arc<RowRuns>,
    /// Where members ask for Docker's machine; none where no settings describe one.
    pub docker: Option<DockerDesk>,
    /// What is heard of Docker; none without its keeper.
    pub docker_heard: Option<DockerHeard>,
}

impl<'d> Common<'d> {
    /// What the parts of `daemon` share over `room` and the members of `staff`, with the machine that `docker` keeps.
    pub fn of(
        daemon: &'d Daemon,
        room: Arc<Room>,
        staff: Arc<KeptStaff>,
        docker: Option<&DockerKeep>,
    ) -> Result<Common<'d>, Refusal> {
        let screens = daemon.screens(Arc::clone(&staff), Arc::clone(&room));
        let places = Places::of(
            &daemon.home,
            &daemon.main,
            daemon.folder(),
            &daemon.home.state_dir(&daemon.id),
            &daemon.home.members_dir(&daemon.id),
        );
        let tally = Tally::new(
            places,
            Arc::clone(daemon.store.reading()) as Arc<_>,
            daemon.parts.prices.clone(),
        );
        let underway = Arc::new(Underway::of(Arc::clone(&room)));
        let (runs, runs_heard) =
            RunNews::of(daemon.parts.deploys.clone(), Arc::clone(&underway));
        let (conflicts, conflicts_heard) = ConflictNews::of();
        let (train, train_heard) = TrainNews::of(
            PROGRAM_REPOSITORY.parse()?,
            (Release::workflow(), Commit::checks()),
            REPOSITORY.parse()?,
        );
        let (proven, proven_heard) =
            ChecksNews::of(PROGRAM_REPOSITORY.parse()?, Commit::checks());
        let (main, main_heard) = MainNews::of(REPOSITORY.parse()?);
        let (next, next_heard) = Bell::hung();
        let clock = Arc::new(SystemClock);
        let line = Arc::new(PlaceLine::open(
            daemon.home.state_dir(&daemon.id).join(PlaceLine::FILE),
            Arc::clone(&room),
            clock.clone(),
        )?);
        let (indexes, indexes_heard) = IndexNews::of(Arc::clone(&room), line.bell());
        let github = daemon.github();
        let sleepers = Sleepers::of(
            Arc::clone(&room),
            Arc::new(daemon.looks(&room, &github, Arc::clone(&staff) as _)),
        );
        let hearing = StoreHearing::of(&daemon.home, Arc::clone(&staff), clock.clone())
            .keeping(daemon.saved_reads())
            .knowing(sleepers.clone());
        let dues = Dues {
            room: Arc::clone(&room),
            staff: Arc::clone(&staff) as _,
            sleepers: sleepers.clone(),
            clock: clock.clone(),
        };
        let ringer = OwnRinger::of(daemon, &staff, dues);
        let own_seat = OwnSeat::default();
        let callers = Callers {
            records: SessionRecords(daemon.home.claude_sessions()),
            launchers: LauncherRoots::of(&daemon.home, Arc::new(System::default())),
            started: Some(StartedPrograms::of(&daemon.home.state_dir(&daemon.id))),
        };
        let deliveries = Deliveries::open(
            daemon.home.state_dir(&daemon.id).join(Deliveries::FILE),
            daemon.home.claude_projects(),
        );
        let chat = Arc::new(HandedFile::of(&daemon.home.state_dir(&daemon.id)));
        let folder = daemon.home.words_dir(&daemon.id);
        let seen = Seen::open(&folder, Arc::clone(&room), clock.clone());
        let words = Words::open(
            &folder,
            Arc::new(Now {
                room: Arc::clone(&room),
                staff: Arc::clone(&staff),
                settings: daemon.settings.clone(),
                build: daemon.build.clone(),
                chat: Arc::clone(&chat),
            }),
            daemon.settings.clone(),
            clock.clone(),
        );
        let carried = Carried {
            room: Arc::clone(&room),
            staff: staff.clone(),
            works: staff.clone(),
            screens: screens.clone(),
            clock: clock.clone(),
            judged: Mutex::default(),
        };
        let board = CallBoard::of(daemon.parts.waits.clone());
        let standings = Arc::new(OpenRequests::of(Arc::clone(&room)));
        let merge_looks = daemon.merge_looks(&room, &staff, &standings)?;
        let open_changes = Arc::new(OpenChanges {
            requests: Arc::clone(&standings),
            staff: Arc::clone(&staff),
            here: daemon.here(),
        });
        let checks = daemon.keep_checks(&room);
        let queue = Runs::home(&daemon.home)
            .inspect_err(|error| {
                tracing::error!(%error, "co daemon: no run tells of the time of its row, or keeps the place of its draft");
            })
            .ok();
        let calls = CallNews::of(Arc::clone(&room));
        let hearing = Arc::new(hearing);
        let looks_again = calls.clone();
        let stirs = Stirs::of(SessionRecords(daemon.home.claude_sessions()), move || {
            looks_again.all()
        });
        let stirs = stirs.map_err(|error| {
            Refusal::new(format!(
                "co daemon: nothing tells the calls of a chat's rest: {error}"
            ))
        })?;
        let idle = IdleChats {
            looks: daemon.looks(&room, &github, Arc::clone(&staff) as _),
            processes: ChatProcesses {
                hearing: Arc::clone(&hearing),
                home: daemon.home.clone(),
            },
            stirs,
        };
        let crowd = Crowd {
            build: Build::at(daemon.main.join(BUILD)),
            staff: Arc::clone(&staff),
            store: Arc::clone(daemon.store.reading()),
            pulls: Arc::new(OpenPulls::of(github.clone())),
            checks: Arc::clone(&checks),
            board: board.clone(),
            standings: Arc::clone(&standings),
            line,
            secrets: Arc::new(daemon.settings.clone()),
            clock: clock.clone(),
            runs: queue.clone(),
            marks: Arc::new(Readies::of(daemon, &github, &standings)),
        };
        let (hosted, hosted_heard) = queue.clone().map(HostedNews::of).unzip();
        let built = Provenance::here().commit().map(
            |commit| -> Result<Arc<dyn Program>, Refusal> {
                let copies = daemon.mirrors(CopyUse::Programs);
                Ok(Arc::new(Built::at(
                    PROGRAM_REPOSITORY.parse()?,
                    commit,
                    copies,
                )))
            },
        );
        let desk = docker.map(DockerKeep::desk);
        let disk = DiskLooks::of(DiskLooker {
            build: daemon.build.clone(),
            home: daemon.home.path().to_owned(),
            runner: Arc::new(System::default()),
            clock: clock.clone(),
            room: Arc::clone(&room),
            store: Arc::clone(daemon.store.reading()),
            log: daemon.home.state_dir(&daemon.id).join(RunLog::FILE),
            screens: screens.clone(),
            docker: desk.clone().map(|desk| Arc::new(desk) as _),
            closes: Arc::new(LockedPaths {
                build: daemon.build.clone(),
                home: daemon.home.path().to_owned(),
            }),
        });
        let ledger = Arc::new(KeptLedger::of(Arc::clone(daemon.store.reading())));
        let nearby = Nearby {
            memories: Memories {
                store: Arc::clone(daemon.store.reading()),
                ledger: Arc::clone(&ledger),
                build: daemon.build.clone(),
                home: daemon.home.clone(),
            },
            state: daemon.home.state_dir(&daemon.id),
        };
        Ok(Common {
            runs_turn: Arc::default(),
            waiting: Arc::new(Waiting::of(
                &BOARD_ACCOUNTS,
                Arc::clone(&room),
                Arc::clone(&standings),
            )),
            program: built.transpose()?,
            carried: Arc::new(carried),
            turns: Arc::new(TurnServed {
                state: daemon.linter.state.clone(),
                reviewed: Arc::clone(&open_changes) as _,
                here: daemon.here(),
                writes: Mutex::default(),
            }),
            open_changes,
            standings,
            checks,
            words: Arc::new(words),
            chat,
            seen: Arc::new(seen),
            written: Arc::default(),
            nearby: Arc::new(nearby),
            ledger,
            tally: Arc::new(tally),
            identify: Arc::new(WithOwnSeat {
                seat: own_seat.clone(),
                others: Arc::new(Walk::of(callers.clone(), staff.clone())),
            }),
            own_seat,
            callers,
            deliveries: Arc::new(deliveries),
            runs: Arc::new(runs),
            runs_heard,
            underway,
            conflicts: Arc::new(conflicts),
            conflicts_heard,
            indexes: Arc::new(indexes),
            indexes_heard,
            compiler: Arc::new(AwayCompiler {
                own: OwnCompiler {
                    folder: daemon.home.state_dir(&daemon.id).join("compiled"),
                    program: env::current_exe().map_err(|error| {
                        Refusal::new(format!("this program: {error}"))
                    })?,
                    clippy: Lints::OURS,
                    toolchains: OwnToolchains::of(&daemon.home.work().join(BUILDS)),
                    home: daemon.home.clone(),
                    build: daemon.build.clone(),
                    hooks: daemon.parts.hooks(),
                    here: daemon.here(),
                    env: Env::current(),
                    laying: Mutex::default(),
                    open: Mutex::default(),
                    longest: None,
                    most: Bounds::default().folder,
                },
                // Without the folder that keeps what was searched, nothing leaves.
                co: queue.as_ref().and_then(|_| provenance::whole_commit()),
                source: daemon.mirrors(CopyUse::Programs),
                calls: Calls::of,
                github: GITHUB.to_owned(),
                searched: queue.as_ref().map(Runs::searched).unwrap_or_default(),
                state: daemon.linter.state.clone(),
                building: Mutex::default(),
                under_way: Mutex::default(),
            }),
            hosted: hosted.map(Arc::new),
            hosted_heard,
            train: Arc::new(train),
            train_heard,
            proven: Arc::new(proven),
            proven_heard,
            main: Arc::new(main),
            main_heard,
            next,
            next_heard,
            offers: OfferNews::of(Arc::clone(&room)),
            merges: OfferNews::of(Arc::clone(&room)),
            approvals: ApprovalNews::of(Arc::clone(&room)),
            coworkers: CoworkerNews::of(Arc::clone(&room)),
            merge_looks,
            calls,
            idle: Arc::new(idle),
            board,
            crowd: Arc::new(crowd),
            row_runs: Arc::new(RowRuns::of(queue)),
            docker: desk,
            docker_heard: docker.map(DockerKeep::heard),
            room,
            staff,
            carry: Arc::clone(&daemon.carry),
            github,
            clock,
            hearing,
            sleepers,
            ringer,
            screens,
            disk,
            daemon,
        })
    }

    /// The company as it stands, for what somebody names in it.
    pub fn now(&self) -> Now {
        Now {
            room: Arc::clone(&self.room),
            staff: Arc::clone(&self.staff),
            settings: self.daemon.settings.clone(),
            build: self.daemon.build.clone(),
            chat: Arc::clone(&self.chat),
        }
    }

    /// What answers on the tasks' questions, by the members and by the owner.
    pub fn questioning(&self) -> Questioning {
        let decides = LedgerDecides {
            store: Arc::clone(&self.daemon.store),
            settings: self.daemon.settings.clone(),
            build: self.daemon.build.clone(),
        };
        Questioning {
            sending: self.sending(),
            store: Arc::clone(self.daemon.store.reading()),
            build: self.daemon.build.clone(),
            deciding: Arc::new(Deciding::by(Arc::new(decides), Arc::clone(&self.words))),
            ledger: Arc::clone(&self.ledger),
        }
    }

    /// What sends the members' messages.
    pub fn sending(&self) -> Sending {
        Sending {
            room: self.room.clone(),
            staff: self.staff.clone(),
            secrets: Arc::new(self.daemon.settings.clone()),
            settlements: Arc::new(GitHubSettlements(self.github.clone())),
            hearing: self.hearing.clone(),
            clock: self.clock.clone(),
            settings: self.daemon.settings.clone(),
        }
    }
}
