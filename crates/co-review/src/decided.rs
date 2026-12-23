//! The owner's decisions where a member meets them: the brief of its rows, the task's page, and the board's count.

use std::collections::BTreeMap;

use co_core::company::OWNER;
use co_core::{Plan, Projects};
use co_ledger::decisions::{Held, Holding, LOG, Ledger, Level, Moment, PAGE, RowName, WORDS_DECIDE};
use co_store::store::{Store, Write};
use co_store::task::{Task, TaskFile, Tasks};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::company::{Company, CompanyError};

/// The day of `now`, as every end of a decision is held against it.
fn day(now: Timestamp) -> Date {
    now.to_zoned(TimeZone::UTC).date()
}

/// How many decisions of its own hold in each open task of `store` that has one.
pub fn holding_counts(store: &Store, projects: &Projects) -> Result<BTreeMap<String, usize>, CompanyError> {
    let ledger = Ledger::of(store)?;
    let moment = Moment::at(store, day(store.now()));
    let listing = store.tasks()?;
    let mut counts = BTreeMap::new();
    for task in listing.tasks.iter().filter(|task| task.open()) {
        let held = ledger.holding(task, projects, &moment).own.len();
        if held > 0 {
            counts.insert(task.id.clone(), held);
        }
    }
    Ok(counts)
}

impl Company<'_> {
    /// Prints the page of `task_id`'s decisions as `write` leaves its plan, its log and the ledger, in that write. A
    /// task no decision touches gets none, and a decision log that does not read leaves
    /// the page as it stands: the write
    /// matters more.
    pub fn print_decisions(&self, write: &mut Write<'_>, task_id: &str) -> Result<(), CompanyError> {
        let ledger: Ledger = match write.read_log(LOG.folder)?.parse() {
            Ok(ledger) => ledger,
            Err(error) => {
                tracing::warn!(%task_id, %error, "co-review: the decision log does not read; the task's page stays as it was");
                return Ok(());
            }
        };
        let task = write.load(task_id)?;
        let page = {
            let holding = ledger.holding(&task, &self.build.projects()?, &Moment::at(&*write, day(write.now())));
            if holding == Holding::default() {
                return Ok(());
            }
            holding.page(&task)
        };
        write.replace(task_id, PAGE, |_| Ok::<_, CompanyError>(page), PAGE.name())?;
        Ok(())
    }

    /// The decisions a member with the plan rows `lines` follows, a line each: the rows' own and, where the text `fits`
    /// with them, the whole task's; and how many more there are, with the commands that
    /// print them. Empty when there are
    /// none; a log that does not read is said in their place.
    pub(crate) fn decisions_for(
        &self,
        task: &Task,
        lines: &[String],
        fits: impl Fn(&str) -> bool,
    ) -> Result<String, CompanyError> {
        let Some(ledger) = self.ledger() else {
            return Ok(format!(
                "{OWNER}'s decisions are not listed here: their log does not read now.\n"
            ));
        };
        let projects = self.build.projects()?;
        let holding = ledger.holding(task, &projects, &Moment::at(self.store, day(self.store.now())));
        let rows = self.names(task, lines)?;
        let (naming, whole): (Vec<_>, Vec<_>) = holding.for_rows(&rows).partition(|held| names_rows(held));
        let more = More::of(task, &holding, &rows);
        let every = listed("your part", naming.iter().chain(&whole)) + &more.text();
        if fits(&every) {
            return Ok(every);
        }
        Ok(listed("your part", &naming) + &more.with_whole_task(task, whole.len()).text())
    }

    /// The decisions as the store holds them now, and none, with a warning, when their log does not read.
    fn ledger(&self) -> Option<Ledger> {
        Ledger::of(self.store)
            .inspect_err(|error| tracing::warn!(%error, "co-review: the decision log does not read"))
            .ok()
    }

    /// The names of the plan rows of `task` that read as one of `lines`.
    fn names(&self, task: &Task, lines: &[String]) -> Result<Vec<RowName>, CompanyError> {
        let plan = Plan::from(self.store.text(&task.id, TaskFile::Plan)?.as_str());
        let rows = plan.rows().into_iter().filter(|row| lines.contains(&row.line));
        Ok(rows.filter_map(|row| row.id().parse().ok()).collect())
    }

    /// The decisions that name one of the plan rows `lines`, a line each. Empty when none does, or when their log does
    /// not read.
    pub(crate) fn decisions_naming(&self, task: &Task, lines: &[String]) -> Result<String, CompanyError> {
        let Some(ledger) = self.ledger() else {
            return Ok(String::new());
        };
        let holding = ledger.holding(
            task,
            &self.build.projects()?,
            &Moment::at(self.store, day(self.store.now())),
        );
        let rows = self.names(task, lines)?;
        let naming: Vec<_> = holding.for_rows(&rows).filter(|held| names_rows(held)).collect();
        Ok(listed("them", &naming))
    }
}

/// Whether `held` names plan rows, and is not the whole task's.
fn names_rows(held: &Held<'_>) -> bool {
    matches!(held.reach.level(), Level::Task { rows, .. } if !rows.is_empty())
}

/// `held` under its heading, a line each, for `whom`. Empty when there is none.
fn listed<'h, 'l: 'h>(whom: &str, held: impl IntoIterator<Item = &'h &'h Held<'l>>) -> String {
    let lines: String = held.into_iter().map(|held| format!("- {}\n", held.line())).collect();
    match lines.is_empty() {
        true => lines,
        false => format!("{OWNER}'s decisions that hold for {whom}. {}\n{lines}", *WORDS_DECIDE),
    }
}

/// How many decisions a text leaves out, each part with the command that prints it.
struct More(Vec<String>);

impl More {
    /// Those that hold beside `rows`: for other rows, on the wider levels, and the ones nobody sorted.
    fn of(task: &Task, holding: &Holding<'_>, rows: &[RowName]) -> More {
        let mut parts = Vec::new();
        match holding.beside(rows) {
            0 => {}
            beside => parts.push(format!("{beside} for other rows (`co decision list {}`)", task.id)),
        }
        parts.extend(holding.wider_counts().into_iter().map(|(level, count)| {
            let of = match level {
                Level::Project(name) => format!("project:{name}"),
                Level::Company => "company".to_owned(),
                level => level.to_string(),
            };
            format!("{count} for {level} (`co decision list --for {of}`)")
        }));
        if holding.unsorted > 0 {
            parts.push(format!("{} not sorted yet (`co recall` finds them)", holding.unsorted));
        }
        More(parts)
    }

    /// These, led by the `count` that hold for the whole task.
    fn with_whole_task(mut self, task: &Task, count: usize) -> More {
        if count > 0 {
            let part = format!("{count} for the whole task (`co decision list {}`)", task.id);
            self.0.insert(0, part);
        }
        self
    }

    fn text(&self) -> String {
        match self.0.is_empty() {
            true => String::new(),
            false => format!("More of {OWNER}'s decisions: {}.\n", self.0.join(", ")),
        }
    }
}
