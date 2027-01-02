//! `co decision sort`: for whom recorded decisions hold and what ends them, one by flags or many from a file.

use std::collections::BTreeSet;

use clap::Args;
use co_core::{
    DecisionId,
    Refusal,
};
use co_ledger::{
    Projects,
    Signature,
    decisions::{
        Ends,
        Ledger,
        Level,
        Reach,
        Sorting,
    },
    notes::Notes,
};
use serde::Deserialize;

use super::{
    ForRows,
    ReachFlags,
    Until,
    Whom,
};
use crate::cmd::{
    ledger::Pen,
    msg::BodyFile,
};

/// `co decision sort`.
#[derive(Debug, Args)]
pub struct DecisionSort {
    /// P-….
    #[arg(required_unless_present = "file")]
    pub id: Option<DecisionId>,
    /// For whom it holds, and until when; `--for` names the task.
    #[command(flatten)]
    pub reach: ReachFlags,
    /// What was decided, in place of the line it was recorded with.
    #[arg(long)]
    pub settles: Option<String>,
    /// Many at once, a JSON object a line, none written while one is refused: id, level (task, repository, project or
    /// company), name (the task, the repository or the project), row ("N1,N2" or null), ends, and when needed
    /// replaced_by (["P-…"]) and settles.
    #[arg(long, conflicts_with_all = ["id", "whom", "rows", "ends", "settles"])]
    pub file: Option<BodyFile>,
}

/// One decision sorted.
struct Sorted {
    id: DecisionId,
    sorting: Sorting,
    replaced_by: Vec<DecisionId>,
}

/// A line of the file.
#[derive(Debug, Deserialize)]
struct FileLine {
    id: DecisionId,
    level: LevelName,
    name: Option<String>,
    row: Option<String>,
    ends: String,
    replaced_by: Option<Vec<DecisionId>>,
    settles: Option<String>,
}

/// The kind of level a line of the file names.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LevelName {
    Task,
    Repository,
    Project,
    Company,
}

impl DecisionSort {
    /// Records each under one store lock, the caller checked as the manager first. Every refusal is named at once, and
    /// then nothing is written.
    pub fn run(self, office: &Pen<'_>) -> Result<String, Refusal> {
        let sorted = self.sorted()?;
        let projects = Projects::of(office.build)?;
        let approvals = &office.config.approvals;
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            let by = office.caller()?;
            let ledger = Ledger::of(write)?;
            let mut refused = Vec::new();
            let mut lines = Vec::new();
            let mut seen = BTreeSet::new();
            for Sorted {
                id,
                sorting,
                replaced_by,
            } in &sorted
            {
                let unknown = replaced_by
                    .iter()
                    .find(|new| ledger.recorded(**new).is_none());
                if !seen.insert(*id) {
                    refused.push(format!("{id}: named twice"));
                    continue;
                }
                let line = match unknown {
                    Some(new) => {
                        Err(Refusal::new(format!("{new} is no decision of the ledger")))
                    }
                    None => sorting
                        .reach
                        .check(&*write, &projects)
                        .map_err(Refusal::from)
                        .and_then(|()| {
                            ledger.sort(
                                *id,
                                sorting.clone(),
                                Signature {
                                    by: &by,
                                    at: office.now,
                                },
                                approvals,
                            )
                        }),
                };
                match line {
                    Ok(line) => lines.push(line),
                    Err(error) => refused.push(format!("{id}: {error}")),
                }
            }
            if !refused.is_empty() {
                return Err(Refusal::new(format!(
                    "nothing is written:\n{}",
                    refused.join("\n")
                )));
            }
            write.add_rows(&lines, "decisions sorted")?;
            let after = Ledger::of(write)?;
            let mut ended = Vec::new();
            for Sorted {
                id, replaced_by, ..
            } in &sorted
            {
                if !replaced_by.is_empty() && after.replacing(*id).is_empty() {
                    let news: Vec<String> =
                        replaced_by.iter().map(ToString::to_string).collect();
                    let why = format!("replaced by {}", news.join(", "));
                    ended.push(after.end(
                        *id,
                        &why,
                        Signature {
                            by: &by,
                            at: office.now,
                        },
                        approvals,
                    )?);
                }
            }
            write.add_rows(&ended, "replaced decisions ended")?;
            let notes = Notes::legible(write)?;
            let mut lines = Vec::new();
            for Sorted { id, .. } in &sorted {
                let signature = Signature {
                    by: &by,
                    at: office.now,
                };
                let why = format!("{id} was sorted anew");
                lines.extend(notes.end_judged(*id, &why, signature, approvals)?);
            }
            write.add_rows(&lines, "notes a decision touches")?;
            let touched = sorted
                .iter()
                .flat_map(|one| [ledger.recorded(one.id), after.recorded(one.id)]);
            office.print_pages(write, touched.flatten())?;
            Ok(match sorted.as_slice() {
                [one] => format!(
                    "{}: {}, {}\n",
                    one.id,
                    one.sorting.reach.level(),
                    one.sorting.reach.ends()
                ),
                many => format!("{} decisions sorted\n", many.len()),
            })
        })
    }

    /// What the flags or the file name, each line of the file read and its faults named together.
    fn sorted(self) -> Result<Vec<Sorted>, Refusal> {
        let Some(file) = self.file else {
            let id = self
                .id
                .ok_or_else(|| Refusal::new("name the decision: P-…"))?;
            let reach = self.reach.reach(None)?.ok_or_else(|| {
                Refusal::new("say --for and --ends, and for a task --rows N1,N2 or all")
            })?;
            let settles = self.settles;
            return Ok(vec![Sorted {
                id,
                sorting: Sorting { reach, settles },
                replaced_by: Vec::new(),
            }]);
        };
        let mut sorted = Vec::new();
        let mut refused = Vec::new();
        for (at, line) in file
            .read()?
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
        {
            let read = serde_json::from_str::<FileLine>(line)
                .map_err(|error| Refusal::new(format!("it does not read: {error}")));
            match read.and_then(Sorted::try_from) {
                Ok(one) => sorted.push(one),
                Err(error) => refused.push(format!("line {}: {error}", at + 1)),
            }
        }
        match refused.is_empty() {
            true => Ok(sorted),
            false => Err(Refusal::new(format!(
                "nothing is written:\n{}",
                refused.join("\n")
            ))),
        }
    }
}

impl TryFrom<FileLine> for Sorted {
    type Error = Refusal;

    /// A decision another replaced is over whatever its line says ends it, so a task's `replaced` reads as `task`.
    fn try_from(line: FileLine) -> Result<Sorted, Refusal> {
        let named = |error: String| Refusal::new(format!("{}: {error}", line.id));
        let name = line.name.clone().unwrap_or_default();
        let whom = match line.level {
            LevelName::Task => name
                .parse()
                .map(Whom::Task)
                .map_err(|_| named(format!("{name:?} is no task")))?,
            LevelName::Repository => name
                .parse()
                .map(|repo| Whom::Wider(Level::Repository(repo)))
                .map_err(|_| named(format!("{name:?} is no owner/repository")))?,
            LevelName::Project => name
                .parse()
                .map(|project| Whom::Wider(Level::Project(project)))
                .map_err(|_| named(format!("{name:?} is no project")))?,
            LevelName::Company => Whom::Wider(Level::Company),
        };
        let replaced_by = line.replaced_by.clone().unwrap_or_default();
        let ends = match line
            .ends
            .parse::<Ends>()
            .map_err(|error| named(error.to_string()))?
        {
            Ends::Replaced
                if matches!(whom, Whom::Task(_)) && !replaced_by.is_empty() =>
            {
                Ends::Task
            }
            ends => ends,
        };
        let rows = match (&line.row, &whom) {
            (Some(rows), _) => Some(
                rows.parse::<ForRows>()
                    .map_err(|error| named(error.to_string()))?,
            ),
            (None, Whom::Wider(_)) => None,
            (None, _) => Some(ForRows::All),
        };
        let flags = ReachFlags {
            whom: Some(whom),
            rows,
            ends: Some(Until(ends)),
        };
        let reach: Option<Reach> = flags
            .reach(None)
            .map_err(|error| named(error.to_string()))?;
        Ok(Sorted {
            id: line.id,
            sorting: Sorting {
                reach: reach.ok_or_else(|| named("no level".to_owned()))?,
                settles: line.settles.clone(),
            },
            replaced_by,
        })
    }
}
