//! What merged requests left open: each finding that no review ended by the merge goes into its task's plan.
//! The log of the task says which findings stand in a row, so a pass after a restart writes none twice.

use std::{
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    ChangeName,
    CompanyRoles,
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
    task::TookFindings,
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
    fn write(
        &self,
        task: &TaskId,
        change: &ChangeName,
    ) -> Result<Vec<TookFindings>, Refusal>;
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

impl<W> LeftoverDuty<W> {
    /// What the member hears who has the row `took` of `task`, to which findings of `change` came; none where nobody has it.
    fn tells(
        &self,
        task: &str,
        change: &ChangeName,
        took: &TookFindings,
    ) -> Result<Option<Tell>, PassError> {
        let TookFindings { row, taker } = took;
        let (Some(taker), Ok(id)) = (taker, task.parse()) else {
            return Ok(None);
        };
        let member = self.staff.read(|_, roster| roster.member(taker).cloned())?;
        Ok(member.map(|member| {
            let of = Subtask {
                task: id,
                row: row.clone(),
            };
            let action = Action::work(CompanyRoles::position_of(&member.role), of);
            let text = format!(
                "The merge of {change} left small findings on a file of your row {row}. They stand at the end of its line in the \
                 plan now, and are mended with it: `co take {task} {row}` prints them."
            );
            Tell::notice(To::action(&member.session, action), text, Wake::Now)
        }))
    }
}

impl<W: WritesLeftover> Duty for LeftoverDuty<W> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "leftover";
    const EVERY: Duration = EVERY;
    type Told = ();
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, PassError> {
        let tasks = self.staff.read(|index, _| index.shared())?;
        let mut tries = Tries::default();
        let mut tells = Vec::new();
        for task in tasks.iter().filter(|task| task.open()) {
            for change in task.left_open() {
                let written = task
                    .id
                    .parse()
                    .map_err(Refusal::of)
                    .and_then(|id| self.writer.write(&id, &change));
                match &written {
                    Ok(rows) if rows.is_empty() => {}
                    Ok(rows) => {
                        let ids: Vec<&str> =
                            rows.iter().map(|one| one.row.as_str()).collect();
                        tracing::info!(task = %task.id, %change, rows = ids.join(", "), "co_watch::leftover: its open findings are in the plan");
                        for one in rows {
                            tells.extend(self.tells(&task.id, &change, one)?);
                        }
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
        Ok(tells)
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
