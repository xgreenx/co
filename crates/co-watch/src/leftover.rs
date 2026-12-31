//! What merged requests left open: each finding that no review ended by the merge goes into its task's plan.
//! The log of the task says which findings stand in a row, so a pass after a restart writes none twice.

use std::{
    collections::BTreeMap,
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    ChangeName,
    CompanyRoles,
    Leftover,
    Refusal,
    TaskId,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
    msg::notices::WatcherSends,
};
use co_store::{
    action::Action,
    order::Subtask,
    task::Task,
};
use jiff::Timestamp;

use crate::{
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        To,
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
    /// Writes what the merged `change` of `task` left open into its plan, and answers the rows that hold it.
    fn write(&self, task: &TaskId, change: &ChangeName) -> Result<Vec<String>, Refusal>;
}

/// For each task, how many of the lines that say which findings a row holds were told to who has the row.
pub type LeftoverTold = BTreeMap<String, usize>;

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

impl<W> LeftoverDuty<W> {
    /// What the members hear of `task` who have a row that took findings beside its own, by the lines behind the first `told`.
    fn tells(&self, task: &Task, told: usize) -> Result<Vec<Tell>, PassError> {
        let held: Vec<&Leftover> = task.held_in_rows().collect();
        let mut tells = Vec::new();
        for (at, one) in held.iter().enumerate().skip(told) {
            let row = &one.row;
            // The first line of a row is of its making.
            let is_new = held.iter().take(at).all(|before| before.row != *row);
            let (false, Some(take), Ok(id)) =
                (is_new, task.row_takes.get(row), task.id.parse())
            else {
                continue;
            };
            let member = self
                .staff
                .read(|_, roster| roster.member(&take.name).cloned())?;
            let Some(member) = member else {
                continue;
            };
            let of = Subtask {
                task: id,
                row: row.clone(),
            };
            let action = Action::work(CompanyRoles::position_of(&member.role), of);
            let text = format!(
                "The merge of {} left small findings on a file of your row {row}. They stand at the end of its line in the \
                 plan now, and are mended with it: `co take {} {row}` prints them.",
                one.url.of(task).first(),
                task.id
            );
            let to = To::action(&member.session, action);
            tells.push(Tell::notice(to, text, Wake::Now));
        }
        Ok(tells)
    }
}

impl<W: WritesLeftover> Duty for LeftoverDuty<W> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "leftover";
    const EVERY: Duration = EVERY;
    type Told = LeftoverTold;
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn pass(
        &mut self,
        told: &mut LeftoverTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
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
                    Ok(rows) => {
                        tracing::info!(task = %task.id, %change, ?rows, "co_watch::leftover: its open findings are in these rows");
                    }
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
        // Read from the log, so what a turn wrote before it failed is told at the next one.
        let tasks = self.staff.read(|index, _| index.shared())?;
        let mut tells = Vec::new();
        for task in tasks.iter().filter(|task| !task.held.is_empty()) {
            let before = told.insert(task.id.clone(), task.held.len());
            if task.open() {
                tells.extend(self.tells(task, before.unwrap_or_default())?);
            }
        }
        Ok(tells)
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
