//! Why `co take` gives or refuses a task's open plan row to a standing member. The daemon's offers read it too, so
//! nobody is offered a row a take refuses.

use co_core::{
    CODE_OWNER,
    ChangeName,
    CompanyRoles,
    MANAGER,
    REVIEWER,
    Refusal,
    StaffLimits,
    company::OWNER,
};
use co_store::{
    OwnerCell,
    Plan,
    Row,
    Waits,
    called::called,
    large_row::LargeRow,
    roster::{
        Member,
        Roster,
        Session,
    },
    task::Task,
};

use crate::{
    company::AskedQuestions,
    fresh::FreshStart,
    last_row::Board,
    wanted::Wanted,
};

/// A standing member taking a row.
#[derive(Clone, Copy)]
pub struct Taker<'a> {
    /// The member.
    pub member: &'a Member,
    /// The session it runs as.
    pub session: &'a Session,
    /// The limits that keep a member from the rows it never takes.
    pub limits: &'a StaffLimits,
    /// The staff, where a row that names a member who has not begun it is open to the others of its role; none where it
    /// is that member's alone.
    pub staff: Option<&'a Roster>,
}

/// A take before it is held against the plan.
#[derive(Clone, Copy)]
pub(crate) struct Taking<'a> {
    /// The member that takes.
    pub(crate) member: &'a Member,
    /// The limits that keep a member from the rows it never takes.
    pub(crate) limits: &'a StaffLimits,
    /// As [`Taker::staff`].
    pub(crate) staff: Option<&'a Roster>,
    /// The rows, and what the member says with them.
    pub(crate) wanted: &'a Wanted,
    /// What the open rows wait for, which keeps a member from one.
    pub(crate) waits: &'a Waits,
    /// The open tasks; none where it takes work that has begun, which only a person's hold and the question of a let-go
    /// stop.
    pub(crate) board: Option<&'a Board<'a>>,
    /// Whose conversations begin anew; none where the take leaves the member's as it is.
    pub(crate) fresh: Option<&'a FreshStart<'a>>,
    /// What the write asked and read already.
    pub(crate) asked: &'a AskedQuestions,
}

/// A task's answer to a take of one of its plan rows.
pub trait Takes {
    /// Why a take refuses `row` to every member taking it as `role`, whoever it is: a paused task, or a code owner's row
    /// across more than one repo.
    fn row_refusal(&self, row: &Row, role: &str) -> Option<Refusal>;

    /// Why a link gives nobody the open `row`: it goes with `beside`, the other open rows of the request `change`, to
    /// whoever takes it.
    fn goes_whole(&self, row: &str, beside: &[String], change: &ChangeName) -> Refusal;

    /// Why a take refuses `taker` every row of the task: a closed or paused task, another role held in it, or a peer bound
    /// to review an author.
    fn member_refusal(&self, taker: &Taker<'_>) -> Option<Refusal>;

    /// Why a take refuses `taker` the open `row`; none where it gives it. A member of another harness than Claude Code
    /// gets one that names it, and no other.
    fn take_refusal(&self, taker: &Taker<'_>, row: &Row) -> Option<Refusal>;

    /// `refused`, a take's refusal of `taker`, followed by the open rows of `plan` that a take gives it now by `waits`, as
    /// the command that takes each, or that it has none; `refused` alone where the member takes no row of the task at
    /// all.
    fn refused_take(
        &self,
        refused: Refusal,
        plan: &Plan,
        waits: &Waits,
        taker: &Taker<'_>,
    ) -> Refusal;
}

impl Takes for Task {
    fn row_refusal(&self, row: &Row, role: &str) -> Option<Refusal> {
        if let Some(refusal) = self.pause_refusal() {
            return Some(refusal);
        }
        let reach = row.repos_in(&self.repos);
        if role == CODE_OWNER && reach.len() != 1 {
            return Some(Refusal::new(format!(
                "a {:#} owns one repo; row {} of {} works in {}.",
                called(CODE_OWNER),
                row.id(),
                self.id,
                reach.join(", ")
            )));
        }
        None
    }

    fn goes_whole(&self, row: &str, beside: &[String], change: &ChangeName) -> Refusal {
        let id = &self.id;
        let beside = beside.join(", ");
        Refusal::new(format!(
            "{change} goes with its rows {row}, {beside} to whoever takes them: `co take {id} {row}` gives them together."
        ))
    }

    fn member_refusal(&self, taker: &Taker<'_>) -> Option<Refusal> {
        let Taker {
            member, session, ..
        } = *taker;
        if !self.open() {
            return Some(Refusal::new(format!("{} is closed.", self.id)));
        }
        if let Some(refusal) = self.pause_refusal() {
            return Some(refusal);
        }
        let role = CompanyRoles::position_of(&member.role);
        if let Some(held) = self.role_of(session).filter(|held| *held != role) {
            return Some(Refusal::new(format!(
                "{} is {held} in {}; one role per session per task.",
                member.name, self.id
            )));
        }
        let known = self.member_of(session).unwrap_or(&session.id);
        let name = self
            .names
            .get(known)
            .map_or(member.name.as_str(), String::as_str);
        if let Some(bound) = self.binds.get(known) {
            let author = self.names.get(bound).unwrap_or(bound);
            return Some(Refusal::new(format!(
                "{name} reviews {author}'s PRs in {}, and a {reviewer} of an author records no self-review of its own: \
                 ask the {manager} to assign it without --reviews first.",
                self.id,
                reviewer = called(REVIEWER),
                manager = called(MANAGER)
            )));
        }
        None
    }

    fn take_refusal(&self, taker: &Taker<'_>, row: &Row) -> Option<Refusal> {
        if let Some(refusal) = self.member_refusal(taker) {
            return Some(refusal);
        }
        let Taker {
            member,
            session,
            limits,
            staff,
        } = *taker;
        let role = CompanyRoles::position_of(&member.role);
        let held = self.role_of(session);
        let known = self.member_of(session).unwrap_or(&session.id);
        let name = self
            .names
            .get(known)
            .map_or(member.name.as_str(), String::as_str);
        if let Err(unknown) = row.stated() {
            return Some(Refusal::new(format!(
                "row {} of {} can't be taken: {unknown}. Its lead writes it anew: `co plan row {}/{} --set \"state=open\"`.",
                row.id(),
                self.id,
                self.id,
                row.id()
            )));
        }
        let begins = row.open() && row.cell().is_some_and(|cell| cell.begun_by(name));
        if member.is_launched() && !begins {
            return Some(Refusal::new(format!(
                "{name} works in {}, not in Claude Code, and takes only a row whose owner cell names it: `only {name}`.",
                member.harness
            )));
        }
        let meant = match row.cell() {
            Some(OwnerCell::Wish(one)) if row.open() && one != OWNER => {
                staff.map(|staff| staff.member(one))
            }
            _ => None,
        };
        let shared = meant
            .flatten()
            .is_some_and(|other| other.role == member.role);
        if !begins && !shared && row.free_for() != Some(member.role.as_str()) {
            let why = match row.free_for() == Some(role) {
                true => {
                    format!(" ({}s take no {} rows)", called(&member.role), called(role))
                }
                false => String::new(),
            };
            let nobody = match meant {
                Some(None) => {
                    " No member has that name, so a team lead writes a role there."
                }
                _ => "",
            };
            return Some(Refusal::new(format!(
                "row {} of {} is not free for a {}{why}: its owner cell reads '{}'.{nobody}",
                row.id(),
                self.id,
                called(&member.role),
                row.owner
            )));
        }
        if limits.designs_first && row.is_designed_first() {
            let design = LargeRow { task: self, row };
            return Some(Refusal::new(format!("{design}")));
        }
        let reach = row.repos_in(&self.repos);
        if let Some(over) = row.over(limits, &member.name, &reach) {
            return Some(Refusal::new(format!(
                "row {} of {} is not for {over}.",
                row.id(),
                self.id
            )));
        }
        let mut works = held.map(|_| self.repos_of(session)).unwrap_or_default();
        for repo in reach {
            if !works.contains(&repo) {
                works.push(repo);
            }
        }
        if role == CODE_OWNER && works.len() != 1 {
            return Some(Refusal::new(format!(
                "a {:#} owns one repo; with row {} of {}, {name} works in {}.",
                called(CODE_OWNER),
                row.id(),
                self.id,
                works.join(", ")
            )));
        }
        // Whoever takes the row becomes the author of its open request.
        let judged = self
            .goes_with(row.id())
            .into_iter()
            .find(|pr| self.is_reviewer(pr, known));
        judged.map(|pr| {
            Refusal::new(format!(
                "you reviewed {pr}, which goes with row {} of {}, so you can't become its author.",
                row.id(),
                self.id
            ))
        })
    }

    fn refused_take(
        &self,
        refused: Refusal,
        plan: &Plan,
        waits: &Waits,
        taker: &Taker<'_>,
    ) -> Refusal {
        if taker.member.is_launched() || self.member_refusal(taker).is_some() {
            return refused;
        }
        let free: Vec<String> = plan
            .open_rows()
            .iter()
            .filter(|row| {
                waits.state(&self.id, row).ready()
                    && self.take_refusal(taker, row).is_none()
            })
            .map(|row| {
                format!(
                    "- co take {} {}: {}",
                    self.id,
                    row.id(),
                    Row::cut(&row.label)
                )
            })
            .collect();
        let role = called(&taker.member.role);
        let then = match free.is_empty() {
            true => format!("No row of {} is free for a {role}.", self.id),
            false => format!("Free for a {role} in {}:\n{}", self.id, free.join("\n")),
        };
        Refusal::new(format!("{}\n{then}", refused.reason()))
    }
}
