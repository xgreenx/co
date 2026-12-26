//! `page.steps`: a task that waited for its owner at one step and stands at the next.

use co_core::{
    Blocker,
    Resolved,
    RouteName,
    Routed,
    StepTaken,
    daemon::Serves as _,
};
use co_page::{
    OneTask,
    steps::{
        TaskSteps,
        Walked,
    },
};

use crate::{
    Company,
    LEAD,
    MEMBERS,
    Outcome,
    TASKS,
};

pub(crate) fn sample() -> Outcome<Walked> {
    let company = Company::of(&MEMBERS)?;
    let task = &TASKS[4];
    company.open(task, 0)?;
    let routed = Routed {
        route: RouteName::Discovery,
        answers: [].into(),
        agree: Vec::new(),
        note: String::new(),
    };
    company.log(task.id, "2026-05-01T07:00:00+00:00", LEAD, routed.into())?;
    let asked = Blocker {
        id: "B1".into(),
        role: "team-lead".into(),
        what: "Which songs come first?".into(),
        to: "owner".into(),
        options: Vec::new(),
        recommend: String::new(),
        details: None,
    };
    company.log(task.id, "2026-05-02T09:00:00+00:00", LEAD, asked.into())?;
    let answered = Resolved {
        blocker: "B1".into(),
        decision: "The short ones.".into(),
    };
    company.log(task.id, "2026-05-02T11:00:00+00:00", LEAD, answered.into())?;
    let planning = StepTaken {
        step: "planning".into(),
        note: String::new(),
    };
    company.log(task.id, "2026-05-03T08:00:00+00:00", LEAD, planning.into())?;
    let route = TaskSteps {
        staff: company.staff(),
        questions: company.room(Vec::new())?,
        screens: company.screens(),
    };
    Ok(route.serve(OneTask {
        task: task.id.parse()?,
    })?)
}
