//! What merged requests left open goes into plans: what a person merged over at once into that of its own task, and what the
//! reviews left for later in rows of many. The log of the tasks says which findings stand in a row, so a pass after a restart
//! writes none twice.

use std::{
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    ChangeName,
    Refusal,
    TaskId,
};
use co_messages::{
    members::KeptStaff,
    msg::notices::WatcherSends,
};
use jiff::Timestamp;

use crate::{
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        news::CountNews,
    },
    tried::{
        Tried,
        Tries,
        TryKey,
    },
};

/// How often the merged requests are read with no change of a task, at least: a row falls due by the clock, and a write that
/// failed is tried again.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// Who hears of a write that failed again and again, where the task has no team lead.
const HEARS: &str = co_core::MANAGER;

/// Writes the rows into the plans.
pub trait WritesLeftover: Send + 'static {
    /// Writes what a person merged over with `change` of `task` into its plan, and answers the row that holds it.
    fn write(
        &self,
        task: &TaskId,
        change: &ChangeName,
    ) -> Result<Option<String>, Refusal>;

    /// The tasks into whose plans rows of findings for later go now.
    fn due(&self) -> Result<Vec<TaskId>, Refusal>;

    /// Writes those rows into the plan of `task`, and answers them.
    fn write_later(&self, task: &TaskId) -> Result<Vec<String>, Refusal>;
}

/// The duty: one pass at each change of a task.
pub struct LeftoverDuty<W> {
    /// The staff, whose tasks the pass reads.
    pub staff: Arc<KeptStaff>,
    /// Whose news of the store brings a pass.
    pub sends: WatcherSends,
    /// Writes the rows.
    pub writer: W,
    /// Each write of the last pass.
    pub tried: Vec<Tried>,
}

impl<W: WritesLeftover> Duty for LeftoverDuty<W> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "left-findings";
    const EVERY: Duration = EVERY;
    type Told = ();
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn pass(&mut self, _: &mut (), _: Timestamp) -> Result<Vec<Tell>, PassError> {
        let tasks = self.staff.read(|index, _| index.shared())?;
        let mut tries = Tries::default();
        for task in tasks.iter().filter(|task| task.open()) {
            for change in task.left_for_now().into_iter().map(|left| left.change) {
                let id = task.id.parse().map_err(Refusal::of);
                let written = id.and_then(|id| self.writer.write(&id, &change));
                match &written {
                    Ok(row) => {
                        tracing::info!(task = %task.id, %change, ?row, "co_watch::leftover: what a person merged over is in this row");
                    }
                    Err(error) => {
                        tracing::warn!(task = %task.id, %change, %error, "co_watch::leftover: it is tried again at the next pass");
                    }
                }
                tries.add(
                    TryKey::of("findings", format_args!("{} {change}", task.id)),
                    format!("the row of {} for the open findings on {change}", task.id),
                    HEARS,
                    written.err().map(|error| error.to_string()),
                );
            }
        }
        let due = self.writer.due();
        tries.add(
            TryKey::of("findings", "due"),
            "which findings for later go into rows".to_owned(),
            HEARS,
            due.as_ref().err().map(ToString::to_string),
        );
        for task in due.unwrap_or_default() {
            let written = self.writer.write_later(&task);
            match &written {
                Ok(rows) => {
                    tracing::info!(%task, ?rows, "co_watch::leftover: findings for later are in these rows");
                }
                Err(error) => {
                    tracing::warn!(%task, %error, "co_watch::leftover: findings for later wait for the next pass");
                }
            }
            tries.add(
                TryKey::of("findings", format_args!("later {task}")),
                format!("the rows of {task} for the findings for later"),
                HEARS,
                written.err().map(|error| error.to_string()),
            );
        }
        self.tried = tries.all();
        Ok(Vec::new())
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
