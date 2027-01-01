//! The rows that a closed task left open: who hears of them, and a pass that is repeated or failed.

use co_core::StaffLimits;
use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    sync::Arc,
    time::Duration,
};

use co_fixtures::{
    settings::{
        off,
        settings,
    },
    tasks::{
        session,
        step,
    },
};
use co_messages::members::KeptStaff;
use co_store::{
    roster::{
        Change,
        Rest,
    },
    task::Step,
};
use co_watch::{
    duty::{
        Duty,
        Passed,
    },
    leftrows::LeftRows,
};
use jiff::Timestamp;

use crate::duties::Desk;

/// The staffed task (co-fixtures' `TaskFolder::staffed`), whose events, its close among them, are of the 17th at 10:00.
const TASK: &str = "T-0001";
/// The pass before the task's events.
const EVE: &str = "2026-12-17T00:00:00Z";
/// The pass of the day after.
const NEXT: &str = "2026-12-18T00:00:00Z";
const LEAD: &str = "local_team-lead";
const DEVELOPER: &str = "local_developer";
const MANAGER: &str = "local_manager";

/// A row as a plan writes one: its label, its owner cell and its state.
pub(crate) type Line = (&'static str, &'static str, &'static str);
/// The row most tests follow, and its line in the notice.
const CHECK: Line = ("A. Check the alert", "dry-developer", "open");
const LISTED: &str = "- dry-developer, open: A. Check the alert\n";

impl Desk {
    /// The desk whose staff are the staffed task's developer, team lead and manager, its plan the rows `lines`.
    pub(crate) fn planned(lines: &[Line]) -> Desk {
        let desk = Desk::new();
        desk.hire(DEVELOPER, "dry-developer", "developer");
        desk.hire(LEAD, "dry-team-lead", "team-lead");
        desk.hire(MANAGER, "dry-manager", "manager");
        desk.plan(lines);
        desk
    }

    pub(crate) fn hire(&self, session: &str, name: &str, role: &str) {
        let hired = Change::Hired {
            at: EVE.parse::<Timestamp>().unwrap().into(),
            session: session.to_owned(),
            name: name.to_owned(),
            role: role.to_owned(),
            harness: "claude".to_owned(),
        };
        self.roster(hired, "staff hire");
    }

    pub(crate) fn fire(&self, name: &str) {
        let fired = Change::Fired {
            at: EVE.parse::<Timestamp>().unwrap().into(),
            name: name.to_owned(),
        };
        self.roster(fired, "staff fire");
    }

    /// The member `name` put to rest.
    pub(crate) fn rests(&self, name: &str) {
        let rest = Change::Rest(Rest {
            at: EVE.parse::<Timestamp>().unwrap().into(),
            name: name.to_owned(),
            by: MANAGER.to_owned(),
            why: "little is left of its plan".to_owned(),
            size: None,
        });
        self.roster(rest, "staff rest");
    }

    pub(crate) fn plan(&self, lines: &[Line]) {
        let rows: String = lines
            .iter()
            .map(|(label, owner, state)| format!("| {label} | {owner} | {state} |\n"))
            .collect();
        let text = format!("| task | owner | state |\n|---|---|---|\n{rows}");
        fs::write(self.store.root().join(TASK).join("plan.md"), text).unwrap();
    }

    fn close(&self) {
        let closed = step(Step::Done, "finished: the last pull request merged");
        self.tasks
            .append(TASK, &session(MANAGER), closed, None)
            .unwrap();
    }

    /// One turn at `now` of the duty, as a daemon started then holds it.
    fn turn(&self, now: &str) -> Passed {
        self.turn_by(now, StaffLimits::default())
    }

    /// The same in a company with these limits.
    fn turn_by(&self, now: &str, limits: StaffLimits) -> Passed {
        self.at(now);
        self.duties.turn(&mut LeftRows {
            staff: Arc::new(KeptStaff::of(Arc::clone(self.store.reading()))),
            settings: settings(limits),
            store: Arc::clone(self.store.reading()),
            tried: Vec::new(),
        })
    }

    /// Whom a turn at `now` told, and the rows it told each of, without the notice's first line.
    fn told(&self, now: &str) -> Vec<(String, String)> {
        self.names_told(self.turn(now))
    }

    /// The same of a turn that ended as `passed`.
    fn names_told(&self, passed: Passed) -> Vec<(String, String)> {
        let Passed::Told(ids) = passed else {
            panic!("the turn did not run")
        };
        ids.into_iter()
            .map(|id| self.room.logged(id))
            .map(|sent| {
                let (_, rows) = sent.text.split_once('\n').expect("a first line");
                (sent.to.join(" "), rows.to_owned())
            })
            .collect()
    }
}

/// `rows` as `member` is told them.
fn told(member: &str, rows: &str) -> Vec<(String, String)> {
    vec![(member.to_owned(), rows.to_owned())]
}

/// Breaks: name every row of the plan; tell of an open task's rows; tell at each pass; or tell at the first pass ever, and a
/// new daemon tells of every task that closed before it.
#[test]
fn a_closed_task_names_its_open_rows_to_its_lead_once() {
    let desk = Desk::planned(&[("B. Ship it", "dry-developer", "done"), CHECK]);
    assert_eq!(desk.told(EVE), vec![]);
    desk.close();
    let Passed::Told(ids) = desk.turn(NEXT) else {
        panic!("the turn did not run")
    };
    let sent: Vec<_> = ids.into_iter().map(|id| desk.room.logged(id)).collect();
    let text = format!(
        "T-0001 closed with these rows of its plan.md open. Move each to an open task, or drop it:\n{LISTED}"
    );
    let shape: Vec<_> = sent
        .iter()
        .map(|sent| (sent.to.join(" "), sent.notice, sent.text.as_str()))
        .collect();
    assert_eq!(shape, vec![(LEAD.to_owned(), true, text.as_str())]);
    assert_eq!(desk.told("2026-12-19T00:00:00Z"), vec![]);

    let late = Desk::planned(&[CHECK]);
    late.close();
    assert_eq!(late.told(NEXT), vec![]);
}

/// Break: tell of every row that is not closed, and the lead is asked to move one whose work is merged.
#[test]
fn a_row_that_is_done_with_a_note_behind_it_is_no_open_one() {
    let desk = Desk::planned(&[("B. Ship it", "dry-developer", "done (merged)"), CHECK]);
    assert_eq!(desk.told(EVE), vec![]);
    desk.close();
    assert_eq!(desk.told(NEXT), told(LEAD, LISTED));
}

/// Break: keep a lead that left, and the message goes to a session nobody reads.
#[test]
fn a_task_whose_lead_and_manager_left_is_the_managers_to_hear_of() {
    let desk = Desk::planned(&[CHECK]);
    assert_eq!(desk.told(EVE), vec![]);
    desk.fire("dry-team-lead");
    desk.fire("dry-manager");
    desk.hire("local_chief", "chief", "manager");
    desk.close();
    assert_eq!(desk.told(NEXT), told("local_chief", LISTED));
}

/// Break: count only who left as gone, and the rows go to a lead who reads nothing.
#[test]
fn a_task_whose_lead_is_off_is_its_managers_to_hear_of() {
    let desk = Desk::planned(&[CHECK]);
    assert_eq!(desk.told(EVE), vec![]);
    desk.close();
    let passed = desk.turn_by(NEXT, off("dry-team-lead"));
    assert_eq!(desk.names_told(passed), told(MANAGER, LISTED));
}

/// Break: move the last pass on before the messages are out.
#[test]
fn a_pass_whose_message_fails_tells_it_at_the_next_once() {
    let desk = Desk::planned(&[CHECK]);
    assert_eq!(desk.told(EVE), vec![]);
    desk.fire("dry-team-lead");
    desk.fire("dry-manager");
    desk.close();
    assert_eq!(desk.turn(NEXT), Passed::Failed);
    desk.hire("local_chief", "chief", "manager");
    assert_eq!(
        desk.told("2026-12-18T00:05:00Z"),
        told("local_chief", LISTED)
    );
    assert_eq!(desk.told("2026-12-18T00:10:00Z"), vec![]);
}

/// Break: end the pass at the plan that does not read; or take the pass that missed it for one that read it.
#[test]
fn a_plan_that_does_not_read_is_told_once_it_reads() {
    let desk = Desk::planned(&[CHECK]);
    assert_eq!(desk.told(EVE), vec![]);
    desk.close();
    let plan = desk.store.root().join(TASK).join("plan.md");
    fs::set_permissions(&plan, Permissions::from_mode(0o000))
        .expect("nobody may read it");
    assert_eq!(desk.told(NEXT), vec![]);
    let fails = desk.duties.records.fails().expect("the records");
    let keys: Vec<&str> = fails.iter().map(|one| &*one.key).collect();
    assert_eq!(keys, [format!("plan {TASK}")]);
    fs::set_permissions(&plan, Permissions::from_mode(0o600)).expect("it reads again");
    assert_eq!(desk.told("2026-12-18T00:05:00Z"), told(LEAD, LISTED));
    assert_eq!(desk.told("2026-12-18T00:10:00Z"), vec![]);
}

/// Break: a day from the last pass, and each pass after a restart at noon runs at noon.
#[test]
fn the_next_pass_is_at_the_start_of_the_next_utc_day() {
    let desk = Desk::planned(&[]);
    let duty = LeftRows {
        staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
        settings: settings(StaffLimits::default()),
        store: Arc::clone(desk.store.reading()),
        tried: Vec::new(),
    };
    let every = |now: &str| duty.every(now.parse().unwrap());
    assert_eq!(every("2026-12-18T21:30:00Z"), Duration::from_secs(9_000));
    assert_eq!(every(NEXT), Duration::from_secs(86_400));
}
