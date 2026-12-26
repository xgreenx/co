//! The watcher's timed duties, each on its thread: a file for each, which says itself where it does not start.

mod alerts;
mod approved;
mod authorless;
mod callers_index;
mod calls;
mod checks;
mod closed_places;
mod conflicts;
mod costs;
mod crowded;
mod days;
mod deploys;
mod disk_space;
mod drill;
mod follow_main;
mod github_calls;
mod gripes;
mod last_merge;
mod lead_last;
mod leadless;
mod left_approvals;
mod left_free;
mod left_rows;
mod locked;
mod lost_entries;
mod note_sources;
mod offers;
mod old_rehearsals;
mod overtime;
mod own_login;
mod pace;
mod passed_keys;
mod power;
mod releases;
mod reminders;
mod resolved;
mod row_free;
mod run_ends;
mod runs;
mod safeguards;
mod self_merge;
mod slow_builds;
mod still_needed;
mod store_link;
mod stuck;
mod toolless;
mod train;
mod unbegun;
mod unjudged;
mod weekly;

use std::sync::Arc;

use co_core::{Refusal, SystemClock};
use co_run::Runs;
use co_watch::duty::{Duties, Duty, Records, Running};
use co_watch::tried::Starts;

use super::common::Common;
use super::present::Present;

/// The duties as they start.
pub struct Starting<'c> {
    /// What they have in common with the routes, such as the members and their plans.
    common: &'c Common<'c>,
    /// What each turn reads and writes.
    duties: Arc<Duties>,
    running: Running,
    /// The parts that did not start.
    starts: Starts,
}

impl<'c> Starting<'c> {
    /// Starts the duties, for the company's daemon and a rehearsal alone: a test's copy of a store must reach no
    /// cluster. A message waits for the room's log to open. A duty whose settings do not read does not start: the log
    /// says why, and a team lead hears of it.
    pub fn over(common: &'c Common<'c>) -> Result<Option<Running>, Refusal> {
        let Common {
            daemon, room, staff, ..
        } = common;
        if daemon.is_copy() {
            return Ok(None);
        }
        let clock = Arc::new(SystemClock);
        let duties = Duties {
            store: Arc::clone(daemon.store.reading()),
            sends: daemon.sends(room, staff, clock.clone())?,
            records: Records::of(&daemon.home, &daemon.id),
            clock,
        };
        let mut starting = Starting {
            common,
            duties: Arc::new(duties),
            running: Running::default(),
            starts: daemon.parts.starts.clone(),
        };
        starting.alerts()?;
        starting.approved()?;
        starting.authorless()?;
        starting.crowded()?;
        starting.callers_index()?;
        starting.calls()?;
        starting.checks()?;
        starting.closed_places()?;
        starting.conflicts()?;
        starting.costs()?;
        starting.days()?;
        starting.deploys()?;
        starting.disk_space()?;
        starting.drill()?;
        starting.follow_main()?;
        starting.github_calls()?;
        starting.gripes()?;
        starting.last_merge()?;
        starting.lead_last()?;
        starting.leadless()?;
        starting.left_approvals()?;
        starting.left_free()?;
        starting.left_rows()?;
        starting.locked()?;
        starting.lost_entries()?;
        starting.note_sources()?;
        starting.offers()?;
        starting.old_rehearsals()?;
        starting.overtime()?;
        starting.own_login()?;
        starting.pace()?;
        starting.passed_keys()?;
        starting.power()?;
        starting.releases()?;
        starting.reminders()?;
        starting.resolved()?;
        starting.row_free()?;
        starting.run_ends()?;
        starting.runs()?;
        starting.safeguards()?;
        starting.self_merge()?;
        starting.slow_builds()?;
        starting.still_needed()?;
        starting.store_link()?;
        starting.stuck()?;
        starting.toolless()?;
        starting.train()?;
        starting.unbegun()?;
        starting.unjudged()?;
        starting.weekly()?;
        let starts = starting.starts.clone();
        starting.start(starts)?;
        Ok(Some(starting.running))
    }

    /// Who of the standing members is present.
    fn present(&self) -> Result<Present, Refusal> {
        let Common { daemon, room, .. } = self.common;
        Ok(Present(daemon.standings(room)))
    }

    /// This machine's queue of builds and tests.
    fn queue(&self) -> Result<Runs, Refusal> {
        let queue = Runs::home(&self.common.daemon.home);
        queue.map_err(|error| Refusal::new(format!("co daemon: {error}")))
    }

    /// Starts `duty` on its thread.
    fn start(&mut self, duty: impl Duty) -> Result<(), Refusal> {
        let started = self.running.start(&self.duties, duty);
        started.map_err(|e| Refusal::new(format!("co daemon: a duty's thread: {e}")))
    }
}
