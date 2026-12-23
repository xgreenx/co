//! `page.deploys`: what stands of a task's deployments, in which order, and what it keeps off the page.

use std::collections::BTreeSet;
use std::sync::Arc;

use co_core::daemon::Serves as _;
use co_core::{Body, Conclusion, Deployed, RunRef};
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::room::Room;
use co_messages::underway::{self, Running, Underway};
use co_page::deploys::{Ask, Deploy, Stands, StepStands, TaskDeploys};

use crate::day::{Page, at};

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
        name: name.to_owned(),
        started: at(started),
        starter: None,
        tasks: BTreeSet::from(["T-0001".to_owned()]),
        steps,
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
        let room = Arc::new(Room::of(Mailroom::start(&folder, &history, at(0)).expect("a start")));
        let route = TaskDeploys {
            underway: Arc::new(Underway::of(room)),
            staff: page.days.staff.clone(),
            screens: page.days.screens.clone(),
        };
        Desk { page, route }
    }

    fn of(&self, task: &str) -> Result<Vec<Deploy>, String> {
        let task = task.parse().expect("a task");
        let answer = self.route.serve(Ask { task });
        answer.map(|found| found.deploys).map_err(|refusal| refusal.to_string())
    }
}

/// Break: put an ended one first, name an earlier end, or call one that goes on beside a waiting step a waiting one.
#[test]
fn those_that_go_on_stand_before_the_last_that_ended() {
    let desk = Desk::open();
    desk.page.log("T-0001", 40, "co-watch", ended(1, "The shop"));
    desk.page.log("T-0001", 41, "co-watch", ended(2, "The shop"));
    let plan = || step("Plan", underway::StepStands::Goes);
    let apply = || step("Apply", underway::StepStands::Waits);
    let ran = running(3, "The till", 50, vec![plan(), apply()]);
    desk.route.underway.replace("till push", vec![ran]);
    let waits = running(4, "The door", 60, vec![apply()]);
    desk.route.underway.replace("door push", vec![waits]);
    let found = desk.of("T-0001").expect("the deployments");
    let stands: Vec<(u64, &Stands)> = found.iter().map(|one| (one.run.id, &one.stands)).collect();
    let approval = Stands::Waits {
        step: found[0].steps[0].name.clone(),
    };
    let end = Stands::Ended {
        how: Conclusion::Failure,
        at: at(30),
    };
    assert_eq!(stands, [(4, &approval), (3, &Stands::Goes), (2, &end)]);
    let steps = found[1].steps.iter().map(|step| step.stands.clone());
    assert_eq!(steps.collect::<Vec<_>>(), [StepStands::Goes, StepStands::Waits]);
}

/// Break: show a step's or a deployment's name that names what the page never shows, or say that a listed task exists.
#[test]
fn what_the_page_never_shows_stays_out() {
    let desk = Desk::open();
    let steps = vec![step("As T-0008 has it", underway::StepStands::Goes)];
    let shown = running(3, "The till", 50, steps);
    let hidden = running(4, "The door of T-0008", 60, Vec::new());
    desk.route.underway.replace("till push", vec![shown, hidden]);
    let found = desk.of("T-0001").expect("the deployments");
    assert_eq!(found.iter().map(|one| one.run.id).collect::<Vec<_>>(), [3]);
    assert_eq!(found[0].steps[0].name, None);
    let refused = |task: &str| desk.of(task).map_err(|why| why.replace(task, "it"));
    assert!(refused("T-0008").is_err());
    assert_eq!(refused("T-0008"), refused("T-0099"));
}
