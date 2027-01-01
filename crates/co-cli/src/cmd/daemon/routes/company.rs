//! The page's views of the company: its members, days, decisions and requests.

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    Build,
    Clock,
    Home,
    Refusal,
    daemon::StoreId,
};
use co_ledger::{
    Projects,
    notes::Showings,
};
use co_messages::{
    members::KeptStaff,
    msg::notices::WatcherSends,
};
use co_page::{
    day::Days,
    decisions::EveryDecision,
    follow::Follows,
    gripes::GripeList,
    look::Looks,
    notes::LiveNotes,
    review::Reviews,
    roles::{
        Commits,
        RoleSetups,
    },
    stream::{
        Lately,
        RecentDay,
        Source,
    },
    stumble::Stumbles,
    switches::Switched,
    work::{
        Lain,
        LastRead,
        Lie,
        Lies,
        Seats,
        TakenSeat,
        Works,
    },
};
use co_review::{
    company::CompanyError,
    decided::Holdings as _,
};
use co_store::{
    action::Action,
    board::Boards,
    publish::Logs,
    roster::Roster,
};
use co_watch::{
    calls::CallBoard,
    conversations::{
        Conversations,
        LiesAt,
    },
    queues::Queues,
};

use super::Handlers;
use crate::cmd::daemon::{
    Daemon,
    common::Common,
};

impl Common<'_> {
    /// The handlers of the board, the queue, the staff list and what the page shows of the whole company.
    pub fn company(&self) -> Handlers {
        let Daemon {
            home, store, id, ..
        } = self.daemon;
        let build = self.daemon.build.clone();
        let boards = Boards {
            store: Arc::clone(store.reading()),
            publish_logs: Logs::of(home, id),
            settings: self.daemon.settings.clone(),
            questions: self.room.clone(),
            carried: self.tells_carried(),
            movers: Arc::new(self.merge_looks.clone()),
            decisions: Box::new(move |store| {
                let counts = Projects::of(&build).map_err(CompanyError::from);
                let counts = counts.and_then(|projects| store.holding_counts(&projects));
                counts.unwrap_or_else(|error| {
                    tracing::warn!(%error, "co daemon: the board shows no count of decisions");
                    BTreeMap::new()
                })
            }),
        };
        let queues = Queues {
            store: Arc::clone(store.reading()),
            standings: Arc::clone(&self.standings),
            settings: self.daemon.settings.clone(),
        };
        let standings = self.daemon.standings(&self.room);
        let decisions = EveryDecision {
            ledger: Arc::clone(&self.ledger),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
        };
        let looks = Looks {
            build: self.daemon.build.clone(),
        };
        let stumbles = Stumbles::of(
            self.daemon.build.clone(),
            WatcherSends {
                room: self.room.clone(),
                staff: Arc::<KeptStaff>::clone(&self.staff),
                clock: self.clock.clone(),
                settings: self.daemon.settings.clone(),
            },
            &home.state_dir(id),
        );
        let follows = Follows::of(self.room.clone(), self.clock.now().into());
        let works = Arc::new(Works {
            seats: Arc::new(Called(self.board.clone())),
            lies: Arc::new(Lying {
                home: home.clone(),
                id: id.clone(),
                build: self.daemon.build.clone(),
            }),
            staff: self.staff.clone(),
            room: self.room.clone(),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
            read: LastRead::default(),
        });
        let reviews = Reviews(Arc::clone(&works));
        vec![
            Arc::new(boards),
            Arc::new(queues),
            Arc::new(standings),
            Arc::new(decisions),
            Arc::new(looks),
            Arc::new(stumbles),
            Arc::new(follows),
            Arc::new(reviews),
            works,
        ]
    }

    /// What the page's stream tells of the switches, the notes, the gripes, the wishes, the roles, the messages between
    /// members and the day, whose handler serves a route too.
    pub fn streamed(&self) -> Streamed {
        let Daemon { home, store, .. } = self.daemon;
        let mut streamed = Streamed::default();
        streamed.add(Switched {
            staff: self.staff.clone(),
            quiet: self.daemon.quiet_file(),
        });
        streamed.add(LiveNotes {
            store: Arc::clone(store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            shown: Showings::log(home),
        });
        streamed.add(GripeList {
            store: Arc::clone(store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
        });
        streamed.add(self.wishes());
        streamed.add(RoleSetups {
            main: self.daemon.main.clone(),
            settings: self.daemon.settings.clone(),
            build: self.daemon.build.clone(),
            skills: home.claude_skills(),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            commits: Commits::default(),
        });
        let days = Arc::new(Days {
            staff: self.staff.clone(),
            screens: self.screens.clone(),
        });
        streamed.handlers.push(days.clone());
        streamed.sources.push(Arc::new(RecentDay {
            days,
            clock: self.clock.clone(),
        }));
        streamed.sources.push(Arc::new(Lately {
            messages: Arc::clone(&self.carried),
            clock: self.clock.clone(),
        }));
        streamed
    }
}

/// The seats that members have, as the duty that calls the reviewers knows them.
struct Called(CallBoard);

impl Seats for Called {
    fn taken(&self) -> Result<Vec<TakenSeat>, Refusal> {
        let taken = self.0.taken().ok_or_else(|| {
            Refusal::new("the reviewers' seats were not looked at yet since the daemon started; ask again soon")
        })?;
        let seats = taken.into_iter().flat_map(|(change, one)| {
            one.seats.into_iter().filter_map(move |seat| {
                Some(TakenSeat {
                    change: change.clone(),
                    task: one.task.clone(),
                    to: seat.to?,
                    name: seat.name,
                    since: seat.since,
                    text: seat.text,
                })
            })
        });
        Ok(seats.collect())
    }
}

/// Sources of the page's stream, and the handlers that serve what one of them tells by a route too.
#[derive(Default)]
pub struct Streamed {
    /// The handlers.
    pub handlers: Handlers,
    /// The sources, one for each topic.
    pub sources: Vec<Arc<dyn Source>>,
}

impl Streamed {
    fn add(&mut self, source: impl Source + 'static) {
        self.sources.push(Arc::new(source));
    }
}

/// The conversations of this home, by the settings as they stand at each look.
struct Lying {
    home: Home,
    id: StoreId,
    build: Build,
}

impl Lies for Lying {
    fn of(&self, roster: &Roster, names: &[Action]) -> Result<Lie, Refusal> {
        let conversations = Conversations::of(&self.home, &self.id, &self.build);
        let conversations = conversations.map_err(Refusal::of)?;
        Ok(match conversations.alone(roster, names)? {
            LiesAt::Nowhere => Lie::Nowhere,
            LiesAt::WithOthers => Lie::WithOthers,
            LiesAt::Gone => Lie::Gone,
            LiesAt::Here(lies) => Lie::Here(Lain {
                file: lies.file,
                inode: lies.inode,
                session: lies.session,
                runs: lies.runs,
                laid: lies.laid,
                began: lies.began,
            }),
        })
    }
}
