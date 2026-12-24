//! `page.steps`: the time of each step a task went through, and what it keeps off the page.

use co_core::company::OWNER_WORD;
use co_core::daemon::Serves as _;
use co_core::{Blocker, Body, Refusal, Resolved};
use co_page::steps::{Ask, Span, TaskSteps, Walk};
use co_store::task::Step;

use crate::day::{Page, at, blocker, step};

const TASK: &str = "T-0001";
const LEAD: &str = "local_lead";

impl Page {
    fn walks(&self, task: &str) -> Result<Vec<Walk>, Refusal> {
        let route = TaskSteps {
            staff: self.days.staff.clone(),
            screens: self.days.screens.clone(),
        };
        let task = task.parse().expect("a task");
        Ok(route.serve(Ask { task })?.steps)
    }

    /// The blocker `id` for `to` stands in the log of the task from the second `from` until `until`.
    fn blocks(&self, id: &str, to: &str, from: u32, until: Option<u32>) {
        let raised = Blocker {
            id: id.into(),
            to: to.into(),
            ..blocker("Which colour?", &[])
        };
        self.log(TASK, from, LEAD, raised.into());
        let answer = || -> Body {
            Resolved {
                blocker: id.into(),
                decision: "red".into(),
            }
            .into()
        };
        if let Some(until) = until {
            self.log(TASK, until, LEAD, answer());
        }
    }
}

fn span(started: u32, ended: Option<u32>) -> Span {
    Span {
        started: at(started),
        ended: ended.map(at),
    }
}

/// Each stay's step and time.
fn times(walks: &[Walk]) -> Vec<(Step, Span)> {
    walks.iter().map(|walk| (walk.step, walk.time)).collect()
}

/// Breaks, each in turn: end a step where it is logged again with another note; join a step gone back to with its first
/// stay; or show a done task's last step as one that goes on.
#[test]
fn each_step_stands_with_its_time() {
    let page = Page::open();
    let steps = |all: &[(u32, &str, &str)]| {
        for &(second, name, note) in all {
            page.log(TASK, second, LEAD, step(name, note));
        }
    };
    steps(&[
        (10, "triage", ""),
        (20, "execution", "rows A to C"),
        (30, "execution", "row D"),
        (50, "planning", "one more part"),
        (60, "execution", ""),
    ]);
    let walks = page.walks(TASK).expect("the steps");
    let until = |from, to| span(from, Some(to));
    let mut told = vec![
        (Step::Intake, until(0, 10)),
        (Step::Triage, until(10, 20)),
        (Step::Execution, until(20, 50)),
        (Step::Planning, until(50, 60)),
        (Step::Execution, span(60, None)),
    ];
    assert_eq!(times(&walks), told);

    steps(&[(90, "done", "")]);
    told[4].1.ended = Some(at(90));
    assert_eq!(times(&page.walks(TASK).expect("the steps")), told);

    let wire = serde_json::to_string(&walks[4]).expect("its JSON");
    let shape = r#"{"step":"execution","started":"2026-12-18T00:01:00+00:00","ended":null,"logged_waits":[]}"#;
    assert_eq!(wire, shape);
    assert_eq!(serde_json::from_str::<Walk>(&wire).expect("it reads"), walks[4]);
}

/// Breaks, each in turn: count a blocker for a member; count two that overlap twice; or leave a wait whole in each step it
/// reaches into.
#[test]
fn a_blocker_for_the_owner_is_a_wait_of_the_steps_it_stood_in() {
    let page = Page::open();
    page.log(TASK, 10, LEAD, step("planning", ""));
    page.blocks("B1", OWNER_WORD, 12, Some(18));
    page.blocks("B2", OWNER_WORD, 15, Some(25));
    page.blocks("B3", "manager", 26, Some(40));
    page.log(TASK, 20, LEAD, step("execution", ""));
    page.blocks("B4", OWNER_WORD, 50, None);
    let walks = page.walks(TASK).expect("the steps");
    let waits: Vec<_> = walks.iter().map(|walk| walk.logged_waits.clone()).collect();
    assert_eq!(
        waits,
        [
            vec![],
            vec![span(12, Some(20))],
            vec![span(20, Some(25)), span(50, None)],
        ]
    );
}

/// Break: answer for a task the page never shows, or refuse it in words of its own.
#[test]
fn a_task_the_page_never_shows_is_refused_as_one_that_does_not_exist() {
    let page = Page::open();
    let refused = |task: &str| page.walks(task).expect_err("no such task").to_string();
    assert_eq!(refused("T-0008"), "page.steps: no task T-0008");
    assert_eq!(refused("T-0009"), "page.steps: no task T-0009");
}
