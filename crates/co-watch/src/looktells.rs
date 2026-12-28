//! What becomes of the looks at merged rows, for those who lead them.
//!
//! A look that found a row not to work is told once: its task's lead is asked how the row goes on, and the managers read it
//! beside. One that saw a row work and said nothing of a part of it goes to the lead alone. Each line has what was seen and
//! how the row goes on; a row that was given up has none. The passes read the looks from the tasks' logs, so one that ended
//! while nothing listened is told by the next.
//!
//! The looks that are open for [`WEEK`] or longer go to their tasks' leads once a week, each lead's in one list, with who
//! has each or what it waits for.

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
    /// When each look ended that was told as failed or not whole, by `T-0001/Menu`.
    #[serde(default)]
    failed: BTreeMap<String, At>,
    /// When each lead got the list of its old looks, for a week.
    #[serde(default)]
    listed: BTreeMap<String, Timestamp>,
}

impl LookTells {
    /// How the row `id` of `task` goes on, which `look` did not see work whole; none of one that was given up.
    fn goes_on(
        &self,
        task: &Task,
        id: &str,
        look: &EndedLook,
    ) -> Result<Option<String>, StoreError> {
        let plan = self.store.plan(&task.id)?;
        let row = plan.of_id(id).next();
        if row.is_some_and(Row::dropped) {
            return Ok(None);
        }
        let again = format!("`bin/co look again {} {id}`", task.id);
        Ok(Some(match row {
            _ if !look.found.fails() => format!(
                "Nothing was said of: {} {again} has it looked at once more.",
                look.unsaid.join(" ")
            ),
            _ if !task.open() => {
                "Its task is closed, so the mend needs a new one.".to_owned()
            }
            None => "No row of the plan has its name now.".to_owned(),
            Some(row) if row.ended() => format!(
                "The row stands as done, so nobody takes it. Once it is mended, {again} has it looked at once more."
            ),
            Some(row) => match row.taker() {
                Some(name) => format!("{name} has the row."),
                None => format!(
                    "The row is open before all others, for: {}.",
                    row.owner.trim()
                ),
            },
        }))
    }

    /// What `look` at the row `name` saw, of each part too, and how the row `goes_on`.
    fn line(name: &str, look: &EndedLook, goes_on: &str) -> String {
        let (works, saw) = match &look.found {
            Found::Works(saw) => ("works, but was not seen whole", saw),
            Found::Fails(saw) => ("does not work", saw),
        };
        let shown = look.shown.iter();
        let shown = shown
            .map(|part| format!("\n  - {} Seen: {}", part.says, part.saw.one_line()));
        format!(
            "\n- **{name}** {works}, as {} saw: {}{}\n  {goes_on}",
            look.by.as_deref().unwrap_or("somebody"),
            saw.one_line(),
            shown.collect::<String>()
        )
    }

    /// Each look of `task` that did not see its row work whole and is not in `before`: whether the row fails, and as a line
    /// who looked, what they saw, of each part too, and how the row goes on. Each goes into `told`, but for one whose plan
    /// does not read.
    fn unsettled(
        &self,
        task: &Task,
        before: &BTreeMap<String, At>,
        told: &mut BTreeMap<String, At>,
    ) -> Vec<(bool, String)> {
        let mut found = Vec::new();
        for (row, look) in task.unsettled_looks() {
            let name = format!("{}/{row}", task.id);
            if before.get(&name) != Some(&look.at) {
                let goes_on = match self.goes_on(task, row, look) {
                    Ok(goes_on) => goes_on,
                    Err(error) => {
                        tracing::warn!(row = name, %error, "co_watch::looktells: a plan did not read, so its look is told at the next pass");
                        continue;
                    }
                };
                let line = goes_on.map(|goes_on| {
                    (look.found.fails(), Self::line(&name, look, &goes_on))
                });
                found.extend(line);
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
                    || task.unsettled_looks().next().is_some()
            });
            looked
                .map(|task| {
                    let lead = task.lead(&gone).unwrap_or(MANAGER).to_owned();
                    (task, lead)
                })
                .collect()
        })?;
        let mut stand = BTreeMap::new();
        let mut unsettled: BTreeMap<&str, Vec<(bool, String)>> = BTreeMap::new();
        let mut old: BTreeMap<&str, Vec<(At, String)>> = BTreeMap::new();
        for (task, lead) in &tasks {
            let found = self.unsettled(task, &told.failed, &mut stand);
            if !found.is_empty() {
                unsettled.entry(lead).or_default().extend(found);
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
        for (lead, rows) in &unsettled {
            let lines: String = rows.iter().map(|(_, line)| line.as_str()).collect();
            let ask = format!(
                "**Live looks did not see each row work.** Say of each how it goes on: whether its text stands, who mends \
                 what does not work, and whether a part without a word is looked at.{lines}"
            );
            tells.push(Tell::ask(*lead, ask, Wake::Now));
            let failed = rows.iter().filter(|(fails, _)| *fails);
            let rows: String = failed.map(|(_, line)| line.as_str()).collect();
            if *lead != MANAGER && !rows.is_empty() {
                let word = format!(
                    "**Live looks found rows that do not work.** Their lead is asked how each goes on.{rows}"
                );
                tells.push(Tell::notice(MANAGER, word, Wake::Now));
            }
        }
        told.listed
            .retain(|_, last| now.duration_since(*last) < WEEK);
        for (lead, mut looks) in old {
            if told.listed.contains_key(lead) {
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
