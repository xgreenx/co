//! `page.decisions`: what the owner decided, once for good and once until he said otherwise.

use co_core::daemon::Serves as _;
use co_ledger::decisions::{
    Draft,
    Ends,
    Level,
    Reach,
};
use co_page::decisions::{
    Ask,
    Decisions,
    EveryDecision,
};

use crate::{
    Company,
    MEMBERS,
    Outcome,
    TASKS,
};

pub(crate) fn sample() -> Outcome<Decisions> {
    let company = Company::of(&MEMBERS)?;
    company.open(&TASKS[0], 0)?;
    let said = |day: &str, words: &str| -> Outcome<Draft> {
        let level = Level::Task {
            task: "T-0001".parse()?,
            rows: Vec::new(),
        };
        Ok(Draft {
            said: day.parse()?,
            words: words.into(),
            settles: String::new(),
            task: None,
            source: "chat:1".parse()?,
            supersedes: None,
            owes_word: false,
            reach: Some(Reach::of(level, Ends::Task)?),
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        })
    };
    company.record(Draft {
        settles: "The search stays as it is.".into(),
        ..said("2026-05-02", "Leave the search as it is.")?
    })?;
    company.record(Draft {
        settles: "The search stays as it is until the summer.".into(),
        task: Some("T-0001".into()),
        supersedes: Some("P-0001".parse()?),
        ..said("2026-05-04", "Leave the search as it is until the summer.")?
    })?;
    let route = EveryDecision {
        ledger: company.ledger(),
        staff: company.staff(),
        screens: company.screens(),
        build: company.build(),
    };
    Ok(route.serve(Ask::default())?)
}
