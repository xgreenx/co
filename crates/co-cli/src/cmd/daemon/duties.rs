//! The watcher's timed duties, each on its thread: a file for each, which says itself where it does not start.

mod acted;
mod alerts;
mod app_approvals;
mod approved;
mod authorless;
mod cache_ends;
mod callers_index;
mod calls;
mod checks;
mod closed_places;
mod conflicts;
mod content_seats;
mod costs;
mod coworkers;
mod crowded;
mod days;
mod deploys;
mod described;
mod design_asks;
mod disk_clean;
mod disk_space;
mod draft_reviews;
mod exchange;
mod fence_tests;
mod finished_folders;
mod first_looks;
mod follow_main;
mod github_calls;
mod gripes;
mod guard_runs;
mod idle_lints;
mod last_merge;
mod launchers;
mod lead_last;
mod leadless;
mod left_approvals;
mod left_free;
mod left_rows;
pub(crate) mod leftover;
mod lint_gaps;
mod lints;
mod lock_gaps;
mod locked;
mod look_tells;
mod lost_entries;
mod note_sources;
mod off_role;
mod offers;
mod old_rehearsals;
mod old_settings;
mod openers;
mod overtime;
mod own_login;
mod pace;
mod passed_keys;
mod piece_asks;
mod power;
mod recordings;
mod releases;
mod reminders;
mod request_reads;
mod resolved;
mod rounds;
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
mod trials;
mod unbuilt;
mod unjudged;
mod unseated;
mod watches;
mod weekly;

use std::sync::Arc;

use co_core::{
    Live,
    Refusal,
    SystemClock,
};
use co_run::Runs;
use co_watch::{
    duty::{
        Duties,
        Duty,
        Records,
        Running,
    },
    tried::Starts,
};

use super::{
    common::Common,
    present::Present,
};

/// What one start function starts.
struct Timed {
    /// The names of the duties it may start.
    names: &'static [&'static str],
    start: fn(&mut Starting<'_>) -> Result<(), Refusal>,
}

/// Every duty but [`Starts`], which tells of those that did not start.
const TIMED: &[Timed] = &[
    Timed {
        names: &["acted"],
        start: |starting| starting.acted(),
    },
    Timed {
        names: &["alerts", "daily"],
        start: |starting| starting.alerts(),
    },
    Timed {
        names: &["approved"],
        start: |starting| starting.approved(),
    },
    Timed {
        names: &["authorless"],
        start: |starting| starting.authorless(),
    },
    Timed {
        names: &["crowded"],
        start: |starting| starting.crowded(),
    },
    Timed {
        names: &["cache-ends"],
        start: |starting| starting.cache_ends(),
    },
    Timed {
        names: &["callers-index"],
        start: |starting| starting.callers_index(),
    },
    Timed {
        names: &["calls"],
        start: |starting| starting.calls(),
    },
    Timed {
        names: &["company-checks"],
        start: |starting| starting.checks(),
    },
    Timed {
        names: &["closed places"],
        start: |starting| starting.closed_places(),
    },
    Timed {
        names: &["conflicts"],
        start: |starting| starting.conflicts(),
    },
    Timed {
        names: &["content-seats"],
        start: |starting| starting.content_seats(),
    },
    Timed {
        names: &["costs"],
        start: |starting| starting.costs(),
    },
    Timed {
        names: &["dayreader"],
        start: |starting| starting.days(),
    },
    Timed {
        names: &["deploys"],
        start: |starting| starting.deploys(),
    },
    Timed {
        names: &["disk-clean"],
        start: |starting| starting.disk_clean(),
    },
    Timed {
        names: &["disk-space"],
        start: |starting| starting.disk_space(),
    },
    Timed {
        names: &["draft-reviews"],
        start: |starting| starting.draft_reviews(),
    },
    Timed {
        names: &["exchange"],
        start: |starting| starting.exchange(),
    },
    Timed {
        names: &["fence-tests"],
        start: |starting| starting.fence_tests(),
    },
    Timed {
        names: &["finished-folders"],
        start: |starting| starting.finished_folders(),
    },
    Timed {
        names: &["first-looks"],
        start: |starting| starting.first_looks(),
    },
    Timed {
        names: &["follow-main"],
        start: |starting| starting.follow_main(),
    },
    Timed {
        names: &["github-calls"],
        start: |starting| starting.github_calls(),
    },
    Timed {
        names: &["gripes"],
        start: |starting| starting.gripes(),
    },
    Timed {
        names: &["design-asks"],
        start: |starting| starting.design_asks(),
    },
    Timed {
        names: &["memory-described"],
        start: |starting| starting.described(),
    },
    Timed {
        names: &["last-merge"],
        start: |starting| starting.last_merge(),
    },
    Timed {
        names: &["launchers"],
        start: |starting| starting.launchers(),
    },
    Timed {
        names: &["lead-last"],
        start: |starting| starting.lead_last(),
    },
    Timed {
        names: &["leadless"],
        start: |starting| starting.leadless(),
    },
    Timed {
        names: &["app-approvals"],
        start: |starting| starting.app_approvals(),
    },
    Timed {
        names: &["coworkers"],
        start: |starting| starting.coworkers(),
    },
    Timed {
        names: &["left-approvals"],
        start: |starting| starting.left_approvals(),
    },
    Timed {
        names: &["left-free"],
        start: |starting| starting.left_free(),
    },
    Timed {
        names: &["left-rows"],
        start: |starting| starting.left_rows(),
    },
    Timed {
        names: &["left-findings"],
        start: |starting| starting.leftover(),
    },
    Timed {
        names: &["look-tells"],
        start: |starting| starting.look_tells(),
    },
    Timed {
        names: &["guard-runs"],
        start: |starting| starting.guard_runs(),
    },
    Timed {
        names: &["idle-lints"],
        start: |starting| starting.idle_lints(),
    },
    Timed {
        names: &["lints"],
        start: |starting| starting.lints(),
    },
    Timed {
        names: &["lint-gaps"],
        start: |starting| starting.lint_gaps(),
    },
    Timed {
        names: &["unbuilt"],
        start: |starting| starting.unbuilt(),
    },
    Timed {
        names: &["lock-gaps"],
        start: |starting| starting.lock_gaps(),
    },
    Timed {
        names: &["locked sessions"],
        start: |starting| starting.locked(),
    },
    Timed {
        names: &["lost-page-entries"],
        start: |starting| starting.lost_entries(),
    },
    Timed {
        names: &["note-sources"],
        start: |starting| starting.note_sources(),
    },
    Timed {
        names: &["off-role"],
        start: |starting| starting.off_role(),
    },
    Timed {
        names: &["offers"],
        start: |starting| starting.offers(),
    },
    Timed {
        names: &["old-rehearsals"],
        start: |starting| starting.old_rehearsals(),
    },
    Timed {
        names: &["openers"],
        start: |starting| starting.openers(),
    },
    Timed {
        names: &["overtime"],
        start: |starting| starting.overtime(),
    },
    Timed {
        names: &["own-login"],
        start: |starting| starting.own_login(),
    },
    Timed {
        names: &["weekly-pace"],
        start: |starting| starting.pace(),
    },
    Timed {
        names: &["passed-keys"],
        start: |starting| starting.passed_keys(),
    },
    Timed {
        names: &["power"],
        start: |starting| starting.power(),
    },
    Timed {
        names: &["published"],
        start: |starting| starting.releases(),
    },
    Timed {
        names: &["reminders"],
        start: |starting| starting.reminders(),
    },
    Timed {
        names: &["request-reads"],
        start: |starting| starting.request_reads(),
    },
    Timed {
        names: &["resolved"],
        start: |starting| starting.resolved(),
    },
    Timed {
        names: &["rowfree"],
        start: |starting| starting.row_free(),
    },
    Timed {
        names: &["piece-asks"],
        start: |starting| starting.piece_asks(),
    },
    Timed {
        names: &["rounds"],
        start: |starting| starting.rounds(),
    },
    Timed {
        names: &[
            "hosted-ends",
            "left-branches",
            "left-copies",
            "run-ends",
            "runs-over",
        ],
        start: |starting| starting.run_ends(),
    },
    Timed {
        names: &["runs"],
        start: |starting| starting.runs(),
    },
    Timed {
        names: &["safeguards"],
        start: |starting| starting.safeguards(),
    },
    Timed {
        names: &["selfmerge", "unmerged"],
        start: |starting| starting.self_merge(),
    },
    Timed {
        names: &["recordings"],
        start: |starting| starting.recordings(),
    },
    Timed {
        names: &["slow-builds"],
        start: |starting| starting.slow_builds(),
    },
    Timed {
        names: &["still-needed"],
        start: |starting| starting.still_needed(),
    },
    Timed {
        names: &["store-link"],
        start: |starting| starting.store_link(),
    },
    Timed {
        names: &["stuck"],
        start: |starting| starting.stuck(),
    },
    Timed {
        names: &["old-settings"],
        start: |starting| starting.old_settings(),
    },
    Timed {
        names: &["toolless"],
        start: |starting| starting.toolless(),
    },
    Timed {
        names: &["train"],
        start: |starting| starting.train(),
    },
    Timed {
        names: &["trials"],
        start: |starting| starting.trials(),
    },
    Timed {
        names: &["unjudged-notes", "unread-rows"],
        start: |starting| starting.unjudged(),
    },
    Timed {
        names: &["unseated"],
        start: |starting| starting.unseated(),
    },
    Timed {
        names: &["watches"],
        start: |starting| starting.watches(),
    },
    Timed {
        names: &["weekly"],
        start: |starting| starting.weekly(),
    },
];

/// The name of every duty the daemon may run.
pub fn names() -> impl Iterator<Item = &'static str> {
    let timed = TIMED.iter().flat_map(|timed| timed.names);
    timed.copied().chain([Starts::NAME])
}

/// The duties as they start.
pub(crate) struct Starting<'c> {
    /// What they have in common with the routes, such as the members and their plans.
    common: &'c Common<'c>,
    /// What each turn reads and writes.
    duties: Arc<Duties>,
    running: Running,
    /// The parts that did not start, but for those whose settings did not read.
    starts: Starts,
}

impl<'c> Starting<'c> {
    /// Starts the duties, for the company's daemon and a rehearsal alone: a test's copy of a store must reach no
    /// cluster. A message waits for the room's log to open. A duty whose settings do not read does not start: the log
    /// says why, and a team lead hears of it.
    pub(crate) fn over(common: &'c Common<'c>) -> Result<Option<Running>, Refusal> {
        let Common {
            daemon,
            room,
            staff,
            ..
        } = common;
        if daemon.is_copy() {
            return Ok(None);
        }
        let clock = Arc::new(SystemClock);
        let duties = Duties {
            store: Arc::clone(daemon.store.reading()),
            sends: daemon.sends(room, staff, clock.clone()),
            records: Records::of(&daemon.home, &daemon.id),
            clock,
        };
        let mut starting = Starting {
            common,
            duties: Arc::new(duties),
            running: Running::default(),
            starts: Starts::default(),
        };
        for timed in TIMED {
            (timed.start)(&mut starting)?;
        }
        let starts = starting.starts.clone();
        starting
            .start_live(&daemon.parts.starts, move |parts| Some(starts.with(parts)))?;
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

    /// Starts `duty` on its thread; one that [`names`] does not name is refused.
    fn start<D: Duty>(&mut self, duty: D) -> Result<(), Refusal> {
        Self::named::<D>()?;
        let started = self.running.start(&self.duties, duty);
        started.map_err(|e| Refusal::new(format!("co daemon: a duty's thread: {e}")))
    }

    /// The same for the duty that `make` makes of `part`, anew at each change of it.
    fn start_live<T, D>(
        &mut self,
        part: &Live<T>,
        make: impl Fn(&T) -> Option<D> + Send + 'static,
    ) -> Result<(), Refusal>
    where
        T: Send + Sync + 'static,
        D: Duty,
    {
        Self::named::<D>()?;
        let started = self.running.start_live(&self.duties, part, make);
        started.map_err(|e| Refusal::new(format!("co daemon: a duty's thread: {e}")))
    }

    /// Refused where [`names`] does not name the duty.
    fn named<D: Duty>() -> Result<(), Refusal> {
        match names().any(|name| name == D::NAME) {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "co daemon: no list names the duty `{}`",
                D::NAME
            ))),
        }
    }
}
