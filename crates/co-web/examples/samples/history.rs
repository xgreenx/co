//! `page.history`: what was done in a task.

use co_core::{
    PrLinked,
    PrSettled,
    PrState,
    daemon::Serves as _,
    details::Details,
};
use co_fixtures::tasks::pull;
use co_messages::messages::record::{
    Awaited,
    AwaitedDone,
    Ending,
    Record,
};
use co_page::{
    history::{
        Ask,
        Done,
        TaskHistory,
    },
    place::PartOf,
};

use crate::{
    Company,
    MEMBERS,
    Outcome,
    TASKS,
};

/// A pull request that merged, an item the owner approved and two decisions, one of which names a task the page never
/// shows.
pub(crate) fn sample() -> Outcome<PartOf<Done>> {
    let company = Company::of(&MEMBERS)?;
    company.set("page.toml", "unnamed = [\"T-0008\"]\n")?;
    company.open(&TASKS[0], 0)?;
    company.decide("2026-05-02", "The shop opens as in T-0008.")?;
    company.decide("2026-05-04", "Seeds are sold by weight.")?;
    let url = "https://github.com/acme/site/pull/12";
    let link = PrLinked {
        url: pull(url).into(),
        author: String::new(),
    };
    company.log(
        "T-0001",
        "2026-05-03T09:00:00+00:00",
        "local_dev",
        link.into(),
    )?;
    let merged = PrSettled {
        url: pull(url).into(),
        state: PrState::Merged,
    };
    company.log(
        "T-0001",
        "2026-05-04T07:40:00+00:00",
        "local_dev",
        merged.into(),
    )?;
    let asked = Awaited {
        n: 4,
        by: "local_lead".into(),
        at: "2026-05-04T07:00:00+00:00".parse()?,
        what: "Put the new basket on the site?".into(),
        recommend: "yes".parse()?,
        link: None,
        run: None,
        details: Some(Details {
            task: Some("T-0001".parse()?),
            step: "The basket is built.".into(),
            why: "Customers wait for it.".into(),
            act: vec!["Say yes or no.".into()],
            because: "It is tried.".into(),
            choices: vec!["yes: it goes on the site".parse()?, "no: it waits".parse()?],
            takes: "one answer".into(),
            by: None,
            undo: "Take it off again.".into(),
            holds: Vec::new(),
            his: None,
        }),
        button: None,
    };
    let approved = AwaitedDone {
        n: 4,
        at: "2026-05-04T07:30:00+00:00".parse()?,
        ending: Ending::Approved("ada".into()),
    };
    let route = TaskHistory {
        ledger: company.ledger(),
        room: company.room(vec![asked.into(), Record::AwaitedDone(approved)])?,
        staff: company.staff(),
        screens: company.screens(),
        build: company.build(),
    };
    Ok(route.serve(Ask {
        task: "T-0001".parse()?,
        before: None,
    })?)
}
