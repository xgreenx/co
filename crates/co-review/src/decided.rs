//! The owner's decisions where a member meets them: the counts in its brief, the task's page, and the board's count.

use std::collections::BTreeMap;
use std::fmt;

use co_core::company::OWNER;
use co_ledger::Projects;
use co_ledger::decisions::{Holding, Ledger, Level, Line, Moment, PAGE};
use co_store::log::LogRow as _;
use co_store::store::{ReadStore, Write};
use co_store::task::{Task, Tasks};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::company::{Company, CompanyError};

/// The day of `now`, as every end of a decision is held against it.
fn day(now: Timestamp) -> Date {
    now.to_zoned(TimeZone::UTC).date()
}

/// The owner's decisions as a store holds them.
pub trait Holdings {
    /// How many decisions of its own hold in each open task that has one.
    fn holding_counts(&self, projects: &Projects) -> Result<BTreeMap<String, usize>, CompanyError>;
}

impl Holdings for ReadStore {
    fn holding_counts(&self, projects: &Projects) -> Result<BTreeMap<String, usize>, CompanyError> {
        let ledger = Ledger::of(self)?;
        let moment = Moment::at(self, day(self.now()));
        let listing = self.tasks()?;
        let mut counts = BTreeMap::new();
        for task in listing.iter().filter(|task| task.open()) {
            let held = ledger.holding(task, projects, &moment).own.len();
            if held > 0 {
                counts.insert(task.id.clone(), held);
            }
        }
        Ok(counts)
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Prints the page of `task_id`'s decisions as `write` leaves its plan, its log and the ledger, in that write. A
    /// task no decision touches gets none, and a decision log that does not read leaves
    /// the page as it stands: the write
    /// matters more.
    pub fn print_decisions(&self, write: &mut Write<'_>, task_id: &str) -> Result<(), CompanyError> {
        let ledger: Ledger = match Line::log_text(write)?.parse() {
            Ok(ledger) => ledger,
            Err(error) => {
                tracing::warn!(%task_id, %error, "co-review: the decision log does not read; the task's page stays as it was");
                return Ok(());
            }
        };
        let task = write.load(task_id)?;
        let page = {
            let holding = ledger.holding(
                &task,
                &Projects::of(self.build)?,
                &Moment::at(&*write, day(write.now())),
            );
            if holding == Holding::default() {
                return Ok(());
            }
            holding.page(&task)
        };
        write.replace(task_id, PAGE, |_| Ok::<_, CompanyError>(page), PAGE.name())?;
        Ok(())
    }

    /// What a member of `task` hears of the owner's decisions in its brief: that those for its rows come with its next
    /// turn, and how many hold more widely, with the commands that print them. A log that does not read is said in
    /// their place.
    pub(crate) fn wider_decisions(&self, task: &Task) -> Result<String, CompanyError> {
        let Some(ledger) = self.ledger() else {
            return Ok(format!(
                "{OWNER}'s decisions are not counted here: their log does not read now.\n"
            ));
        };
        let projects = Projects::of(self.build)?;
        let holding = ledger.holding(
            task,
            &projects,
            &Moment::at(self.store.as_ref(), day(self.store.as_ref().now())),
        );
        Ok(Wider(&holding).to_string())
    }

    /// The decisions as the store holds them now, and none, with a warning, when their log does not read.
    fn ledger(&self) -> Option<Ledger> {
        Ledger::of(self.store.as_ref())
            .inspect_err(|error| tracing::warn!(%error, "co-review: the decision log does not read"))
            .ok()
    }
}

/// The decisions that hold more widely than for one task, counted, each part with the command that prints it.
struct Wider<'h, 'l>(&'h Holding<'l>);

impl fmt::Display for Wider<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = Vec::new();
        parts.extend(self.0.wider_counts().into_iter().map(|(level, count)| {
            let of = match level {
                Level::Project(name) => format!("project:{name}"),
                Level::Company => "company".to_owned(),
                level => level.to_string(),
            };
            format!("{count} for {level} (`co decision list --for {of}`)")
        }));
        if self.0.unsorted > 0 {
            parts.push(format!("{} not sorted yet (`co recall` finds them)", self.0.unsorted));
        }
        if parts.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "{OWNER}'s decisions for your open rows come with your next turn. Beside them: {}.",
            parts.join(", ")
        )
    }
}
