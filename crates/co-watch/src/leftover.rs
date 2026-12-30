//! What merged requests left open: each finding that no review ended by the merge goes into its task's plan as a
//! row. The log of the task says which findings stand in a row, so a pass after a restart writes none
//! twice, and one that comes after its request merged goes into a row of its own.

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

/// How often the merged requests are read with no change of a task, at least: a write that failed is tried again.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// Who hears of a write that failed again and again, where the task has no team lead.
const HEARS: &str = co_core::MANAGER;

/// Writes the rows into the plans.
pub trait WritesLeftover: Send + 'static {
    /// Writes what the merged `change` of `task` left open into its plan, and answers the row's id; none where nothing is
    /// left.
    fn write(
        &self,
        task: &TaskId,
        change: &ChangeName,
    ) -> Result<Option<String>, Refusal>;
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
    const NAME: &'static str = "leftover";
    const EVERY: Duration = EVERY;
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = ();
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, PassError> {
        let tasks = self.staff.read(|index, _| index.shared())?;
        let mut tries = Tries::default();
        for task in tasks.iter().filter(|task| task.open()) {
            for change in task.left_open() {
                let written = task
                    .id
                    .parse()
                    .map_err(Refusal::of)
                    .and_then(|id| self.writer.write(&id, &change));
                match &written {
                    Ok(Some(row)) => {
                        tracing::info!(task = %task.id, %change, row, "co_watch::leftover: its open findings are a row");
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(task = %task.id, %change, %error, "co_watch::leftover: they are tried again at the next pass");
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
        self.tried = tries.all();
        Ok(Vec::new())
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
