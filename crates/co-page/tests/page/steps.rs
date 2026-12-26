//! `page.steps`: the time of each step a task went through, and what it keeps off the page.

use std::sync::Arc;

use co_core::{
    Blocker,
    Body,
    Refusal,
    Resolved,
    RouteName,
    Routed,
    company::OWNER_WORD,
    daemon::Serves as _,
};
use co_fixtures::tasks::step;
use co_messages::members::KeptStaff;
use co_page::{
    OneTask,
    steps::{
        Span,
        TaskSteps,
        Walk,
        Walked,
    },
};
use co_store::{
    raised::{
        Raised,
        RaisedId,
        Stands,
    },
    store::Store,
    task::Step,
};

use crate::day::{
    Page,
    at,
    blocker,
};

const TASK: &str = "T-0001";
const LEAD: &str = "local_lead";

impl Page {
    fn walks(&self, task: &str) -> Result<Vec<Walk>, Refusal> {
        Ok(self.walked(task)?.steps)
    }

    fn walked(&self, task: &str) -> Result<Walked, Refusal> {
        // The test's lines stand in no journal, so a kept index would miss them.
        let store = Arc::new(Store::folder(self.home.path().join("tasks")));
        let route = TaskSteps {
            questions: self.questions.clone(),
            staff: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
            screens: self.days.screens.clone(),
        };
        let task = task.parse().expect("a task");
        route.serve(OneTask { task })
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
    let steps = |all: &[(u32, Step, &str)]| {
        for &(second, name, note) in all {
            page.log(TASK, second, LEAD, step(name, note));
        }
    };
    steps(&[
        (10, Step::Triage, ""),
        (20, Step::Execution, "rows A to C"),
        (30, Step::Execution, "row D"),
        (50, Step::Planning, "one more part"),
        (60, Step::Execution, ""),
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

    steps(&[(90, Step::Done, "")]);
    told[4].1.ended = Some(at(90));
    assert_eq!(times(&page.walks(TASK).expect("the steps")), told);

    let wire = serde_json::to_string(&walks[4]).expect("its JSON");
    let shape = r#"{"step":"execution","started":"2026-12-18T00:01:00+00:00","ended":null,"logged_waits":[]}"#;
    assert_eq!(wire, shape);
    assert_eq!(
        serde_json::from_str::<Walk>(&wire).expect("it reads"),
        walks[4]
    );
}

/// Breaks, each in turn: count a blocker for a member; count a question that blocks nothing; count an overlap twice; or
/// count a wait whole in each step it reaches.
#[test]
fn a_blocker_for_the_owner_is_a_wait_of_the_steps_it_stood_in() {
    let page = Page::open();
    page.log(TASK, 10, LEAD, step(Step::Planning, ""));
    page.blocks("B1", OWNER_WORD, 12, Some(18));
    page.blocks("B2", OWNER_WORD, 15, Some(25));
    page.blocks("B3", "manager", 26, Some(40));
    page.log(TASK, 20, LEAD, step(Step::Execution, ""));
    page.blocks("B4", OWNER_WORD, 50, None);
    for (id, blocks, from, until) in [("Q-0001", true, 28, 30), ("Q-0002", false, 32, 34)]
    {
        let asked = Raised {
            id: RaisedId::Question(id.parse().expect("an id")),
            to: OWNER_WORD.to_owned(),
            since: at(from),
            blocks,
            stands: Stands::Ended(at(until)),
        };
        page.questions.add(TASK, asked);
    }
    let walks = page.walks(TASK).expect("the steps");
    let waits: Vec<_> = walks.iter().map(|walk| walk.logged_waits.clone()).collect();
    assert_eq!(
        waits,
        [
            vec![],
            vec![span(12, Some(20))],
            vec![span(20, Some(25)), span(28, Some(30)), span(50, None)],
        ]
    );
}

/// Breaks, each in turn: name the steps that the short route skips; name some before the route is known; or name the
/// end as a step.
#[test]
fn the_steps_ahead_are_those_of_its_route() {
    let routed = |route| -> Body {
        Routed {
            route,
            answers: [].into(),
            agree: Vec::new(),
            note: String::new(),
        }
        .into()
    };
    let last = [Step::Execution, Step::Knowledge, Step::Learning];
    let long = [
        &[Step::Discovery, Step::Clarification, Step::Planning][..],
        &last,
    ]
    .concat();
    for (route, all) in [
        (RouteName::Direct, last.to_vec()),
        (RouteName::Discovery, long),
    ] {
        let page = Page::open();
        let ahead = || page.walked(TASK).expect("the steps").ahead;
        assert_eq!(ahead(), [Step::Triage]);
        page.log(TASK, 10, LEAD, step(Step::Triage, ""));
        assert_eq!(ahead(), [], "no route yet");
        page.log(TASK, 11, LEAD, routed(route));
        assert_eq!(ahead(), all);
        page.log(TASK, 20, LEAD, step(Step::Execution, ""));
        assert_eq!(ahead(), [Step::Knowledge, Step::Learning]);
        page.log(TASK, 30, LEAD, step(Step::Done, ""));
        assert_eq!(ahead(), []);
    }
}

/// Break: answer for a task the page never shows, or refuse it in words of its own.
#[test]
fn a_task_the_page_never_shows_is_refused_as_one_that_does_not_exist() {
    let page = Page::open();
    let refused = |task: &str| page.walks(task).expect_err("no such task").to_string();
    assert_eq!(refused("T-0008"), "page.steps: no task T-0008");
    assert_eq!(refused("T-0009"), "page.steps: no task T-0009");
}
