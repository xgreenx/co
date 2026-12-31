//! The rows that a member found not to work once they were done, for those who lead them.
//!
//! Each is told once: its task's lead is asked how the row goes on, and the managers read it beside. A line has what was
//! seen and how the row goes on; a row that was given up has none. The passes read the tasks' logs, so what was said while
//! nothing listened is told by the next.

use std::{
    collections::BTreeMap,
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Found,
    MANAGER,
    OneLine as _,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
    msg::notices::WatcherSends,
};
use co_store::{
    Row,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        EndedLook,
        Task,
        Tasks as _,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    day::DAY,
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        news::CountNews,
    },
};

/// The duty: one pass at each change of a task.
pub struct LookTells {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// Tells of the store's changes.
    pub sends: WatcherSends,
    /// The store, whose plans it reads.
    pub store: Arc<ReadStore>,
}

/// What the duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LookTold {
    /// When it was said of each row that it does not work, by `T-0001/Menu`.
    #[serde(default)]
    failed: BTreeMap<String, At>,
}

impl LookTells {
    /// How the row `id` of `task` goes on, which does not work; none of one that was given up.
    fn goes_on(&self, task: &Task, id: &str) -> Result<Option<String>, StoreError> {
        let plan = self.store.plan(&task.id)?;
        let row = plan.of_id(id).next();
        if row.is_some_and(Row::dropped) {
            return Ok(None);
        }
        Ok(Some(match row {
            _ if !task.open() => {
                "Its task is closed, so the mend needs a new one.".to_owned()
            }
            None => "No row of the plan has its name now.".to_owned(),
            Some(row) if row.ended() => "The row stands as done.".to_owned(),
            Some(row) => match row.taker() {
                Some(name) => format!("{name} has the row."),
                None => format!(
                    "The row is open before all others, for: {}.",
                    row.owner.trim()
                ),
            },
        }))
    }

    /// Who found with `look` that the row `name` does not work, what they saw, and how the row `goes_on`.
    fn line(name: &str, look: &EndedLook, goes_on: &str) -> String {
        let (Found::Works(saw) | Found::Fails(saw)) = &look.found;
        format!(
            "\n- **{name}** does not work, as {} saw: {}\n  {goes_on}",
            look.by.as_deref().unwrap_or("somebody"),
            saw.one_line()
        )
    }

    /// Each row of `task` that was found not to work and is not in `before`, as a line. Each goes into `told`, but for one
    /// whose plan does not read.
    fn failed(
        &self,
        task: &Task,
        before: &BTreeMap<String, At>,
        told: &mut BTreeMap<String, At>,
    ) -> Vec<String> {
        let mut found = Vec::new();
        for (row, look) in task.failed_looks() {
            let name = format!("{}/{row}", task.id);
            if before.get(&name) != Some(&look.at) {
                match self.goes_on(task, row) {
                    Ok(goes_on) => found
                        .extend(goes_on.map(|goes_on| Self::line(&name, look, &goes_on))),
                    Err(error) => {
                        tracing::warn!(row = name, %error, "co_watch::looktells: a plan did not read, so its row is told at the next pass");
                        continue;
                    }
                }
            }
            told.insert(name, look.at);
        }
        found
    }
}

impl Duty for LookTells {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "look-tells";
    const EVERY: Duration = DAY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = LookTold;
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn pass(
        &mut self,
        told: &mut LookTold,
        _now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let limits = self.sends.settings.now().limits.clone();
        let tasks: Vec<(Arc<Task>, String)> = self.staff.read(|index, roster| {
            let gone = roster.gone(&limits);
            let failed = index.shared().into_iter();
            let failed = failed.filter(|task| task.failed_looks().next().is_some());
            failed
                .map(|task| {
                    let lead = task.lead(&gone).unwrap_or(MANAGER).to_owned();
                    (task, lead)
                })
                .collect()
        })?;
        let mut stand = BTreeMap::new();
        let mut failed: BTreeMap<&str, String> = BTreeMap::new();
        for (task, lead) in &tasks {
            let found = self.failed(task, &told.failed, &mut stand);
            if !found.is_empty() {
                *failed.entry(lead).or_default() += &found.concat();
            }
        }
        let mut tells = Vec::new();
        for (lead, rows) in &failed {
            let ask = format!(
                "**Members found done rows that do not work.** Say of each how it goes on: whether its text stands, and who \
                 mends it.{rows}"
            );
            tells.push(Tell::act(*lead, ask, Wake::Now));
            if *lead != MANAGER {
                let word = format!(
                    "**Members found done rows that do not work.** Their lead is asked how each goes on.{rows}"
                );
                tells.push(Tell::notice(MANAGER, word, Wake::Ride));
            }
        }
        told.failed = stand;
        Ok(tells)
    }
}
