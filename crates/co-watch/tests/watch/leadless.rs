//! Tasks nobody leads on: who hears of one, with what command, and how often.

use std::{
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::Paused;
use co_fixtures::tasks::{
    session,
    step,
};
use co_messages::messages::room::Part;
use co_store::task::Step;
use co_watch::{
    duty::{
        Duty as _,
        Passed,
    },
    leadless::Leadless,
};

use crate::duties::Desk;

/// The staffed task (co-fixtures' `TaskFolder::staffed`).
const TASK: &str = "T-0001";
const MANAGER: &str = "local_manager";
const NOW: &str = "2026-12-18T10:00:00Z";

impl Desk {
    /// The staffed task at its execution, its plan the row `state` holds.
    fn executing(state: &'static str) -> Desk {
        let desk = Desk::planned(&[("A. Check the alert", "dry-developer", state)]);
        desk.stepped(Step::Execution);
        desk
    }

    /// The manager moves the task to `to`.
    fn stepped(&self, to: Step) {
        self.tasks
            .append(TASK, &session(MANAGER), step(to, ""), None)
            .unwrap();
    }

    /// The lead and the manager leave the staff; another manager stays, to hear of the task.
    pub(crate) fn leaderless(&self) {
        self.hire("local_manager-2", "dry-manager-2", "manager");
        self.fire("dry-team-lead");
        self.fire("dry-manager");
    }

    /// The duty, reading this desk.
    pub(crate) fn leadless(&self) -> Leadless {
        Leadless {
            store: Arc::clone(self.store.reading()),
            room: Arc::clone(&self.room),
        }
    }

    /// The texts one pass of the duty told, each to whom.
    fn lacking(&self) -> Vec<(String, String)> {
        self.at(NOW);
        let Passed::Told(ids) = self.duties.turn(&mut self.leadless()) else {
            panic!("the pass did not run")
        };
        let sent = ids.into_iter().map(|id| self.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }
}

/// Breaks: keep no record of what was told, and the second pass tells it again; keep a told lack after it was mended,
/// and its return tells nothing.
#[test]
fn a_task_with_every_row_closed_is_told_to_the_managers_once_until_it_comes_back() {
    let desk = Desk::executing("done");
    let told = desk.lacking();
    assert_eq!(told.len(), 1, "{told:?}");
    let (to, text) = &told[0];
    assert_eq!(to, MANAGER);
    assert!(
        text.contains("- T-0001 has no unfinished row left in its plan."),
        "{text}"
    );
    assert!(text.contains("`co step T-0001 "), "{text}");
    assert!(
        text.contains("`co plan T-0001 plan.md --base-file <copy> --body-file <file>`"),
        "{text}"
    );
    assert_eq!(desk.lacking(), [], "told once");
    desk.stepped(Step::Execution);
    assert_eq!(desk.lacking(), [], "a change of the task is no new lack");
    desk.plan(&[("A. Check the alert", "dry-developer", "open")]);
    assert_eq!(desk.lacking(), []);
    desk.plan(&[("A. Check the alert", "dry-developer", "done")]);
    assert_eq!(desk.lacking().len(), 1, "the lack came back");
}

/// Break: count the leads gone from the staff as there, and nobody hears of the task.
#[test]
fn a_task_whose_lead_and_manager_left_is_told_with_the_assign_that_mends_it() {
    let desk = Desk::executing("open");
    assert_eq!(desk.lacking(), []);
    desk.leaderless();
    let told = desk.lacking();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0]
            .1
            .contains("`co assign T-0001 team-lead <session> --name <name>`"),
        "{}",
        told[0].1
    );
}

/// Break: count a lead or manager whom the staff never hired as gone, and the first session of a new company, which
/// manages its task unhired, hears that nobody leads it.
#[test]
fn a_task_led_by_sessions_never_hired_is_no_news() {
    let desk = Desk::new();
    desk.plan(&[("A. Check the alert", "dry-developer", "open")]);
    desk.stepped(Step::Execution);
    assert_eq!(desk.lacking(), []);
}

/// Break: drop the step from the look, and a task at its triage, which the managers lead, is told.
#[test]
fn a_task_at_its_triage_is_no_news() {
    let desk = Desk::executing("done");
    desk.leaderless();
    desk.stepped(Step::Triage);
    assert_eq!(desk.lacking(), []);
}

/// Break: drop the pause from the look, and a task the owner paused is told.
#[test]
fn a_paused_task_is_no_news() {
    let desk = Desk::executing("done");
    desk.leaderless();
    let word = "W-0001".parse().unwrap();
    desk.tasks
        .append(TASK, &session(MANAGER), Paused { word }.into(), None)
        .unwrap();
    assert_eq!(desk.lacking(), []);
}

/// Break: count a plan without rows as one whose rows are all closed.
#[test]
fn a_plan_without_rows_is_not_finished() {
    let desk = Desk::executing("open");
    desk.plan(&[]);
    assert_eq!(desk.lacking(), []);
}

/// Break: count a row as left while it is open, and one that is done with its link behind it leaves the task unnamed.
#[test]
fn a_row_done_with_its_link_behind_it_leaves_nothing() {
    let desk = Desk::executing("done (https://github.com/acme/site/pull/1)");
    assert_eq!(desk.lacking().len(), 1);
}

/// Break: look at the rows outside the execution, and a task still at its planning is told.
#[test]
fn closed_rows_before_the_execution_are_no_news() {
    let desk = Desk::executing("done");
    desk.stepped(Step::Planning);
    assert_eq!(desk.lacking(), []);
}

/// Break: send a message for each lack, and the managers are woken twice.
#[test]
fn the_lacks_of_one_pass_are_told_in_one_message() {
    let desk = Desk::executing("done");
    desk.leaderless();
    let told = desk.lacking();
    assert_eq!(told.len(), 1, "{told:?}");
    let text = &told[0].1;
    assert!(text.contains("- T-0001 has no team lead"), "{text}");
    assert!(text.contains("- T-0001 has no unfinished row"), "{text}");
}

/// Break: wake at every change of the sessions, and a turn that begins or ends starts a pass.
#[test]
fn a_session_that_only_turns_wakes_nothing() {
    let desk = Desk::executing("open");
    let mut news = desk.leadless().news().unwrap().unwrap();
    news.wait().unwrap();
    let (woke, wakes) = mpsc::channel();
    let waiting = thread::spawn(move || {
        news.wait().unwrap();
        woke.send(()).unwrap();
    });
    desk.room.moved(Part::Staff);
    // Nothing announces a wait that goes on: a second is the bounded sample.
    assert!(
        wakes.recv_timeout(Duration::from_secs(1)).is_err(),
        "a turn woke the duty"
    );
    desk.plan(&[("A. Check the alert", "dry-developer", "done")]);
    desk.room.moved(Part::Store);
    wakes
        .recv_timeout(Duration::from_secs(30))
        .expect("a closed row wakes the duty");
    waiting.join().unwrap();
}
