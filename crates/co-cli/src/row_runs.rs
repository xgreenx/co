//! The runs of a member for its row in this machine's queue, for what the end of the row asks and counts.

use co_core::{
    At,
    Home,
};
use co_review::hindsight::{
    RedRun,
    RowRuns,
    RunsOf,
    TellsRuns,
};
use co_run::{
    End,
    Entry,
    NamedTests,
    Runs,
    RunsError,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

/// This machine's queue.
#[derive(Debug)]
pub(crate) struct QueueRuns {
    home: Home,
}

impl QueueRuns {
    /// The queue in the folder of runs that `home` names.
    pub(crate) fn of(home: Home) -> QueueRuns {
        QueueRuns { home }
    }

    fn read(&self, of: RunsOf<'_>) -> Result<RowRuns, RunsError> {
        let mut own = Runs::home(&self.home)?.added_since(At::from(of.since))?;
        own.retain(|entry| {
            let what = &entry.what;
            what.owner == of.owner
                && what.is_awaited()
                && what
                    .task
                    .as_ref()
                    .is_some_and(|task| task.as_str() == of.task)
                && of.takes_in(what.row.as_deref(), entry.added.into())
        });
        Ok(RowRuns {
            red: own.iter().filter_map(QueueRuns::red_whole).collect(),
            waited: QueueRuns::waited(&own),
        })
    }

    /// `entry` as a red run; none where it passed, picks tests by name, or is a trial: a member breaks its code on
    /// purpose to see a test red.
    fn red_whole(entry: &Entry) -> Option<RedRun> {
        let command = &entry.what.command;
        let is_trial = entry.what.trial;
        let whole = NamedTests::of(command).is_none_or(|tests| tests.names.is_empty());
        let red = entry.end.as_ref().is_some_and(End::failed);
        let (started, ended) = (
            Timestamp::from(entry.started?),
            Timestamp::from(entry.ended?),
        );
        (whole && red && !is_trial).then(|| RedRun {
            command: command.join(" "),
            took: ended.duration_since(started).max(SignedDuration::ZERO),
        })
    }

    /// How long one of `runs` waited for its turn.
    fn waited(runs: &[Entry]) -> SignedDuration {
        let waits = runs
            .iter()
            .filter_map(|entry| Some((entry.added, entry.started?)));
        let mut waits: Vec<(Timestamp, Timestamp)> = waits
            .map(|(added, started)| (added.into(), started.into()))
            .collect();
        waits.sort_unstable();
        let mut until = Timestamp::MIN;
        let mut whole = SignedDuration::ZERO;
        for (added, started) in waits {
            whole += started
                .duration_since(added.max(until))
                .max(SignedDuration::ZERO);
            until = until.max(started);
        }
        whole
    }
}

impl TellsRuns for QueueRuns {
    fn runs(&self, of: RunsOf<'_>) -> RowRuns {
        self.read(of).unwrap_or_else(|error| {
            tracing::warn!(%error, "co_cli::row_runs::QueueRuns::runs: the end of the row asks about no run");
            RowRuns::default()
        })
    }
}
