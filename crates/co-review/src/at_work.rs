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
    Row,
    called::called,
    raised::TaskQuestions,
    roster::{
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
    at_rest::EachMoves,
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
};

/// What the daemon tells of the open tasks, asked before a write holds the store.
#[derive(Clone)]
pub(crate) struct Known {
    /// The questions that rows wait for.
    pub(crate) questions: TaskQuestions,
    /// How far the rows are, where somebody tells it.
    pub(crate) stages: Option<Stages>,
}

/// What the daemon tells before a write that gives a row to a member.
#[derive(Clone)]
pub(crate) struct Handing {
    pub(crate) known: Known,
    /// What moves the rows of each member on beside its own work.
    pub(crate) moves: EachMoves,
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
    /// Whether the member began `one` of these: it took that.
    fn begun(one: &FreeRow) -> bool {
        one.row.taker().is_some()
    }

    /// Whether the member began one of these that `counts`.
    pub(crate) fn has_begun(&self, counts: impl Fn(&FreeRow) -> bool) -> bool {
        self.rows
            .iter()
            .any(|one| InWork::begun(one) && counts(one))
    }

    /// The pieces that keep a member from `row` of `task`: those it began, and for a free row also those that the plan
    /// means for it. None that serves a feature of `row` keeps it, and none at all where it began one of those: the plan may
    /// mean every row of a feature for one member, who takes them one after another or into one request.
    fn against(&self, task: &Task, row: &Row) -> Vec<&FreeRow> {
        let beside = |one: &FreeRow| one.task == task.id && one.row.shares_feature(row);
        if self
            .rows
            .iter()
            .any(|one| InWork::begun(one) && beside(one))
        {
            return Vec::new();
        }
        let blocks = |one: &&FreeRow| {
            !beside(one) && (InWork::begun(one) || row.free_for().is_some())
        };
        self.rows.iter().filter(blocks).collect()
    }

    /// Why a take of `row` of `task` is refused to a member with this in work: any row that it began, one of the same feature
    /// too, else what the plan means for it.
    pub(crate) fn refuses(&self, task: &Task, row: &Row) -> Option<Refusal> {
        let begun = self.rows.iter().filter(|one| InWork::begun(one));
        let begun: Vec<&FreeRow> = begun.collect();
        if !begun.is_empty() {
            return Some(Refusal::new(format!(
                "you have {} in work: hand it in first, but for a row that goes into its request (`--joins <that row>`) or \
                 mends what you broke live (`--mend \"<what broke>\"`); where it waits for somebody else, name it as you \
                 ask (`--row <task>/<row>`), and another row is yours at once.",
                Hands(begun)
            )));
        }
        let meant = self.against(task, row);
        (!meant.is_empty()).then(|| {
            Refusal::new(format!(
                "the plan means {} for you: take that before a free row.",
                Hands(meant)
            ))
        })
    }
}

impl Board<'_> {
    /// The names of the members of `role` among `roster` with nothing in work beside what `moves` goes on with.
    fn unoccupied<'m>(
        &self,
        roster: &'m Roster,
        role: &str,
        moves: &EachMoves,
    ) -> Vec<&'m str> {
        let members = roster.members().iter();
        let able = members.filter(|one| {
            !one.is_launched() && CompanyRoles::position_of(&one.role) == role
        });
        able.filter(|one| self.in_hand(one, &moves.of(one)).rows.is_empty())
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

    /// What is asked of the daemon before a write that gives a row to a member.
    pub(crate) fn handing_now(&self) -> Result<Handing, CompanyError> {
        Ok(Handing {
            known: self.known_now()?,
            moves: self.moves.moves(),
        })
    }

    /// What is asked of the daemon before `rewrite`, where it gives a member a row; nothing else of a plan needs the daemon.
    pub(crate) fn known_for(
        &self,
        rewrite: &Rewrite<'_>,
    ) -> Result<Option<Handing>, CompanyError> {
        if rewrite.file != HandFile::Plan {
            return Ok(None);
        }
        let held = match self.edited_plan(rewrite)? {
            Some(last) => last.text().to_owned(),
            None => self.store.text(rewrite.task_id.as_str(), TaskFile::Plan)?,
        };
        let roster = self.staff()?;
        let names = roster.members().iter().map(|member| &member.name).collect();
        let hands = !rewrite.handed(&held, &names).is_empty();
        hands.then(|| self.handing_now()).transpose()
    }

    /// Why `rewrite` is not written over the plan as `write` holds it: it gives a row to a member with a piece in work.
    pub(crate) fn hands_to_busy(
        &self,
        write: &Write<'_>,
        rewrite: &Rewrite<'_>,
        Handing { known, moves }: Handing,
    ) -> Result<Option<Refusal>, CompanyError> {
        let task = rewrite.task_id.as_str();
        let held = match self.edited_plan(rewrite)? {
            Some(last) => last.text().to_owned(),
            None => write.text(task, TaskFile::Plan)?,
        };
        let roster = self.staff()?;
        let names: BTreeSet<&String> =
            roster.members().iter().map(|member| &member.name).collect();
        let handed = rewrite.handed(&held, &names);
        if handed.is_empty() {
            return Ok(None);
        }
        let here = write.load(task)?;
        let board = self.board_in(write, &roster, known)?;
        let refused = |(row, name): &(Row, &String)| {
            let member: &Member = roster
                .members()
                .iter()
                .find(|member| member.name == **name)?;
            let work = board.in_hand(member, &moves.of(member)).without(task, row);
            let hands = work.against(&here, row);
            if hands.is_empty() {
                return None;
            }
            let role = CompanyRoles::position_of(&member.role);
            let free = board.unoccupied(&roster, role, &moves);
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
