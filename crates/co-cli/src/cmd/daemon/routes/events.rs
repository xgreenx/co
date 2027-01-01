//! GitHub's events, and the views that hear of them.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        Mutex,
        mpsc::SyncSender,
    },
};

use co_core::{
    At,
    Clock,
    Env,
    PullRequestRef,
    Refusal,
};
use co_github::{
    Gh,
    Size,
};
use co_messages::{
    answer::Served,
    msg::{
        buttons::KeptButtons,
        traffic::Carried,
    },
    queue::UnholdRoute,
};
use co_page::{
    link::Sizes,
    mail::Unread,
    members::Crews,
    merges::{
        ListedTitles,
        RequestMerges,
        Titles,
    },
    runs::{
        KnownChecks,
        RecentRuns,
        RunQueue,
        ToldChecks,
    },
    stream::{
        OpenMail,
        OpenWork,
        Source,
        Streams,
    },
    table::WorkTable,
};
use co_run::Runs;
use co_shown::Line;
use co_staff::staff::Standings;
use co_watch::{
    headchecks::HeadChecks,
    hook::Arrivals,
    prs::{
        Hears,
        Prs,
    },
    stages::{
        LastTold,
        StageReads,
    },
    standings::RequestSources,
    waiting::WaitingSources,
};

use super::Handlers;
use crate::{
    cmd::{
        daemon::{
            Daemon,
            common::Common,
            overview::Overviews,
            present::{
                AtLimits,
                Present,
                RestingAtLimits,
            },
            pressing::PressNews,
        },
        ledger::{
            KeptNeeds,
            TellsNeeds,
        },
        msg::ring::Machine,
        pages::{
            KeptPages,
            TellsOrders,
            TellsPages,
        },
        staff::overview::{
            OverviewRoute,
            RequestsRoute,
        },
    },
    main_head::MainSettings,
};

/// The titles and sizes that the board's kept requests hold.
struct OwnTitles(Arc<Prs<Gh>>);

impl Titles for OwnTitles {
    fn titles(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<BTreeMap<PullRequestRef, Line>, Refusal> {
        self.0.own_titles(prs)
    }
}

impl Sizes for OwnTitles {
    fn size(&self, pr: &PullRequestRef) -> Option<Size> {
        self.0.size(pr)
    }
}

/// The checks that the daemon's own reads of GitHub last told of.
pub(crate) struct LastChecks(pub(crate) Arc<HeadChecks<Gh>>);

impl KnownChecks for LastChecks {
    fn told(&self, since: At) -> Vec<ToldChecks> {
        let told = self.0.told(since.into()).into_iter();
        told.map(|(pr, ci, read)| ToldChecks {
            pr,
            ci,
            read: read.into(),
        })
        .collect()
    }
}

impl Sizes for LastChecks {
    fn size(&self, pr: &PullRequestRef) -> Option<Size> {
        self.0.size(pr)
    }
}

impl Common<'_> {
    /// The handlers of GitHub's events, which tell `arrived`, `presses` and `buttons` of each, of the PRs they change,
    /// of a publish that fails, of the titles of the requests the page lists, and of the page's state, for which `beside` tells
    /// the topics of other handlers.
    pub fn events(
        &self,
        arrived: SyncSender<()>,
        presses: Arc<PressNews>,
        buttons: Option<Arc<KeptButtons>>,
        beside: Vec<Arc<dyn Source>>,
    ) -> Result<Handlers, Refusal> {
        let Daemon {
            home, store, id, ..
        } = self.daemon;
        let staff = self.staff.clone();
        let checks = self.checks.clone();
        self.follow_requests(checks.clone(), presses.clone())?;
        self.follow_waiting(checks.clone())?;
        let route = self.daemon.notices(
            &self.room,
            staff.clone(),
            checks.clone(),
            Arc::new(self.merge_looks.clone()),
        )?;
        let prs = Arc::new(Prs::of(
            staff.clone(),
            checks.clone(),
            self.screens.clone(),
            self.clock.clone(),
            self.room.clone(),
        ));
        let stages = StageReads {
            staff: staff.clone(),
            store: Arc::clone(store.reading()),
            standings: self.standings.clone(),
            github: self.github.clone(),
            movers: Arc::new(self.merge_looks.clone()),
            settings: self.daemon.settings.clone(),
            build: self.daemon.build.clone(),
            room: self.room.clone(),
            program: self.program.clone(),
            held: Mutex::default(),
            line: self.crowd.line.clone(),
            runs: self.row_runs.clone(),
            last: LastTold::open(home.state_dir(id).join(LastTold::FILE)),
            clock: self.clock.clone(),
        };
        let stages = Arc::new(stages);
        let read =
            Arc::clone(&self.row_runs).follow(self.room.clone(), self.clock.clone());
        read.map_err(|error| {
            Refusal::new(format!(
                "co daemon: the thread of the rows' runs did not start: {error}"
            ))
        })?;
        self.daemon.stages.follow(Arc::clone(&stages));
        let followed = Arc::clone(&stages).follow();
        followed.map_err(|error| {
            Refusal::new(format!(
                "co daemon: the thread of the stages did not start: {error}"
            ))
        })?;
        let pages = Arc::new(KeptPages {
            settings: self.daemon.settings.clone(),
            build: self.daemon.build.clone(),
            store: Arc::clone(store.reading()),
            stages: Arc::clone(&stages),
            movers: Arc::new(self.merge_looks.clone()),
            carried: self.tells_carried(),
            moving: self.daemon.moving(&self.room),
        });
        let table = Arc::new(WorkTable {
            talk: Arc::new(self.talk()),
            seen: Arc::clone(&self.seen),
            stages: stages.clone(),
            reviews: Arc::new(self.board.clone()),
        });
        let queue = Runs::home(home)
            .inspect_err(|error| tracing::error!(%error, "co daemon: the page shows no run of this machine"))
            .ok();
        let runs = RecentRuns::of(
            Arc::new(LastChecks(checks)),
            queue.map(|queue| Arc::new(queue) as Arc<dyn RunQueue>),
            staff.clone(),
            self.screens.clone(),
            self.clock.clone(),
        );
        let clock = self.clock.clone() as Arc<dyn Clock + Send + Sync>;
        let notices = self.daemon.wake_notices(&self.room, &staff, &clock);
        // The carry first, then the PRs, which move the checks that are kept: those after them read both as they hear of it.
        let mut hears: Vec<Arc<dyn Hears>> = vec![
            self.carry.clone(),
            prs.clone(),
            self.standings.clone(),
            self.waiting.clone(),
            presses,
            self.runs.clone(),
            self.conflicts.clone(),
            self.indexes.clone(),
            self.train.clone(),
            self.proven.clone(),
            self.main.clone(),
            Arc::new(self.offers.clone()),
            Arc::new(self.merges.clone()),
            Arc::new(self.approvals.clone()),
            Arc::new(self.coworkers.clone()),
            Arc::new(self.merge_looks.clone()),
            Arc::new(self.calls.clone()),
            self.crowd.pulls.clone(),
            // After the open requests, so that the look it asks for reads them anew.
            self.crowd.line.clone(),
        ];
        hears.extend(buttons.map(|buttons| buttons as Arc<dyn Hears>));
        hears.extend(self.hosted.clone().map(|runs| runs as Arc<dyn Hears>));
        let approves = route.approves();
        let unholds = route.unholds(self.sending());
        let arrivals = Arrivals {
            route,
            hears,
            arrived,
        };
        let requests = Arc::new(OwnTitles(prs.clone()));
        let titles = ListedTitles {
            merges: Arc::new(self.request_merges(requests.clone())),
            titles: requests.clone(),
        };
        let runs = Arc::new(runs);
        let crews = Arc::new(self.crews(Arc::clone(&runs)));
        let work = OpenWork {
            table: table.clone(),
            open: Arc::new(self.open_tasks()),
        };
        let mail = OpenMail {
            unread: Arc::new(Unread {
                talk: Arc::new(self.talk()),
                seen: Arc::clone(&self.seen),
            }),
            messages: Arc::clone(&self.carried),
            clock: self.clock.clone(),
        };
        let mut sources: Vec<Arc<dyn Source>> = vec![
            Arc::new(work),
            crews.clone(),
            runs,
            Arc::new(self.request_merges(requests)),
            Arc::new(mail),
        ];
        sources.extend(beside);
        let streams = Streams::of(sources, self.room.clone(), self.clock.clone());
        let overviews = Arc::new(Overviews {
            states: self.states(),
            nexts: self.nexts(),
            orders: TellsOrders(Arc::clone(&pages)),
        });
        Ok(vec![
            Arc::new(arrivals),
            Arc::new(approves),
            Arc::new(Served::<UnholdRoute, _>::of(unholds, self.identify.clone())),
            self.carry.clone(),
            prs,
            stages,
            Arc::new(TellsPages(Arc::clone(&pages))),
            Arc::new(TellsOrders(Arc::clone(&pages))),
            Arc::new(Served::<OverviewRoute, _>::of(
                Arc::clone(&overviews),
                self.identify.clone(),
            )),
            Arc::new(Served::<RequestsRoute, _>::of(
                overviews,
                self.identify.clone(),
            )),
            Arc::new(TellsNeeds {
                kept: KeptNeeds {
                    waiting: self.waiting.clone(),
                    store: Arc::clone(store.reading()),
                    build: self.daemon.build.clone(),
                    settings: self.daemon.settings.clone(),
                },
                room: self.room.clone(),
                identify: self.identify.clone(),
            }),
            table,
            Arc::new(streams),
            Arc::new(notices),
            Arc::new(titles),
            crews,
        ])
    }

    /// Has the thread of the open requests' standings read them from now on, their checks through `checks`, and tell
    /// `presses` of each look.
    fn follow_requests(
        &self,
        checks: Arc<HeadChecks<Gh>>,
        presses: Arc<PressNews>,
    ) -> Result<(), Refusal> {
        let clock = self.clock.clone();
        let looks = RequestSources {
            store: Arc::clone(self.daemon.store.reading()),
            settings: self.daemon.settings.clone(),
            github: self.github.clone(),
            carry: self.carry.clone(),
            checks: Box::new(move |prs| checks.read(prs, clock.now())),
        };
        let started = Arc::clone(&self.standings).follow(looks, move || presses.looked());
        started.map_err(|error| {
            Refusal::new(format!(
                "co daemon: the thread of the open requests did not start: {error}"
            ))
        })
    }

    /// Has the thread of what waits on the owner read it from now on, the checks through `checks`.
    fn follow_waiting(&self, checks: Arc<HeadChecks<Gh>>) -> Result<(), Refusal> {
        let clock = self.clock.clone();
        let sources = WaitingSources {
            store: Arc::clone(self.daemon.store.reading()),
            settings: self.daemon.settings.clone(),
            github: self.github.clone(),
            carry: self.carry.clone(),
            checks: Box::new(move |prs| checks.read(prs, clock.now())),
        };
        let started = Arc::clone(&self.waiting).follow(sources);
        started.map_err(|error| {
            Refusal::new(format!(
                "co daemon: the thread of what waits on the owner did not start: {error}"
            ))
        })
    }

    /// What each member does, and why one that does nothing stands still, which may wait for a test of `runs`.
    fn crews(&self, runs: Arc<RecentRuns>) -> Crews<Standings, RecentRuns, Carried> {
        let standings = || self.daemon.standings(&self.room);
        let limits = AtLimits {
            present: Present(standings()),
            machine: Machine::of(
                self.daemon.home.clone(),
                Arc::clone(&self.staff),
                self.clock.clone(),
            ),
        };
        Crews {
            staff: standings(),
            chats: Box::new(self.chats()),
            screens: self.screens.clone(),
            limits: Arc::new(RestingAtLimits::of(limits)),
            kept: Arc::clone(&self.staff),
            store: Arc::clone(self.daemon.store.reading()),
            questions: self.room.clone(),
            movers: Arc::new(self.merge_looks.clone()),
            carried: self.tells_carried(),
            runs,
            messages: Arc::clone(&self.carried),
            clock: self.clock.clone(),
        }
    }

    /// The list of the requests on hold and of those that merged by themselves, each with its size of `sizes`.
    fn request_merges(&self, sizes: Arc<dyn Sizes>) -> RequestMerges {
        RequestMerges {
            room: self.room.clone(),
            staff: self.staff.clone(),
            alone: Arc::new(MainSettings::of(
                Env::current(),
                self.daemon.main.clone(),
                self.daemon.settings.clone(),
            )),
            screens: self.screens.clone(),
            clock: self.clock.clone(),
            sizes,
        }
    }
}
