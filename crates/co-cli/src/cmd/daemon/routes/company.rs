//! The page's views of the company: its members, days, decisions and requests.

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    Clock,
    daemon::Handler,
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
};
use co_review::{
    company::CompanyError,
    decided::Holdings as _,
};
use co_store::{
    board::Boards,
    publish::Logs,
};
use co_watch::queues::Queues;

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
        vec![
            Arc::new(boards),
            Arc::new(queues),
            Arc::new(standings),
            Arc::new(decisions),
            Arc::new(looks),
            Arc::new(stumbles),
            Arc::new(follows),
        ]
    }

    /// The handlers whose answers the page's stream tells too: the switches, the notes, the gripes, the wishes, the
    /// roles and the day, each one handler for its route and its topic; and the messages between members.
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

/// Handlers that serve a route of their own and tell a topic of the page's stream.
#[derive(Default)]
pub struct Streamed {
    /// Each as the handler of its route.
    pub handlers: Handlers,
    /// Each as the source of its topic.
    pub sources: Vec<Arc<dyn Source>>,
}

impl Streamed {
    fn add<H: Handler + Source + 'static>(&mut self, handler: H) {
        let handler = Arc::new(handler);
        self.handlers.push(handler.clone());
        self.sources.push(handler);
    }
}
