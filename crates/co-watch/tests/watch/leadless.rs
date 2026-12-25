//! Tasks nobody leads on: who hears of one, with what command, and how often.

use std::sync::Arc;

use co_fixtures::tasks::{session, step};
use co_store::task::Step;
use co_watch::duty::Passed;
use co_watch::leadless::Leadless;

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
        self.tasks.append(TASK, &session(MANAGER), step(to, ""), None).unwrap();
    }

    /// The texts one pass of the duty told, each to whom.
    fn lacking(&self) -> Vec<(String, String)> {
        self.at(NOW);
        let mut duty = Leadless {
            store: Arc::clone(self.store.reading()),
            room: Arc::clone(&self.room),
        };
        let Passed::Told(ids) = self.duties.turn(&mut duty) else {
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
        text.starts_with("T-0001 has no unfinished row left in its plan."),
        "{text}"
    );
    assert!(text.contains("`co step T-0001 "), "{text}");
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
    // Another manager stays on the staff, to hear of it.
    desk.hire("local_manager-2", "dry-manager-2", "manager");
    desk.fire("dry-team-lead");
    desk.fire("dry-manager");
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

/// Break: drop the step from the look, and a task at its triage, which the managers lead, is told.
#[test]
fn a_task_at_its_triage_is_no_news() {
    let desk = Desk::executing("done");
    desk.stepped(Step::Triage);
    assert_eq!(desk.lacking(), []);
}
