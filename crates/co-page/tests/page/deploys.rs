//! `page.deploys`: what stands of a task's deployments, in which order, and what it keeps off the page.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    Body,
    Conclusion,
    Deployed,
    RunRef,
    daemon::Serves as _,
};
use co_messages::{
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        room::Room,
    },
    underway::{
        self,
        Running,
        Underway,
        Usual,
    },
};
use co_page::{
    OneTask,
    deploys::{
        Deploy,
        Stands,
        StepStands,
        TaskDeploys,
    },
};

use crate::day::{
    Page,
    at,
};

/// The page over one company, and its deployments.
struct Desk {
    page: Page,
    route: TaskDeploys,
}

fn run(id: u64) -> RunRef {
    format!("https://github.com/acme/shop/actions/runs/{id}")
        .parse()
        .expect("a link")
}

fn step(name: &str, stands: underway::StepStands) -> underway::Step {
    underway::Step {
        name: name.to_owned(),
        stands,
        started: None,
        ended: None,
    }
}

/// The run `id` of T-0001, called `name`, that started at the second `started`.
fn running(id: u64, name: &str, started: u32, steps: Vec<underway::Step>) -> Running {
    Running {
        run: run(id),
        head: "a".repeat(40).parse().expect("a commit"),
        name: name.to_owned(),
        started: at(started),
        starter: None,
        tasks: BTreeSet::from(["T-0001".to_owned()]),
        steps,
        usual: Usual::default(),
    }
}

/// A step that went on from the second `from` to the second `to` and passed.
fn passed(name: &str, from: u32, to: u32) -> underway::Step {
    underway::Step {
        started: Some(at(from)),
        ended: Some(at(to)),
        ..step(name, underway::StepStands::Ended(Conclusion::Success))
    }
}

/// The end of the run `id` of the shop, 30 seconds in.
fn ended(id: u64, name: &str) -> Body {
    Deployed {
        run: run(id),
        attempt: 1,
        name: name.to_owned(),
        how: Conclusion::Failure,
        started: at(10),
        ended: at(30),
    }
    .into()
}

impl Desk {
    fn open() -> Desk {
        let page = Page::open();
        let history = History {
            tasks: "0f1e2d".into(),
            log: Vec::new(),
        };
        let folder = page.home.path().join("messages");
        let room = Arc::new(Room::of(
            Mailroom::start(&folder, &history, at(0)).expect("a start"),
        ));
        let route = TaskDeploys {
            underway: Arc::new(Underway::of(room)),
            staff: page.days.staff.clone(),
            screens: page.days.screens.clone(),
        };
        Desk { page, route }
    }

    fn of(&self, task: &str) -> Result<Vec<Deploy>, String> {
        let task = task.parse().expect("a task");
        let answer = self.route.serve(OneTask { task });
        answer
            .map(|found| found.deploys)
            .map_err(|refusal| refusal.to_string())
    }
}

/// Break: put an ended one first, name an earlier end, or call one that goes on beside a waiting step a waiting one.
#[test]
fn those_that_go_on_stand_before_the_last_that_ended() {
    let desk = Desk::open();
    desk.page
        .log("T-0001", 40, "co-watch", ended(1, "The shop"));
    desk.page
        .log("T-0001", 41, "co-watch", ended(2, "The shop"));
    let plan = || step("Plan", underway::StepStands::Goes);
    let apply = || step("Apply", underway::StepStands::Waits);
    let ran = running(3, "The till", 50, vec![plan(), apply()]);
    desk.route.underway.replace("till push", vec![ran]);
    let waits = running(4, "The door", 60, vec![apply()]);
    desk.route.underway.replace("door push", vec![waits]);
    let found = desk.of("T-0001").expect("the deployments");
    let stands: Vec<(u64, &Stands)> =
        found.iter().map(|one| (one.run.id, &one.stands)).collect();
    let approval = Stands::Waits {
        step: found[0].steps[0].name.clone(),
    };
    let end = Stands::Ended {
        how: Conclusion::Failure,
        at: at(30),
    };
    assert_eq!(stands, [(4, &approval), (3, &Stands::Goes), (2, &end)]);
    let steps = found[1].steps.iter().map(|step| step.stands.clone());
    assert_eq!(
        steps.collect::<Vec<_>>(),
        [StepStands::Goes, StepStands::Waits]
    );
}

/// Break: show a step's or a deployment's name that names what the page never shows, or say that a listed task exists.
#[test]
fn what_the_page_never_shows_stays_out() {
    let desk = Desk::open();
    let steps = vec![step("As T-0008 has it", underway::StepStands::Goes)];
    let shown = running(3, "The till", 50, steps);
    let hidden = running(4, "The door of T-0008", 60, Vec::new());
    desk.route
        .underway
        .replace("till push", vec![shown, hidden]);
    let found = desk.of("T-0001").expect("the deployments");
    assert_eq!(found.iter().map(|one| one.run.id).collect::<Vec<_>>(), [3]);
    assert_eq!(found[0].steps[0].name, None);
    let refused = |task: &str| desk.of(task).map_err(|why| why.replace(task, "it"));
    assert!(refused("T-0008").is_err());
    assert_eq!(refused("T-0008"), refused("T-0099"));
}

/// Two steps take 60 and 100, 120, 200 seconds, with 1,000 of a wait for a person between them in one run.
/// Break: count that wait, take the mean, or estimate from two runs.
#[test]
fn the_time_left_comes_from_the_middle_of_at_least_three_runs_that_passed() {
    let desk = Desk::open();
    let run_of = |wait: u32, apply: u32| {
        vec![
            passed("Plan", 0, 60),
            passed("Apply", 60 + wait, 60 + wait + apply),
        ]
    };
    let past = vec![run_of(1_000, 200), run_of(0, 100), run_of(5, 120)];
    let show = |steps: Vec<underway::Step>, past: &[Vec<underway::Step>]| {
        let usual = Usual::of(past.to_vec());
        let one = Running {
            usual,
            ..running(3, "The till", 5_000, steps)
        };
        desk.route.underway.replace("till push", vec![one]);
        desk.of("T-0001").expect("the deployments").remove(0)
    };
    let goes = |name: &str, from: u32| underway::Step {
        started: Some(at(from)),
        ..step(name, underway::StepStands::Goes)
    };
    let first = show(vec![goes("Plan", 5_010)], &past);
    assert_eq!(first.steps[0].ends, Some(at(5_070)));
    assert_eq!((first.ends, first.of), (Some(at(5_190)), Some(2)));
    let waits = vec![
        passed("Plan", 5_010, 5_060),
        step("Apply", underway::StepStands::Waits),
    ];
    let waiting = show(waits, &past);
    assert_eq!((waiting.ends, waiting.steps[1].ends), (None, None));
    // The first step took 50 seconds here, so 130 of the usual 180 are left when the second begins.
    let last = show(
        vec![passed("Plan", 5_010, 5_060), goes("Apply", 9_000)],
        &past,
    );
    assert_eq!(
        (last.ends, last.steps[1].ends),
        (Some(at(9_130)), Some(at(9_120)))
    );
    let new = show(vec![goes("Plan", 5_010)], &past[..2]);
    assert_eq!((new.ends, new.of, new.steps[0].ends), (None, None, None));
}

/// Break: add up steps that went on at the same time, or end the whole before its longest step.
#[test]
fn steps_side_by_side_count_once() {
    let desk = Desk::open();
    let past = vec![vec![passed("A", 0, 100), passed("B", 50, 160)]; 3];
    let goes = |name: &str, from: u32| underway::Step {
        started: Some(at(from)),
        ..step(name, underway::StepStands::Goes)
    };
    let one = Running {
        usual: Usual::of(past),
        ..running(
            3,
            "The till",
            1_000,
            vec![goes("A", 1_000), goes("B", 1_090)],
        )
    };
    desk.route.underway.replace("till push", vec![one]);
    let found = desk.of("T-0001").expect("the deployments").remove(0);
    let steps: Vec<_> = found.steps.iter().map(|step| step.ends).collect();
    assert_eq!(steps, [Some(at(1_100)), Some(at(1_200))]);
    assert_eq!(found.ends, Some(at(1_200)));
}
