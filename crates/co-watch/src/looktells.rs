//! What becomes of the looks at merged rows, for those who lead them.
//!
//! A look that found a row not to work is told once: its task's lead is asked how the row goes on, and the managers read it
//! beside. Each line has what was seen and who takes the row. The passes read the failed looks from the tasks' logs, so one
//! that ended while nothing listened is told by the next.
//!
//! The looks that are open for [`WEEK`] or longer go to their tasks' leads once a week, each lead's in one list, with who
//! has each or what it waits for.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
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
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    day::{
        DAY,
        NextDay as _,
    },
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        news::CountNews,
    },
};

/// How long a look is open before its lead hears of it, and how long until the next list.
const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);

/// The duty: one pass at each change of a task, and as each UTC day starts.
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
    /// When each failed look ended that was told, by `T-0001/Menu`.
    #[serde(default)]
    failed: BTreeMap<String, At>,
    /// When each lead last got the list of its old looks.
    #[serde(default)]
    listed: BTreeMap<String, Timestamp>,
}

/// A row that a look found not to work.
struct Failed {
    /// Its name, `T-0001/Menu`.
    row: String,
    /// Who looked, what they saw, and who takes the row.
    line: String,
}

/// The failed looks of one message, a line each.
struct FailedList<'f>(&'f [Failed]);

impl fmt::Display for FailedList<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for Failed { row, line } in self.0 {
            write!(f, "\n- **{row}** {line}")?;
        }
        Ok(())
    }
}

impl LookTells {
    /// Who takes `row` of `task`, which does not work.
    fn taker(&self, task: &Task, row: &str) -> Result<String, StoreError> {
        if !task.open() {
            return Ok("Its task is closed, so the mend needs a new one.".to_owned());
        }
        let plan = self.store.plan(&task.id)?;
        Ok(match plan.of_id(row).next() {
            None => "No row of the plan has its name now.".to_owned(),
            Some(row) if row.ended() => {
                "The row stands as done, so nobody takes it.".to_owned()
            }
            Some(row) => match row.taker() {
                Some(name) => format!("{name} has the row."),
                None => format!(
                    "The row is open before all others, for: {}.",
                    row.own_part().trim()
                ),
            },
        })
    }

    /// The looks of `task` that failed and are not in `before`, each once its plan reads; those that stay in `told`.
    fn failed(
        &self,
        task: &Task,
        before: &BTreeMap<String, At>,
        told: &mut BTreeMap<String, At>,
    ) -> Vec<Failed> {
        let mut found = Vec::new();
        for (row, look) in task.failed_looks() {
            let name = format!("{}/{row}", task.id);
            if before.get(&name) != Some(&look.at) {
                let takes = match self.taker(task, row) {
                    Ok(takes) => takes,
                    Err(error) => {
                        tracing::warn!(row = name, %error, "co_watch::looktells: a plan did not read, so its failed look is told at the next pass");
                        continue;
                    }
                };
                let (Found::Works(saw) | Found::Fails(saw)) = &look.found;
                found.push(Failed {
                    row: name.clone(),
                    line: format!(
                        "does not work, as {} saw: {} {takes}",
                        look.by.as_deref().unwrap_or("somebody"),
                        saw.one_line()
                    ),
                });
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
    type Told = LookTold;
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        now.next_day()
    }

    fn pass(
        &mut self,
        told: &mut LookTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let limits = self.sends.settings.now().limits.clone();
        let tasks: Vec<(Arc<Task>, String)> = self.staff.read(|index, roster| {
            let gone = roster.gone(&limits);
            let looked = index.shared().into_iter().filter(|task| {
                task.looked_rows().next().is_some()
                    || task.failed_looks().next().is_some()
            });
            looked
                .map(|task| {
                    let lead = task.lead(&gone).unwrap_or(MANAGER).to_owned();
                    (task, lead)
                })
                .collect()
        })?;
        let mut stand = BTreeMap::new();
        let mut failed: BTreeMap<&str, Vec<Failed>> = BTreeMap::new();
        let mut old: BTreeMap<&str, Vec<(At, String)>> = BTreeMap::new();
        for (task, lead) in &tasks {
            let found = self.failed(task, &told.failed, &mut stand);
            if !found.is_empty() {
                failed.entry(lead).or_default().extend(found);
            }
            for row in task.looked_rows() {
                let open = task.open_look(row).filter(|look| {
                    now.duration_since(Timestamp::from(look.opened)) >= WEEK
                });
                if let (Some(look), Some(tells)) = (open, task.look_tells(row)) {
                    let line = format!(
                        "\n- {}/{row}, open since {}: {tells}",
                        task.id, look.opened
                    );
                    old.entry(lead).or_default().push((look.opened, line));
                }
            }
        }
        let mut tells = Vec::new();
        for (lead, rows) in &failed {
            let rows = FailedList(rows);
            let ask = format!(
                "**Live looks found rows that do not work.** Say of each how it goes on: whether its text stands, and who \
                 mends it.{rows}"
            );
            tells.push(Tell::ask(*lead, ask, Wake::Now));
            if *lead != MANAGER {
                let word = format!(
                    "**Live looks found rows that do not work.** Their lead is asked how each goes on.{rows}"
                );
                tells.push(Tell::notice(MANAGER, word, Wake::Now));
            }
        }
        let leads: BTreeSet<&str> = old.keys().copied().collect();
        told.listed.retain(|lead, _| leads.contains(&**lead));
        for (lead, mut looks) in old {
            let last = told.listed.get(lead);
            if last.is_some_and(|last| now.duration_since(*last) < WEEK) {
                continue;
            }
            looks.sort();
            let lines: String = looks.into_iter().map(|(_, line)| line).collect();
            let text = format!(
                "**These looks at your merged rows are open for a week or longer.** One that nothing will ever show ends \
                 with what can be seen instead.{lines}"
            );
            tells.push(Tell::notice(lead, text, Wake::Now));
            told.listed.insert(lead.to_owned(), now);
        }
        told.failed = stand;
        Ok(tells)
    }
}
