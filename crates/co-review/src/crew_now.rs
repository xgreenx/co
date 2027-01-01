//! Who of the staff works on which row since when, and who is free.

use std::fmt;

use co_core::{
    At,
    Doing,
    MANAGER,
    Minute,
    TEAM_LEAD,
};
use co_store::{
    roster::{
        Absent,
        Roster,
    },
    store::ReadStore,
};

use crate::company::{
    Company,
    CompanyError,
};

/// How the members of the staff stand, but for those that are gone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrewNow {
    /// The names of those that have no row to work on and are not at rest, no manager or team lead among them.
    pub free: Vec<String>,
    /// The names of those that were put to rest.
    pub resting: Vec<String>,
    /// Those that hold a row.
    pub holders: Vec<Holder>,
}

/// A member with the unfinished rows it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    /// Its name.
    pub name: String,
    /// Its rows, task by task.
    pub rows: Vec<HeldRow>,
}

/// An unfinished row that a member holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldRow {
    /// The id of its task.
    pub task: String,
    /// Its id.
    pub row: String,
    /// When it was taken; none where the plan names its owner itself.
    pub since: Option<At>,
    /// What it waits for; none for one that its member can work on.
    pub waits: Option<String>,
}

impl fmt::Display for HeldRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let HeldRow {
            task,
            row,
            since,
            waits,
        } = self;
        write!(f, "{task}/{row}")?;
        if let Some(since) = since {
            write!(f, " since {}", Minute::from(*since))?;
        }
        match waits {
            Some(waits) => write!(f, " (waits for {waits})"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for Holder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows: Vec<String> = self.rows.iter().map(HeldRow::to_string).collect();
        write!(f, "{}: {}", self.name, rows.join(", "))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// How each member of `roster` stands that `gone` does not hold.
    pub fn crew_now(
        &self,
        roster: &Roster,
        gone: &Absent,
    ) -> Result<CrewNow, CompanyError> {
        let board = self.board(roster)?;
        let mut crew = CrewNow::default();
        let here = roster.members().iter();
        for member in here.filter(|member| !gone.has(&member.session)) {
            let now = board.now(member);
            let leads = [MANAGER, TEAM_LEAD].contains(&member.role.as_str());
            if now.put_to_rest.is_some() {
                crew.resting.push(member.name.clone());
            } else if !leads && now.doing() == Doing::Free {
                crew.free.push(member.name.clone());
            }
            let rows = now.tasks.iter().flat_map(|own| {
                own.rows.iter().map(|one| HeldRow {
                    task: own.task.clone(),
                    row: one.row.row.id().to_owned(),
                    since: board.take(&one.row).map(|take| take.at),
                    waits: match (own.paused, one.held, &one.waits) {
                        (true, ..) => Some("the end of its task's pause".to_owned()),
                        (_, true, _) => Some("the end of the stop".to_owned()),
                        (.., waits) => waits.as_ref().map(ToString::to_string),
                    },
                })
            });
            let rows: Vec<HeldRow> = rows.collect();
            if !rows.is_empty() {
                crew.holders.push(Holder {
                    name: member.name.clone(),
                    rows,
                });
            }
        }
        Ok(crew)
    }
}
