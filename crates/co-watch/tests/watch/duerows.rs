//! The plans' due rows: who hears of one and on which pass, what a closed task's open rows come to, and a pass that is
//! late, repeated or failed.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::sync::Arc;
use std::time::Duration;

use co_fixtures::tasks::{session, step};
use co_messages::members::KeptStaff;
use co_store::roster::Change;
use co_store::task::Step;
use co_watch::duerows::DueRows;
use co_watch::duty::{Duty, Passed};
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
/// The row most tests follow, due on [`NEXT`]'s day.
const CHECK: Line = ("A. Check the alert, due 2026-12-18", "dry-developer", "open");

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
        self.tasks.append(TASK, &session(MANAGER), closed, None).unwrap();
    }

    /// One turn at `now` of the due rows duty, as a daemon started then holds it.
    fn turn(&self, now: &str) -> Passed {
        self.at(now);
        self.duties.turn(&mut DueRows {
            staff: Arc::new(KeptStaff::of(Arc::clone(self.store.reading()))),
            store: Arc::clone(self.store.reading()),
            tried: Vec::new(),
        })
    }

    /// Whom a turn at `now` told, and the rows it told each of, without the notice's first line.
    fn told(&self, now: &str) -> Vec<(String, String)> {
        let Passed::Told(ids) = self.turn(now) else {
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

/// `rows` as each of `members` is told them.
fn all(members: &[&str], rows: &str) -> Vec<(String, String)> {
    members
        .iter()
        .map(|member| ((*member).to_owned(), rows.to_owned()))
        .collect()
}

/// Break: tell the lead alone, or the owner alone; compare with the day before, and it rings on the 17th.
#[test]
fn a_due_row_is_told_to_its_owner_and_the_task_s_lead_as_its_day_starts() {
    let desk = Desk::planned(&[CHECK]);
    assert_eq!(desk.told("2026-12-17T23:59:59Z"), vec![]);
    let Passed::Told(ids) = desk.turn(NEXT) else {
        panic!("the turn did not run")
    };
    let sent: Vec<_> = ids.into_iter().map(|id| desk.room.logged(id)).collect();
    let text = "Rows of each task's plan.md that fall due:\n\
                - T-0001, due 2026-12-18, dry-developer, open: A. Check the alert, due 2026-12-18\n";
    let shape: Vec<_> = sent
        .iter()
        .map(|sent| (sent.to.join(" "), sent.notice, sent.text.as_str()))
        .collect();
    assert_eq!(
        shape,
        vec![(DEVELOPER.to_owned(), true, text), (LEAD.to_owned(), true, text)]
    );
}

/// Break: keep no time of the last pass, and a daemon started again on the day tells the row again.
#[test]
fn a_daemon_started_again_on_the_day_tells_nothing_twice() {
    let desk = Desk::planned(&[CHECK]);
    assert_eq!(desk.told(NEXT).len(), 2);
    assert_eq!(desk.told("2026-12-18T09:00:00Z"), vec![]);
    assert_eq!(desk.told("2026-12-19T00:00:00Z"), vec![]);
}

/// A daemon down over the day tells it at its first pass after, and no row due before it went down.
/// Break: tell the rows of the pass's own day alone.
#[test]
fn a_daemon_down_on_the_day_tells_the_row_once_it_is_back() {
    let old = ("B. Read the graph, due 2026-12-16", "dry-developer", "open");
    let desk = Desk::planned(&[old, CHECK]);
    assert_eq!(desk.told(EVE), vec![]);
    let row = "- T-0001, due 2026-12-18, dry-developer, open: A. Check the alert, due 2026-12-18\n";
    assert_eq!(desk.told("2026-12-21T08:00:00Z"), all(&[DEVELOPER, LEAD], row));
}

/// Break: take a missing record as the start of time, and the first daemon with the duty tells every old date.
#[test]
fn the_first_pass_ever_tells_its_own_day_alone_and_no_close() {
    let old = ("B. Read the graph, due 2026-11-27", "dry-developer", "open");
    let desk = Desk::planned(&[old, CHECK]);
    desk.close();
    let row = "- T-0001, due 2026-12-18, dry-developer, open: A. Check the alert, due 2026-12-18\n";
    assert_eq!(desk.told(NEXT), all(&[DEVELOPER, LEAD], row));
}

/// The row whose follow-up was lost read `done`. Break: read the open rows alone.
#[test]
fn a_done_row_is_told_and_a_dropped_one_is_not() {
    let desk = Desk::planned(&[
        ("A. Ship it; read the graph due 2026-12-18", "dry-developer", "done"),
        ("B. Undo it, due 2026-12-18", "dry-developer", "dropped"),
    ]);
    let row = "- T-0001, due 2026-12-18, dry-developer, done: A. Ship it; read the graph due 2026-12-18\n";
    assert_eq!(desk.told(NEXT), all(&[DEVELOPER, LEAD], row));
}

/// A free row, one whose owner left the staff, and one that names a member as its reviewer.
/// Break: take every member the cell names, and the reviewer hears; tell nobody where no owner is on the staff.
#[test]
fn a_row_with_no_owner_on_the_staff_is_told_to_the_lead_alone() {
    let desk = Desk::planned(&[
        ("A. One, due 2026-12-18", "free (developer)", "open"),
        ("B. Two, due 2026-12-18", "dry-peer; reviews: dry-developer", "open"),
    ]);
    let rows = "- T-0001, due 2026-12-18, free, open: A. One, due 2026-12-18\n\
                - T-0001, due 2026-12-18, dry-peer, open: B. Two, due 2026-12-18\n";
    assert_eq!(desk.told(NEXT), all(&[LEAD], rows));
}

/// Break: tell the lead beside each owner, and a lead that owns the row hears twice.
#[test]
fn a_lead_that_owns_the_row_hears_once() {
    let desk = Desk::planned(&[("A. One, due 2026-12-18", "dry-team-lead", "open")]);
    let row = "- T-0001, due 2026-12-18, dry-team-lead, open: A. One, due 2026-12-18\n";
    assert_eq!(desk.told(NEXT), all(&[LEAD], row));
}

/// Break: keep a lead that left, and the message goes to a session nobody reads.
#[test]
fn a_task_whose_lead_and_manager_left_is_the_managers_to_hear_of() {
    let desk = Desk::planned(&[CHECK]);
    desk.fire("dry-team-lead");
    desk.fire("dry-manager");
    desk.hire("local_chief", "chief", "manager");
    desk.close();
    let told: Vec<String> = desk.told(NEXT).into_iter().map(|(to, _)| to).collect();
    assert_eq!(told, vec![DEVELOPER, "local_chief"]);
}

/// Break: name every row of the plan; read the open tasks alone, and the row due later is lost with the close.
#[test]
fn a_closed_task_names_its_open_rows_to_its_lead_once_and_its_due_row_still_rings() {
    let desk = Desk::planned(&[
        ("A. Ship it", "dry-developer", "done"),
        ("B. Tell the users", "dry-developer", "open"),
        ("C. Shipped; read the graph due 2026-12-20", "dry-developer", "done"),
    ]);
    assert_eq!(desk.told(EVE), vec![]);
    desk.close();
    assert_eq!(
        desk.told(NEXT),
        all(&[LEAD], "- dry-developer, open: B. Tell the users\n")
    );
    assert_eq!(desk.told("2026-12-19T00:00:00Z"), vec![]);
    let row = "- T-0001, due 2026-12-20, dry-developer, done: C. Shipped; read the graph due 2026-12-20\n";
    assert_eq!(desk.told("2026-12-20T00:00:00Z"), all(&[DEVELOPER, LEAD], row));
}

/// With no manager on the staff the message for the lead goes nowhere, so the pass fails after the owner's.
/// Break: move the last pass on before the messages are out.
#[test]
fn a_pass_whose_message_fails_tells_the_rest_at_the_next_once() {
    let desk = Desk::planned(&[CHECK]);
    desk.fire("dry-team-lead");
    desk.fire("dry-manager");
    desk.close();
    assert_eq!(desk.turn(NEXT), Passed::Failed);
    assert_eq!(desk.messages(), 1);
    desk.hire("local_chief", "chief", "manager");
    let row = "- T-0001, due 2026-12-18, dry-developer, open: A. Check the alert, due 2026-12-18\n";
    assert_eq!(desk.told("2026-12-18T00:05:00Z"), all(&["local_chief"], row));
    assert_eq!(desk.told("2026-12-18T00:10:00Z"), vec![]);
}

/// Break: end the pass at the plan that doesn't read, and no task's rows are told; or take the pass that missed it for
/// one that read it, and its row is never told.
#[test]
fn a_plan_that_does_not_read_holds_up_no_other_and_is_told_once_it_reads() {
    let desk = Desk::planned(&[CHECK]);
    let other = desk.tasks.create("Another", &session(MANAGER)).id;
    let plan = desk.store.root().join(&other).join("plan.md");
    fs::set_permissions(&plan, Permissions::from_mode(0o000)).expect("nobody may read it");
    assert_eq!(desk.told(EVE), vec![]);
    let rows = all(
        &[DEVELOPER, LEAD],
        "- T-0001, due 2026-12-18, dry-developer, open: A. Check the alert, due 2026-12-18\n",
    );
    assert_eq!(desk.told(NEXT), rows);
    fs::set_permissions(&plan, Permissions::from_mode(0o600)).expect("it reads again");
    fs::write(
        &plan,
        "| task | owner | state |\n|---|---|---|\n| B. Look, due 2026-12-18 | dry-manager | open |\n",
    )
    .unwrap();
    let told = desk.told("2026-12-18T00:05:00Z");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].1.contains("B. Look"), "{told:?}");
    assert_eq!(desk.told("2026-12-18T00:10:00Z"), vec![]);
}

/// Break: a day from the last pass, and each pass after a restart at noon runs at noon.
#[test]
fn the_next_pass_is_at_the_start_of_the_next_utc_day() {
    let desk = Desk::planned(&[]);
    let duty = DueRows {
        staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
        store: Arc::clone(desk.store.reading()),
        tried: Vec::new(),
    };
    let every = |now: &str| duty.every(now.parse().unwrap());
    assert_eq!(every("2026-12-18T21:30:00Z"), Duration::from_secs(9_000));
    assert_eq!(every(NEXT), Duration::from_secs(86_400));
}
