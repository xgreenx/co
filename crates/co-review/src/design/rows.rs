//! The way of a merged design into the plan: the rows that its `rows.md` lists take the place of the row it is of.

use std::{
    slice,
    str::FromStr,
};

use co_core::{
    Finished,
    MANAGER,
    PrState,
    PullRequestRef,
    Refusal,
    RowsDesigned,
    Sha,
    TEAM_LEAD,
    TaskId,
};
use co_github::GitHub;
use co_ledger::decisions::OrderWords;
use co_store::{
    NewCell,
    OwnerCell,
    Plan,
    Row,
    Waits,
    order::Subtask,
    steps::{
        NoSteps,
        RowList,
        RowLists,
    },
    task::{
        Of,
        Task,
        Tasks as _,
    },
};
use thiserror::Error;

use super::Design;
use crate::{
    company::{
        Company,
        CompanyError,
    },
    finish::RowEnd,
    plan::{
        HandFile,
        Planned,
        Rewrite,
    },
    split::SplitAnswer,
    worded::WordAnswer,
};

/// The heading below which `rows.md` says why no other split is faster.
const SPLIT: &str = "## The split";
/// The heading below which it lists the steps of its rows.
const STEPS: &str = "## The steps";

/// The rows of a design: a table as a plan has it, the answer on their split and the steps of each.
#[derive(Clone, Debug)]
pub struct DesignRows {
    /// Their table.
    table: Plan,
    /// Why no other split is faster, in TOML.
    split: String,
    /// The steps in which each is built.
    steps: Vec<RowList>,
}

/// Why a `rows.md` is no list of rows.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NoRows {
    /// A part of it is missing.
    #[error("it has no `{0}`")]
    Part(&'static str),
    /// It has no table with an `owner` column.
    #[error("it has no table of rows with an `owner` column")]
    Table,
    /// A line of its table has more or fewer cells than the header.
    #[error("cells differ from the header's: {0}")]
    Cells(String),
    /// Its steps do not read.
    #[error("its steps: {0}")]
    Steps(#[from] NoSteps),
    /// It gives a row to a member, or says that one is over.
    #[error("row {0} is not `free (<role>)` and open: a design names a role alone")]
    Owner(String),
    /// Its steps are those of a row that it does not have.
    #[error("it has steps for {0}, which is none of its rows")]
    Stranger(String),
}

impl FromStr for DesignRows {
    type Err = NoRows;

    fn from_str(text: &str) -> Result<DesignRows, NoRows> {
        let part = |heading: &'static str| {
            let mut lines = text.lines().skip_while(|line| line.trim() != heading);
            lines.next().ok_or(NoRows::Part(heading))?;
            let lines = lines.take_while(|line| !line.starts_with("## "));
            let lines = lines.filter(|line| !line.starts_with("```"));
            Ok::<_, NoRows>(lines.collect::<Vec<_>>().join("\n"))
        };
        let split = part(SPLIT)?;
        let RowLists(steps) = part(STEPS)?.parse()?;
        let above = |line: &&str| ![SPLIT, STEPS].contains(&line.trim());
        let table: Vec<&str> = text.lines().take_while(above).collect();
        let table = Plan::from(table.join("\n").as_str());
        let misshapen = table.misshapen();
        if !misshapen.is_empty() {
            return Err(NoRows::Cells(misshapen.join("; ")));
        }
        let rows = table.every();
        if rows.is_empty() {
            return Err(NoRows::Table);
        }
        let is_free =
            |row: &&Row| matches!(row.cell(), Some(OwnerCell::Free(_))) && row.open();
        if let Some(row) = rows.iter().find(|row| !is_free(row)) {
            return Err(NoRows::Owner(row.id().to_owned()));
        }
        let is_strange = |list: &&RowList| rows.iter().all(|row| row.id() != list.row);
        if let Some(list) = steps.iter().find(is_strange) {
            return Err(NoRows::Stranger(list.row.clone()));
        }
        Ok(DesignRows {
            table,
            split,
            steps,
        })
    }
}

/// A plan with the rows of a design in it.
struct Taken {
    /// Its text.
    text: String,
    /// The ids of the rows that are new to it.
    new: Vec<String>,
}

impl DesignRows {
    /// The plan `held` with those of the rows that it lacks, below the row `of`, for which each row that waited waits for
    /// them. Refused where one is no smaller than it, waits for it, or has the name of a row that `task` knows from no
    /// design of `of`, and where none is new.
    fn over(&self, held: &str, task: &Task, of: &Subtask) -> Result<Taken, Refusal> {
        let plan = Plan::from(held);
        let large = plan.one_row(&of.row).map_err(Refusal::of)?;
        let rows = self.table.every();
        let own = of.task.as_str();
        for row in rows {
            let (id, points) = (row.id(), large.points);
            if points.is_some() && row.points.is_none_or(|own| Some(own) >= points) {
                return Err(Refusal::new(format!(
                    "row {id} of the design has to have fewer points than {of}"
                )));
            }
            let waits = row.needs.iter().filter_map(|need| need.row(own));
            if waits.into_iter().any(|named| named == (own, &of.row)) {
                return Err(Refusal::new(format!(
                    "row {id} of the design waits for {of}, which ends with this"
                )));
            }
        }
        let known: Vec<Row> = plan.rows();
        let is_new = |row: &&Row| known.iter().all(|held| held.id() != row.id());
        let is_of_another = |row: &&Row| {
            let from = task.designed.get(row.id());
            !is_new(row) && from.is_none_or(|design| design.of != of.row)
        };
        if let Some(row) = rows.iter().find(is_of_another) {
            return Err(Refusal::new(format!(
                "the plan has a row {} that came from no design of {of}: a later request gives the design's row another name",
                row.id()
            )));
        }
        let new: Vec<String> = rows
            .iter()
            .filter(is_new)
            .map(|row| row.id().to_owned())
            .collect();
        if new.is_empty() {
            return Err(Refusal::new(format!(
                "the plan has each row of the design of {of}: the lead changes one there with `co plan row`"
            )));
        }
        let parts: Vec<String> = rows.iter().map(|row| row.id().to_owned()).collect();
        let mut text = plan
            .with_waits_on(own, &of.row, &parts)
            .map_err(Refusal::of)?;
        let mut below = of.row.clone();
        for (line, row) in self.table.lines().filter_map(|line| {
            let row = rows.iter().find(|row| row.line == line.text().trim())?;
            Some((line, row))
        }) {
            if !new.iter().any(|id| id == row.id()) {
                continue;
            }
            let cells: Vec<NewCell> = line
                .cells()
                .skip(1)
                .filter(|(_, text)| !text.is_empty())
                .map(|(heading, text)| NewCell {
                    heading: heading.to_owned(),
                    text: text.to_owned(),
                })
                .collect();
            text = Plan::from(text.as_str())
                .with_row_below(&below, &row.label, &cells)
                .map_err(Refusal::of)?;
            row.id().clone_into(&mut below);
        }
        Ok(Taken { text, new })
    }
}

/// A design that is merged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedDesign {
    /// Its request.
    pub pr: PullRequestRef,
    /// The commit that the merge made.
    pub commit: Sha,
    /// Its `rows.md` there.
    pub rows: String,
}

/// What the rows of a design came to.
#[derive(Debug)]
pub struct Designed {
    /// The write of the plan.
    pub planned: Planned,
    /// The ids of the new rows.
    pub rows: Vec<String>,
    /// The rows of other plans that wait for the one that was designed, each with its task: their leads change them.
    pub waiting: Vec<(String, Row)>,
}

impl Company<'_> {
    /// The merged design of `of` with the rows that it lists: that of `request`, a later request in the same place, or of
    /// the last one opened for the row. Refused where `task` links no such request, for one of another repository, and
    /// where it is not merged or lists no rows.
    pub fn merged_design(
        &self,
        github: &impl GitHub,
        of: &Subtask,
        request: Option<&PullRequestRef>,
    ) -> Result<MergedDesign, CompanyError> {
        let (pr, commit, rows) = self.design_at_merge(github, of, request)?;
        let rows = rows.ok_or_else(|| {
            Refusal::new(format!(
                "{pr} has no `{}` at its merge: the row stays one piece, or a request adds that file",
                Design::rows_of(of)
            ))
        })?;
        Ok(MergedDesign { pr, commit, rows })
    }

    /// The request of the same design, the commit that its merge made, and its `rows.md` there; none of the last where it
    /// has none.
    fn design_at_merge(
        &self,
        github: &impl GitHub,
        of: &Subtask,
        request: Option<&PullRequestRef>,
    ) -> Result<(PullRequestRef, Sha, Option<String>), CompanyError> {
        let task: Task = self.store.load(of.task.as_str())?;
        let designs = self.config.routing.designs();
        let is_there = |pr: &PullRequestRef| {
            designs
                .as_ref()
                .is_some_and(|designs| designs.repository == pr.repo)
        };
        let merged = |pr: &&PullRequestRef| task.merged(*pr) && is_there(pr);
        let pr = match request {
            Some(pr) => task.linked_prs().filter(merged).find(|one| *one == pr),
            None => {
                let last = task.merged_design(&of.row);
                last.and_then(|name| task.shown_by(name)).filter(merged)
            }
        };
        let pr = pr.ok_or_else(|| {
            Refusal::new(format!("no merged design of {of} is linked to its task"))
        })?;
        let settled = github.settlements(slice::from_ref(pr))?.whole()?;
        let commit = settled
            .get(pr)
            .filter(|settled| settled.state == PrState::Merged)
            .and_then(|settled| settled.commit.clone())
            .ok_or_else(|| Refusal::new(format!("GitHub names no merge of {pr}")))?;
        let rows = github.file_text(&pr.repo, &Design::rows_of(of), commit.as_str())?;
        Ok((pr.clone(), commit, rows))
    }

    /// Writes down that the merged design of `of` leaves it one piece, where that lists no rows: whoever is free may take it
    /// then. Whether it does.
    pub fn leaves_whole(
        &mut self,
        github: &impl GitHub,
        of: &Subtask,
    ) -> Result<bool, CompanyError> {
        let (url, commit, rows) = self.design_at_merge(github, of, None)?;
        if rows.is_some() {
            return Ok(false);
        }
        let whole = RowsDesigned {
            rows: Vec::new(),
            of: of.row.clone(),
            url,
            commit,
        };
        let store = self.store;
        store.write(|write| {
            if !write.load(of.task.as_str())?.is_left_whole(&of.row) {
                self.append(write, of.task.as_str(), whole.clone().into(), None)?;
            }
            Ok::<_, CompanyError>(true)
        })
    }

    /// Writes the rows of `design` into the plan of `of`, for its manager or team lead, and ends that row, in one write:
    /// what waited for it waits for them. The checks of a write of the whole plan hold. Where the row is over already, the
    /// new rows alone are written.
    pub fn takes_design(
        &mut self,
        of: &Subtask,
        design: &MergedDesign,
        word: WordAnswer<'_>,
    ) -> Result<Designed, CompanyError> {
        let rows: DesignRows = design.rows.parse().map_err(|why| {
            Refusal::new(format!("the `rows.md` of {}: {why}", design.pr))
        })?;
        let store = self.store;
        let task_id: &TaskId = &of.task;
        let (id, plan) = (task_id.as_str(), HandFile::Plan.file());
        let known = self.handing_now()?;
        let told = self.questions_of(&store.tasks()?.tasks)?;
        let designed = store.write(|write| {
            let held = write.text(id, plan)?;
            let task = write.load(id)?;
            self.member(&task, &[self.config.roles.holder(TEAM_LEAD), MANAGER])?;
            let Taken { new, .. } = rows.over(&held, &task, of)?;
            let large = Plan::from(held.as_str()).one_row(&of.row).map_err(Refusal::of)?;
            if let Some(pr) = task.open_requests_of(&of.row, Of::Work).next() {
                return Err(Refusal::new(format!(
                    "work of {of} stands in {pr}: it merges or closes before its parts take its place"
                ))
                .into());
            }
            let mut waiting = Vec::new();
            let mut before = None;
            // It ends first: the plan has to read as `co plan` wrote it for that.
            if large.open() {
                let tasks = write.tasks()?.tasks;
                let word = OrderWords::read(self.config.routing.asks_word, self.build, write, write.now())?;
                let waits = Waits::of(&tasks, |id| write.plan(id), &told, &word)?;
                let staff = self.staff()?;
                let own = task.member_of(&self.session).unwrap_or(&self.session.id);
                let by = task.name_of(own, &staff).to_owned();
                let finished = Finished {
                    row: of.row.clone(),
                    results: Vec::new(),
                    dropped: Some(format!(
                        "its design, {}, made it these rows: {}",
                        design.pr,
                        new.join(", ")
                    )),
                    seen: None,
                    parts: Vec::new(),
                    met: Vec::new(),
                    beside: None,
                    asked: Vec::new(),
                };
                let end = RowEnd {
                    row: large,
                    by: &by,
                    finished,
                    merged: false,
                    before: &waits,
                    questions: told.clone(),
                };
                let closed = self.end_row(write, task_id, end)?;
                before = Some(closed.planned.before);
                let others = closed.others.into_iter();
                waiting = others.filter(|(other, _)| other != id).collect();
            }
            let Taken { text, .. } = rows.over(&write.text(id, plan)?, &task, of)?;
            let steps: Vec<RowList> = rows
                .steps
                .iter()
                .filter(|list| new.contains(&list.row))
                .cloned()
                .collect();
            let rewrite = Rewrite {
                task_id,
                file: HandFile::Plan,
                text: &text,
                base: None,
                same: &[],
                split: SplitAnswer::Given(&rows.split),
                word,
                steps: &steps,
            };
            let mut planned = self.written(write, &rewrite, Some(known.clone()))?;
            if let Some(before) = before {
                planned.before = before;
            }
            let came = RowsDesigned {
                rows: new.clone(),
                of: of.row.clone(),
                url: design.pr.clone(),
                commit: design.commit.clone(),
            };
            self.append(write, id, came.into(), None)?;
            Ok::<_, CompanyError>(Designed {
                planned,
                rows: new,
                waiting,
            })
        });
        designed.map_err(|error| self.counted(error))
    }
}
