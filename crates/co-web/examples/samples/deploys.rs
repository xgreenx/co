//! `page.deploys`: a deployment that goes on, and the one before it, which failed.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    At,
    Conclusion,
    Deployed,
    RunRef,
    daemon::Serves as _,
};
use co_messages::underway::{
    Running,
    Step,
    StepStands,
    Underway,
    Usual,
};
use co_page::{
    OneTask,
    deploys::{
        Deploys,
        TaskDeploys,
    },
};

use crate::{
    Company,
    HEAD,
    MEMBERS,
    Outcome,
    TASKS,
};

/// A step that went on from `from` to `to`, both times of the day the sample runs on, and passed.
fn passed(name: &str, from: &str, to: &str) -> Outcome<Step> {
    Ok(Step {
        name: name.into(),
        stands: StepStands::Ended(Conclusion::Success),
        started: Some(today(from)?),
        ended: Some(today(to)?),
    })
}

fn today(time: &str) -> Outcome<At> {
    Ok(format!("2026-05-04T{time}+00:00").parse()?)
}

fn run(id: u64) -> Outcome<RunRef> {
    Ok(format!("https://github.com/acme/site/actions/runs/{id}").parse()?)
}

pub(crate) fn sample() -> Outcome<Deploys> {
    let company = Company::of(&MEMBERS)?;
    company.open(&TASKS[0], 0)?;
    let failed = Deployed {
        run: run(11)?,
        attempt: 1,
        name: "The site".into(),
        how: Conclusion::Failure,
        started: "2026-05-03T16:00:00+00:00".parse()?,
        ended: "2026-05-03T16:09:00+00:00".parse()?,
    };
    company.log(
        "T-0001",
        "2026-05-03T16:10:00+00:00",
        "co-watch",
        failed.into(),
    )?;
    let built = || -> Outcome<[Step; 2]> {
        Ok([
            passed("Build", "08:00:10", "08:06:40")?,
            passed("Try it", "08:07:00", "08:12:00")?,
        ])
    };
    let usual = || -> Outcome<Vec<Step>> {
        let mut steps = built()?.to_vec();
        steps.push(passed("Roll out", "08:14:00", "08:19:00")?);
        steps.push(passed("Look at it", "08:19:00", "08:21:00")?);
        Ok(steps)
    };
    let mut steps = built()?.to_vec();
    steps.push(Step {
        name: "Roll out".into(),
        stands: StepStands::Goes,
        started: Some(today("08:14:00")?),
        ended: None,
    });
    let underway = Underway::of(company.room(Vec::new())?);
    let running = Running {
        run: run(12)?,
        head: HEAD.parse()?,
        name: "The site".into(),
        started: today("08:00:00")?,
        starter: None,
        tasks: BTreeSet::from(["T-0001".to_owned()]),
        steps,
        usual: Usual::of(vec![usual()?, usual()?, usual()?]),
    };
    underway.replace("site push", vec![running]);
    let route = TaskDeploys {
        underway: Arc::new(underway),
        staff: company.staff(),
        screens: company.screens(),
    };
    Ok(route.serve(OneTask {
        task: "T-0001".parse()?,
    })?)
}
