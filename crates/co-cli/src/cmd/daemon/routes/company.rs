//! The page's views of the company: its members, days, decisions and requests.

use std::collections::BTreeMap;
use std::sync::Arc;

use co_core::{Clock, StaffLimits};
use co_ledger::Projects;
use co_ledger::notes::Showings;
use co_messages::members::KeptStaff;
use co_messages::msg::notices::WatcherSends;
use co_page::day::Days;
use co_page::decisions::EveryDecision;
use co_page::follow::Follows;
use co_page::look::Looks;
use co_page::notes::LiveNotes;
use co_page::roles::{Commits, RoleSetups};
use co_page::stumble::Stumbles;
use co_page::switches::Switched;
use co_review::company::CompanyError;
use co_review::decided::Holdings as _;
use co_store::board::Boards;
use co_store::publish::LOG;
use co_watch::queues::Queues;

use super::Handlers;
use crate::cmd::daemon::Daemon;
use crate::cmd::daemon::common::Common;

impl Common<'_> {
    /// The handlers of the board, the queue, the staff list and what the page shows of the whole company.
    pub fn company(&self) -> Handlers {
        let Daemon { home, store, id, .. } = self.daemon;
        let setups = RoleSetups {
            main: self.daemon.main.clone(),
            routing: self.daemon.settings.now().config.routing.clone(),
            build: self.daemon.build.clone(),
            skills: home.claude_skills(),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            commits: Commits::default(),
        };
        let build = self.daemon.build.clone();
        let boards = Boards {
            store: Arc::clone(store.reading()),
            github: self.github.clone(),
            publish_log: home.state_dir(id).join(LOG),
            limits: StaffLimits::clone(&self.limits),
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
            limits: StaffLimits::clone(&self.limits),
        };
        let standings = self.daemon.standings(&self.room, StaffLimits::clone(&self.limits));
        let learned = LiveNotes {
            store: Arc::clone(store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            shown: Showings::log(&self.daemon.home),
        };
        let decisions = EveryDecision {
            store: Arc::clone(store.reading()),
            staff: self.staff.clone(),
            screens: self.screens.clone(),
            build: self.daemon.build.clone(),
        };
        let days = Days {
            staff: self.staff.clone(),
            screens: self.screens.clone(),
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
                limits: self.limits.clone(),
            },
            &home.state_dir(id),
        );
        let follows = Follows::of(self.room.clone(), self.clock.now().into());
        let switched = Switched {
            staff: self.staff.clone(),
            quiet: self.daemon.quiet_file(),
        };
        vec![
            Arc::new(setups),
            Arc::new(boards),
            Arc::new(self.request_merges()),
            Arc::new(queues),
            Arc::new(standings),
            Arc::new(learned),
            Arc::new(decisions),
            Arc::new(days),
            Arc::new(looks),
            Arc::new(stumbles),
            Arc::new(follows),
            Arc::new(switched),
        ]
    }
}
