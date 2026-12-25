//! The red runs of a member in this machine's queue, for what the end of its row asks.

use co_core::{At, Home};
use co_review::hindsight::{RedRun, RedRuns, RunsOf};
use co_run::{End, Entry, NamedTests, Runs, RunsError};
use jiff::{SignedDuration, Timestamp};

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

    fn read(&self, of: RunsOf<'_>) -> Result<Vec<RedRun>, RunsError> {
        let added = Runs::home(&self.home)?.added_since(At::from(of.since))?;
        Ok(added
            .iter()
            .filter_map(|entry| QueueRuns::red_whole(entry, of))
            .collect())
    }

    /// `entry` as a red run for the row; none where it is another's, passed, or picks tests by name: a member breaks its
    /// code on purpose to see such a test red.
    fn red_whole(entry: &Entry, of: RunsOf<'_>) -> Option<RedRun> {
        let what = &entry.what;
        let its = what.owner == of.owner
            && what.task.as_ref().is_some_and(|task| task.as_str() == of.task)
            && what.row.as_deref().is_none_or(|row| row == of.row);
        let whole = NamedTests::of(&what.command).is_none_or(|tests| tests.names.is_empty());
        let red = matches!(entry.end, Some(End::Failed(_)));
        let (Some(started), Some(ended)) = (entry.started, entry.ended) else {
            return None;
        };
        (its && whole && red).then(|| RedRun {
            command: what.command.join(" "),
            took: Timestamp::from(ended)
                .duration_since(started.into())
                .max(SignedDuration::ZERO),
        })
    }
}

impl RedRuns for QueueRuns {
    fn red(&self, of: RunsOf<'_>) -> Vec<RedRun> {
        self.read(of).unwrap_or_else(|error| {
            tracing::warn!(%error, "co_cli::red_runs::QueueRuns::red: the end of the row asks about no run");
            Vec::new()
        })
    }
}
