//! `co decision list`: the decisions that hold, read from the log and the plan at that moment.

use clap::Args;
use co_core::{
    Refusal,
    TaskId,
};
use co_ledger::{
    Projects,
    decisions::{
        Held,
        Ledger,
        Level,
        Moment,
        RowName,
        WORDS_DECIDE,
    },
};
use co_store::task::Tasks as _;

use super::Whom;
use crate::cmd::ledger::Office;

/// `co decision list`.
#[derive(Debug, Args)]
pub struct DecisionList {
    /// The task, with what holds more widely for its repositories counted.
    #[arg(required_unless_present = "level")]
    pub task: Option<TaskId>,
    /// Only those for this row and for the whole task.
    #[arg(long, requires = "task")]
    pub row: Option<RowName>,
    /// Those of a repository, a project or the company: owner/repository, project:<name> or company.
    #[arg(long = "for", id = "level", conflicts_with = "task")]
    pub level: Option<Level>,
}

impl DecisionList {
    /// The decisions that hold, a line each without the owner's words, then how many more there are and where.
    pub fn run(self, office: &Office<'_>) -> Result<String, Refusal> {
        let ledger = Ledger::of(office.store)?;
        let moment = Moment::at(office.store, office.today());
        let mut lines = Vec::new();
        let (held, unsorted) = match (&self.level, &self.task) {
            (Some(level), _) => {
                let holding = ledger.holding_for(level, &moment);
                lines.extend(holding.own.iter().map(Held::line));
                (lines.len(), holding.unsorted)
            }
            (None, Some(task)) => {
                office.shown("what is decided", task)?;
                let task = office.store.load(task.as_str())?;
                let moment = moment.knowing([(task.id.clone(), task.open())]);
                let holding =
                    ledger.holding(&task, &Projects::of(office.build)?, &moment);
                let held = match self.row {
                    Some(row) => {
                        let rows = [row];
                        lines.extend(holding.for_rows(&rows).map(Held::line));
                        let held = lines.len();
                        let beside = holding.beside(&rows);
                        if beside > 0 {
                            lines.push(format!(
                                "For other rows: {beside}. `co decision list {}`",
                                task.id
                            ));
                        }
                        held
                    }
                    None => {
                        lines.extend(holding.own.iter().map(Held::line));
                        lines.len()
                    }
                };
                for (level, count) in holding.wider_counts() {
                    lines.push(format!(
                        "For {level}: {count}. `co decision list --for {}`",
                        Whom::Wider(level.clone())
                    ));
                }
                (held, holding.unsorted)
            }
            (None, None) => (0, 0),
        };
        match held {
            0 => lines.insert(0, "None holds.".to_owned()),
            _ => lines.insert(0, WORDS_DECIDE.to_string()),
        }
        if unsorted > 0 {
            lines.push(format!(
                "Not sorted yet: {unsorted}. `co recall` finds them."
            ));
        }
        lines.push(String::new());
        Ok(lines.join("\n"))
    }
}
