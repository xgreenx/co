//! The containers that tests of closed tasks left in Docker, removed one by one. One without the label stays, as do one
//! that is kept by a label, one that runs, one of a task that is open or unknown, and every volume.

use std::{
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    CommandRunner,
    ConfigError,
    Home,
    TaskId,
};
use co_docker::{
    ContainerId,
    Label,
    Labels,
    Leftovers,
    LeftoversError,
    Machine,
};
use co_store::{
    store::ReadStore,
    task::{
        LoadError,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::Deserialize;

/// Which containers go, and whether they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DockerTests {
    /// How long a task has been closed before its containers go, such as `24h`.
    closed_for: SignedDuration,
    /// Whether they are removed; else it only says which it would remove.
    removes: bool,
}

/// Reads the labels of a member's containers.
pub type LabelsNow = Box<dyn Fn() -> Result<Option<Labels>, ConfigError> + Send + Sync>;

/// Whose tests leave containers: the company's tasks, and the labels that name them.
pub struct TestsOf {
    /// The account's home, where Docker's machine keeps its socket.
    pub home: Home,
    /// The store of the tasks.
    pub store: Arc<ReadStore>,
    /// The labels as the settings give them at each look; none where the company gives none.
    pub labels: LabelsNow,
}

/// Why no container was removed, or not all of them.
#[derive(Debug, thiserror::Error)]
pub enum TestsError {
    /// The settings that give the labels do not read.
    #[error(transparent)]
    Settings(#[from] ConfigError),
    /// Nothing says which label names a task.
    #[error("`docker_tests` needs the labels of `[container]` in shell.toml")]
    NoLabels,
    /// Docker did not say what it holds.
    #[error(transparent)]
    Docker(#[from] LeftoversError),
    /// A task does not read.
    #[error(transparent)]
    Task(#[from] LoadError),
}

impl TestsOf {
    /// Whether the task that a label names was closed for `long` at `now`; not for one that nobody knows.
    fn closed(
        &self,
        task: &str,
        long: SignedDuration,
        now: Timestamp,
    ) -> Result<bool, LoadError> {
        let Ok(id) = task.parse::<TaskId>() else {
            return Ok(false);
        };
        let task = match self.store.load(id.as_str()) {
            Ok(task) => task,
            Err(LoadError::NoTask { .. }) => return Ok(false),
            Err(error) => return Err(error),
        };
        let closed = task.steps.last().filter(|_| !task.open());
        Ok(closed
            .is_some_and(|step| now.duration_since(Timestamp::from(step.at)) >= long))
    }
}

impl DockerTests {
    /// Removes what tests of `of`'s closed tasks left, each looked at right before, and says a line of each. What is
    /// left after `within` waits for the next run.
    pub(crate) fn cleared(
        self,
        of: &TestsOf,
        runner: &dyn CommandRunner,
        within: Duration,
        now: Timestamp,
    ) -> Result<String, TestsError> {
        let labels = (of.labels)()?.ok_or(TestsError::NoLabels)?;
        let machine = Machine {
            runner,
            home: &of.home,
        };
        let leftovers = Leftovers::of_machine(&machine, &labels);
        let began = Instant::now();
        let mut lines = Vec::new();
        for id in leftovers.ids()? {
            if began.elapsed() >= within {
                break;
            }
            match self.settled(of, &leftovers, &id, now) {
                Ok(line) => lines.extend(line),
                Err(error) if lines.is_empty() => return Err(error),
                // What went before is told all the same.
                Err(error) => {
                    lines.push(format!("Then it stopped: {error}"));
                    break;
                }
            }
        }
        Ok(lines.join("\n"))
    }

    /// Looks at the container `id` and its task, and removes it where both allow it; the line that says so, none where
    /// it stays without a word.
    fn settled(
        self,
        of: &TestsOf,
        leftovers: &Leftovers<'_>,
        id: &ContainerId,
        now: Timestamp,
    ) -> Result<Option<String>, TestsError> {
        let Some(left) = leftovers.look(id)? else {
            return Ok(None);
        };
        if !of.closed(&left.task, self.closed_for, now)? {
            return Ok(None);
        }
        Ok(Some(match (left.label, self.removes) {
            (Label::OfImage, _) => format!("Kept {left}: the label came with its image."),
            (Label::Untold, _) => {
                format!(
                    "Kept {left}: its image is gone, so nobody can tell whether the label is its own."
                )
            }
            (Label::Own, false) => format!("Would remove {left}."),
            (Label::Own, true) => match leftovers.remove(id) {
                Ok(()) => format!("Removed {left}."),
                Err(error) => format!("Docker kept {left}: {error}"),
            },
        }))
    }
}
