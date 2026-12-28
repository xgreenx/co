//! Who has a piece in work, and why such a member gets no other: neither by a take nor by a plan that names it.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    CompanyRoles,
    Refusal,
};
use co_ledger::stages::Stages;
use co_store::{
    Plan,
    Row,
    called::called,
    raised::TaskQuestions,
    roster::{
        CLAUDE,
        Member,
        Roster,
    },
    store::Write,
    task::{
        Task,
        TaskFile,
        Tasks as _,
    },
};

use crate::{
    allowance::InWork,
    company::{
        Company,
        CompanyError,
    },
    free::FreeRow,
    last_row::Board,
    plan::{
        HandFile,
        Rewrite,
    },
    split::Splits as _,
};

/// What the daemon tells of the open tasks, asked before a write holds the store.
#[derive(Clone)]
pub(crate) struct Known {
    /// The questions that rows wait for.
    pub(crate) questions: TaskQuestions,
    /// How far the rows are, where somebody tells it.
    pub(crate) stages: Option<Stages>,
}

/// Why a member is free: its open pieces, each with what it waits for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtRest(pub(crate) Vec<(String, String)>);

impl fmt::Display for AtRest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let AtRest(rows) = self;
        let each: Vec<String> = rows
            .iter()
            .map(|(row, waits)| format!("{row} for {waits}"))
            .collect();
        match rows.len() {
            0 => f.write_str("You are free: you have nothing open."),
            1 => write!(
                f,
                "You are free: your open piece waits for others ({}).",
                each.join(", ")
            ),
            many => write!(
                f,
                "You are free: your {many} open pieces wait for others ({}).",
                each.join(", ")
            ),
        }
    }
}

/// How the text of a piece ends that a member reads while others of its own wait.
pub const SENT_BACK: &str =
    "When a review sends a piece back, mend that first, then go on here.";

/// The pieces a member has in work, as a refusal names them.
struct Hands<'w>(Vec<&'w FreeRow>);

impl fmt::Display for Hands<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows: Vec<String> = self
            .0
            .iter()
            .map(|one| format!("{} {}", one.task, one.row.id()))
            .collect();
        f.write_str(&rows.join(", "))
    }
}

impl InWork {
    /// The pieces that keep a member from `row` of `task`: those it began, and for a free row also those that the plan
    /// means for it. None where `row` is a part split off one that it began there: it serves a feature of that one and is
    /// `cut` from it.
    fn against(
        &self,
        task: &Task,
        row: &Row,
        cut: impl Fn(&Row) -> bool,
    ) -> Vec<&FreeRow> {
        let begun = |one: &&FreeRow| one.row.taker().is_some();
        let same = |one: &FreeRow| {
            let shared = one
                .row
                .features
                .iter()
                .any(|name| row.features.contains(name));
            one.task == task.id && shared && cut(&one.row)
        };
        if self.rows.iter().filter(begun).any(same) {
            return Vec::new();
        }
        let blocks = |one: &&FreeRow| begun(one) || row.free_for().is_some();
        self.rows.iter().filter(blocks).collect()
    }

    /// Why a take of `row` of `task` is refused to a member with this in work.
    pub(crate) fn refuses(&self, task: &Task, row: &Row) -> Option<Refusal> {
        let hands = self.against(task, row, |of| task.came_since(row.id(), of.id()));
        (!hands.is_empty()).then(|| {
            Refusal::new(format!(
                "you have {} in work, and a piece goes to whoever has nothing to write: go on with that first. What waits \
                 for another piece, a review, a check, a merge or a version does not count. Where another member's request merged with \
                 the work of one: `co pr join <its link> --row <row>`. Where a fault of yours is live, it goes first: \
                 add --mend \"<what broke>\".",
                Hands(hands)
            ))
        })
    }
}

impl Board<'_> {
    /// The names of the members of `role` among `roster` with nothing in work.
    fn unoccupied<'m>(&self, roster: &'m Roster, role: &str) -> Vec<&'m str> {
        let members = roster.members().iter();
        let able = members.filter(|one| {
            one.harness == CLAUDE && CompanyRoles::position_of(&one.role) == role
        });
        able.filter(|one| self.now(one).in_work().rows.is_empty())
            .map(|one| one.name.as_str())
            .collect()
    }
}

impl Company<'_> {
    /// What is asked of the daemon before a write.
    pub(crate) fn known_now(&self) -> Result<Known, CompanyError> {
        Ok(Known {
            questions: self.questions_of(&self.store.tasks()?.tasks)?,
            stages: self.stages.stages(),
        })
    }

    /// [`Company::known_now`] for `rewrite`, where it gives a member a row; nothing else of a plan needs the daemon.
    pub(crate) fn known_for(
        &self,
        rewrite: &Rewrite<'_>,
    ) -> Result<Option<Known>, CompanyError> {
        if rewrite.file != HandFile::Plan {
            return Ok(None);
        }
        let held = self.store.text(rewrite.task_id.as_str(), TaskFile::Plan)?;
        let roster = self.staff()?;
        let names = roster.members().iter().map(|member| &member.name).collect();
        let hands = !rewrite.handed(&held, &names).is_empty();
        hands.then(|| self.known_now()).transpose()
    }

    /// Why `rewrite` is not written over the plan as `write` holds it: it gives a row to a member with a piece in work.
    pub(crate) fn hands_to_busy(
        &self,
        write: &Write<'_>,
        rewrite: &Rewrite<'_>,
        known: Known,
    ) -> Result<Option<Refusal>, CompanyError> {
        let task = rewrite.task_id.as_str();
        let held = write.text(task, TaskFile::Plan)?;
        let roster = self.staff()?;
        let names: BTreeSet<&String> =
            roster.members().iter().map(|member| &member.name).collect();
        let handed = rewrite.handed(&held, &names);
        if handed.is_empty() {
            return Ok(None);
        }
        let had: BTreeSet<String> = Plan::from(held.as_str())
            .rows()
            .iter()
            .map(|row| row.id().to_owned())
            .collect();
        let here = write.load(task)?;
        let board = self.board_in(write, &roster, known)?;
        let refused = |(row, name): &(Row, &String)| {
            let member: &Member = roster
                .members()
                .iter()
                .find(|member| member.name == **name)?;
            let work = board.now(member).in_work().without(task, row);
            let anew = !had.contains(row.id());
            let hands =
                work.against(&here, row, |of| anew || here.came_since(row.id(), of.id()));
            if hands.is_empty() {
                return None;
            }
            let role = CompanyRoles::position_of(&member.role);
            let free = board.unoccupied(&roster, role);
            let free = match free.is_empty() {
                true => format!("No {} is free now", called(role)),
                false => format!("Free now: {}", free.join(", ")),
            };
            Some(format!(
                "{} to {name}, who has {} in work. {free}. As `free ({role})` the first of them takes it.",
                row.id(),
                Hands(hands)
            ))
        };
        let refused: Vec<String> = handed.iter().filter_map(refused).collect();
        Ok((!refused.is_empty()).then(|| {
            Refusal::new(format!(
                "a piece goes to a member who has nothing to write, and this gives {}",
                refused.join("\nand ")
            ))
        }))
    }
}
