//! `page.day`: what happened in one morning.

use co_core::{
    Blocker,
    Created,
    Moved,
    Orbit,
    PrLinked,
    PrSettled,
    PrState,
    TakeSaid,
    Taken,
    daemon::Serves as _,
};
use co_fixtures::tasks::pull;
use co_page::day::{
    Ask,
    Day,
    Days,
};

use crate::{
    Company,
    LEAD,
    MEMBERS,
    Outcome,
};

/// A session the staff no longer knows.
const GONE: &str = "local_gone";
const DEV: &str = "local_dev";
const PULL: &str = "https://github.com/acme/shop/pull/7";

/// The morning of a company of four tasks. The title of its third holds a mail address, which the page never shows.
pub(crate) fn sample() -> Outcome<Day> {
    let company = Company::of(&MEMBERS)?;
    let created = |title: &str| Created {
        title: title.into(),
        repos: vec!["acme/shop".into()],
        differs: None,
    };
    for (task, title) in [
        ("T-0001", "Garden shop"),
        ("T-0003", "Recipe book for cook@example.com"),
        ("T-0009", "Town map"),
    ] {
        company.log(
            task,
            "2026-05-01T07:00:00+00:00",
            LEAD,
            created(title).into(),
        )?;
    }
    let link = PrLinked {
        url: pull(PULL).into(),
        author: String::new(),
    };
    let merged = PrSettled {
        url: pull(PULL).into(),
        state: PrState::Merged,
    };
    let next = Moved {
        to: Orbit::Next,
        word: None,
    };
    let question = Blocker {
        id: "B1".into(),
        role: "developer".into(),
        what: "Which recipe comes first?".into(),
        to: "owner".into(),
        options: Vec::new(),
        recommend: String::new(),
        details: None,
    };
    let map = Taken {
        role: "developer".into(),
        member: DEV.into(),
        name: "dev-1".into(),
        row: "Map".into(),
        repos: Vec::new(),
        word: None,
        goes_on: false,
        leaves: None,
        said: TakeSaid::default(),
    };
    for (task, minute, session, body) in [
        ("T-0001", "00", DEV, link.into()),
        ("T-0002", "10", DEV, created("Bus times").into()),
        ("T-0002", "15", GONE, next.into()),
        ("T-0001", "20", DEV, merged.into()),
        ("T-0003", "30", DEV, question.into()),
        ("T-0009", "40", DEV, map.into()),
    ] {
        company.log(
            task,
            &format!("2026-05-04T07:{minute}:00+00:00"),
            session,
            body,
        )?;
    }
    let route = Days {
        staff: company.staff(),
        screens: company.screens(),
    };
    Ok(route.serve(Ask {
        task: None,
        since: Some("2026-05-04T07:00:00+00:00".parse()?),
    })?)
}
