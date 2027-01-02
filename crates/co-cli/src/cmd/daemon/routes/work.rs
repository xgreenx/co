//! What a member does next, and how its requests stand.

use std::sync::{
    Arc,
    Mutex,
    atomic::AtomicUsize,
};

use co_core::{
    Env,
    company::REPOSITORY,
};
use co_github::GitHub;
use co_ledger::decisions::KeptLedger;
use co_messages::answer::Served;
use co_review::{
    at_rest::{
        EachMovesRoute,
        MovesRoute,
    },
    free::FreeRoute,
    leftover::FindingsRowRoute,
    merge::FilesRoute,
    settled::SettledStates,
    state::{
        BriefsRoute,
        OpenRequestsRoute,
        StateRoute,
    },
};
use co_store::roster::StartedPrograms;
use co_watch::{
    alsochanged::AlsoChangedRoute,
    callersindex::Reviewed,
    clonetexts::TextsServed,
    conflicts::given::{
        GivenRoute,
        Givens,
    },
    crowded::{
        ApartRoute,
        CrowdRoute,
        FirstRoute,
        FitsRoute,
        PlaceRoute,
        ThroughRoute,
    },
    duty::Records,
    lints::{
        BelowServed,
        KeptServed,
        LintsServed,
    },
    next::{
        NextRoute,
        Nexts,
    },
    pointed::PointServed,
    pushed::{
        ClippyServed,
        PushBuilds,
    },
    turns::MergeTurnServed,
};

use super::Handlers;
use crate::cmd::{
    daemon::{
        Daemon,
        common::Common,
        copies::CopyUse,
        duties::leftover::LiveLeftover,
        exchanging::ChatProcesses,
        footprint::TellsMemory,
        free::{
            AlsoChanges,
            EachChat,
            EachDoing,
            Free,
        },
        fresh::Freshness,
        moving::OwnMoves,
        news::News,
        opening::{
            Reader,
            TakesReviews,
        },
        pieces::Pieces,
        questions::Questions,
        relaying::Relaying,
        rests::Rests,
        starts::Starts,
        states::{
            FilesAtMerge,
            States,
        },
        writes::Writes,
    },
    settings::kept::KeptChecks,
};

impl Common<'_> {
    /// Tells where a request stands.
    pub(crate) fn states(&self) -> States {
        let Daemon { home, id, .. } = self.daemon;
        let staff = Arc::clone(&self.staff) as _;
        States {
            looks: self.daemon.looks(&self.room, &self.github, staff),
            standings: Arc::clone(&self.standings),
            settled: SettledStates(home.state_dir(id).join("merged")),
            movers: Arc::new(self.merge_looks.clone()),
        }
    }

    /// Opens reviews as their readers would take them.
    pub(crate) fn takes_reviews(&self) -> TakesReviews {
        TakesReviews {
            seats: self.seat_takes(),
            runs: self.runs_told(),
            reader: Reader {
                store: Arc::clone(&self.daemon.store),
                build: self.daemon.build.clone(),
                env: Env::current(),
                copies: self.daemon.mirrors(CopyUse::Callers),
            },
            seat: self.own_seat.clone(),
        }
    }

    /// Tells what each chat holds.
    pub(crate) fn chats(&self) -> EachChat {
        let staff = Arc::clone(&self.staff) as _;
        EachChat {
            looks: self.daemon.looks(&self.room, &self.github, staff),
        }
    }

    /// Tells the questions that nobody works on, and gives one to a member that takes it on.
    fn unanswered(&self) -> Questions {
        let staff = Arc::clone(&self.staff) as _;
        Questions {
            looks: self.daemon.looks(&self.room, &self.github, staff),
            board: self.board.clone(),
            store: Arc::clone(&self.daemon.store),
            identify: self.identify.clone(),
            exchanges: (self.daemon.home.clone(), self.daemon.id.clone()),
            build: self.daemon.build.clone(),
        }
    }

    /// Tells what waits on a member.
    pub(crate) fn nexts(&self) -> Nexts {
        let Daemon {
            home, store, id, ..
        } = self.daemon;
        let reading = self.reading();
        let questioning = self.questioning();
        Nexts {
            store: Arc::clone(store.reading()),
            staff: Arc::clone(&self.staff),
            settings: self.daemon.settings.clone(),
            standings: Arc::clone(&self.standings),
            movers: Arc::new(self.merge_looks.clone()),
            holds: Arc::new(self.sending()),
            items: Arc::new(reading.clone()),
            questions: Arc::new(questioning.clone()),
            raised: Arc::new(questioning),
            ledger: KeptLedger::of(Arc::clone(store.reading())),
            taken: Arc::new(reading),
            unanswered: Arc::new(self.unanswered()),
            records: Records::of(home, id),
        }
    }

    /// The handlers of a member's next piece, its rest and its news, of where a request stands, and of the
    /// App's tokens for its calls.
    pub fn work(&self) -> Handlers {
        let Daemon {
            home, store, id, ..
        } = self.daemon;
        let identify = &self.identify;
        let moving = self.daemon.moving(&self.room);
        let looks = || {
            let staff = Arc::clone(&self.staff) as _;
            self.daemon.looks(&self.room, &self.github, staff)
        };
        let pieces = Pieces {
            looks: looks(),
            store: Arc::clone(&self.daemon.store),
            moving: moving.clone(),
            identify: identify.clone(),
            on_the_way: Mutex::default(),
        };
        let free = Free {
            looks: looks(),
            moving: moving.clone(),
        };
        let moves = OwnMoves {
            store: Arc::clone(&self.daemon.store),
            moving: moving.clone(),
        };
        let doing = EachDoing { looks: looks() };
        let also = AlsoChanges {
            looks: looks(),
            standings: Arc::clone(&self.standings),
            state: home.state_dir(id),
        };
        let states = self.states();
        let files = FilesAtMerge {
            checks: KeptChecks {
                repository: REPOSITORY.to_string(),
                checkout: self.daemon.main.clone(),
                home: home.clone(),
                staff: Arc::clone(&self.daemon.store) as _,
                kept: Mutex::default(),
            },
            standings: Arc::clone(&self.standings),
        };
        let news = News {
            looks: looks(),
            store: Arc::clone(&self.daemon.store),
            identify: identify.clone(),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
        };
        let rests = Rests {
            looks: looks(),
            store: Arc::clone(&self.daemon.store),
            room: self.room.clone(),
            moving,
            identify: identify.clone(),
            said: Mutex::default(),
        };
        let freshness = Freshness {
            looks: looks(),
            room: self.room.clone(),
            store: Arc::clone(&self.daemon.store),
            identify: identify.clone(),
            home: self.daemon.home.clone(),
            id: self.daemon.id.clone(),
            processes: ChatProcesses {
                hearing: self.hearing.clone(),
                home: self.daemon.home.clone(),
            },
            next: self.next.clone(),
            pulls: self.crowd.pulls.clone(),
        };
        let relaying = Relaying {
            store: Arc::clone(&self.daemon.store),
            settings: self.daemon.settings.clone(),
            identify: identify.clone(),
            home: self.daemon.home.clone(),
            processes: ChatProcesses {
                hearing: self.hearing.clone(),
                home: self.daemon.home.clone(),
            },
            opens: Box::new(self.takes_reviews()),
        };
        let nexts = self.nexts();
        let givens = Givens {
            records: Records::of(home, id),
            mirrors: self.daemon.mirrors(CopyUse::Conflicts),
        };
        let tokens = self.daemon.tokens(identify.clone());
        let sessions = self.daemon.aws_sessions(identify.clone());
        let reads = self.daemon.owners_reads(identify.clone());
        vec![
            Arc::new(Served::<GivenRoute, _>::of(givens, identify.clone())),
            Arc::new(Served::<NextRoute, _>::of(nexts, identify.clone())),
            Arc::new(Served::<FreeRoute, _>::of(free, identify.clone())),
            Arc::new(Served::<FindingsRowRoute, _>::of(
                LiveLeftover(looks()),
                identify.clone(),
            )),
            Arc::new(Served::<MovesRoute, _>::of(moves.clone(), identify.clone())),
            Arc::new(Served::<EachMovesRoute, _>::of(moves, identify.clone())),
            Arc::new(Served::<AlsoChangedRoute, _>::of(also, identify.clone())),
            Arc::new(TellsMemory {
                standings: Arc::clone(&self.standings),
            }),
            Arc::new(Served::<StateRoute, _>::of(states, identify.clone())),
            Arc::new(Served::<BriefsRoute, _>::of(
                self.states(),
                identify.clone(),
            )),
            Arc::new(Served::<OpenRequestsRoute, _>::of(
                self.states(),
                identify.clone(),
            )),
            Arc::new(Served::<FilesRoute, _>::of(files, identify.clone())),
            Arc::new(Served::<CrowdRoute, _>::of(
                self.crowd.clone(),
                identify.clone(),
            )),
            self.crowd.clone(),
            Arc::new(Served::<PlaceRoute, _>::of(
                self.crowd.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<FitsRoute, _>::of(
                self.crowd.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<ThroughRoute, _>::of(
                self.crowd.clone(),
                identify.clone(),
            )),
            Arc::new(LintsServed {
                linter: self.daemon.linter.clone(),
                reviewed: Arc::clone(&self.open_changes) as Arc<dyn Reviewed>,
                looks: self.daemon.head_looks.clone(),
            }),
            Arc::new(KeptServed {
                linter: self.daemon.linter.clone(),
                reviewed: Arc::clone(&self.open_changes) as Arc<dyn Reviewed>,
                runs: Arc::clone(&self.daemon.kept_runs),
            }),
            Arc::new(BelowServed(
                Arc::clone(&self.open_changes) as Arc<dyn Reviewed>
            )),
            Arc::new(self.daemon.head_looks.clone()),
            Arc::new(PointServed {
                state: self.daemon.linter.state.clone(),
                waiting: AtomicUsize::default(),
                members: self.daemon.home.members_dir(&self.daemon.id),
                reviewed: Arc::clone(&self.open_changes) as Arc<dyn Reviewed>,
                news: Arc::clone(&self.indexes),
            }),
            Arc::new(TextsServed::of(
                self.daemon.linter.clone(),
                self.daemon.home.members_dir(&self.daemon.id),
            )),
            Arc::new(ClippyServed {
                build: self.daemon.build.clone(),
                github: Arc::clone(&self.github) as Arc<dyn GitHub + Send + Sync>,
                builds: Arc::new(PushBuilds::of(
                    (
                        self.daemon.linter.state.clone(),
                        self.daemon.home.members_dir(&self.daemon.id),
                    ),
                    self.daemon.mirrors(CopyUse::Pushes),
                    Arc::clone(&self.open_changes) as Arc<dyn Reviewed>,
                    self.compiler.clone(),
                    Arc::clone(&self.indexes),
                )),
                waiting: AtomicUsize::default(),
            }),
            self.turns.clone(),
            Arc::new(MergeTurnServed(self.turns.clone())),
            Arc::new(Served::<ApartRoute, _>::of(
                self.crowd.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<FirstRoute, _>::of(
                self.crowd.clone(),
                identify.clone(),
            )),
            Arc::new(doing),
            Arc::new(self.chats()),
            Arc::new(rests),
            Arc::new(freshness),
            Arc::new(relaying),
            Arc::new(pieces),
            Arc::new(self.unanswered()),
            Arc::new(news),
            Arc::new(tokens),
            Arc::new(Starts {
                store: Arc::clone(store),
                staff: Arc::clone(&self.staff),
                build: self.daemon.build.clone(),
                callers: self.callers.clone(),
                started: StartedPrograms::of(&home.state_dir(id)),
                clock: self.clock.clone(),
                one: Mutex::default(),
            }),
            Arc::new(sessions),
            Arc::new(reads),
            Arc::new(Writes::of(
                Arc::clone(store),
                Arc::clone(&self.staff),
                identify.clone(),
            )),
        ]
    }
}
