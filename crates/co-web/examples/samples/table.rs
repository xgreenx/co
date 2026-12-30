//! `page.table`: two tasks, one row at each of several stages.

use std::{
    collections::BTreeMap,
    fs,
    sync::Arc,
};

use co_core::{
    Decision,
    PullRequestRef,
    RowCancelled,
    daemon::Serves as _,
};
use co_ledger::{
    reviews::{
        NeededReview,
        ReviewStands,
        TellsReviews,
    },
    stages::{
        Stages,
        StagesRoute,
        Standing,
        StepsDone,
    },
};
use co_page::table::{
    Table,
    WorkTable,
};
use co_store::{
    OwnerWords,
    Stage,
};

use crate::{
    Company,
    MEMBERS,
    Outcome,
    TASKS,
    Told,
    talk,
};

const HEAD: &str = "| task | owner | after | points | what | why | gives | state |\n|---|---|---|---|---|---|---|---|\n";
/// The plan of the garden shop.
const SHOP: &str = "\
| Calendar **Days without delivery** | dev-1 (took; was free (developer)) | any | 5 | Customers see which days have no delivery and cannot choose them. | Three orders came for a holiday, and nobody could bring them. | No more calls about a delivery that never comes. | open |
| Basket **Seeds by weight** | dev-2, rev-1 | any | 3 | A customer types how many grams of a seed they want. | Until now they could only buy whole bags. | Small gardens buy too. | open |
| Receipt | dev-1 | any | 2 | | | | open |
| Search | free (developer) | any | | | | | open |
| Voucher **A voucher as a present** | free (developer) | any | 3 | Customers buy a voucher and give it to somebody. | Many asked for one before a birthday. | | dropped |
";
/// The plan of the bus times.
const BUSES: &str = "\
| Stops **The next three buses** | rev-1 | any | 8 | Each stop shows when the next three buses come. | People waited without knowing how long. | | open |
| Routes | dev-2 | any | 5 | | | | open |
| Delays | free (developer) | Routes | 3 | | | | open |
| Fares | dev-2 | any | 1 | | | | open |
";
/// The orders: a row of the garden shop stands first of all.
const ORDERS: &str = r#"{"v":1,"at":"2026-05-03T10:00:00+00:00","by":"local_lead","kind":"tasks","base":0,"keys":["T-0001","T-0002"]}
{"v":1,"at":"2026-05-03T10:00:00+00:00","by":"local_lead","kind":"subtasks","base":0,"of":"T-0002","keys":["T-0002/Stops","T-0002/Routes","T-0002/Delays"]}
{"v":1,"at":"2026-05-03T10:00:00+00:00","by":"local_lead","kind":"set","base":0,"keys":[{"key":"T-0001/Basket","ahead":[]}]}
"#;

/// A row's key, its stage, what comes next, when it moved, and its requests, a draft with a `?` behind it.
type Row = (
    &'static str,
    Stage,
    &'static str,
    Option<&'static str>,
    &'static [&'static str],
);

/// Every row but the last, of which nobody told.
const ROWS: [Row; 7] = [
    (
        "T-0001/Calendar",
        Stage::InReview,
        "waits for the approval of an architect",
        Some("2026-05-04T09:40:00+00:00"),
        &["https://github.com/acme/site/pull/12"],
    ),
    (
        "T-0001/Basket",
        Stage::Working,
        "is being written",
        Some("2026-05-04T09:10:00+00:00"),
        &[],
    ),
    (
        "T-0001/Receipt",
        Stage::Working,
        "is a draft that its member finishes",
        Some("2026-05-04T08:55:00+00:00"),
        &["https://github.com/acme/site/pull/14?"],
    ),
    (
        "T-0001/Search",
        Stage::NotStarted,
        "any free developer may begin it",
        None,
        &[],
    ),
    (
        "T-0002/Stops",
        Stage::ReadyToMerge,
        "is approved, is merged next",
        Some("2026-05-03T16:00:00+00:00"),
        &["https://github.com/acme/app/pull/3"],
    ),
    (
        "T-0002/Routes",
        Stage::Stopped,
        "Stopped by you. Before that it was being written",
        None,
        &[],
    ),
    (
        "T-0002/Delays",
        Stage::Waiting,
        "waits for `Routes`",
        None,
        &[],
    ),
];

/// The reviews of the request of the days without delivery: a developer reads, and no architect yet.
struct Called;

impl TellsReviews for Called {
    fn reviews(&self) -> BTreeMap<PullRequestRef, Vec<NeededReview>> {
        let pr = "https://github.com/acme/site/pull/12".parse();
        let at = |at: &str| at.parse().expect("a moment");
        let review = |role: &str, stands| NeededReview {
            group: vec![role.to_owned()],
            stands,
        };
        let read = ReviewStands::Read {
            by: MEMBERS[2].1.to_owned(),
            since: at("2026-05-04T09:41:00+00:00"),
        };
        let free = ReviewStands::Free {
            since: at("2026-05-04T09:40:00+00:00"),
        };
        let given = ReviewStands::Given {
            by: talk::MEMBERS[1].1.to_owned(),
            decision: Decision::Approve,
            at: at("2026-05-04T09:38:00+00:00"),
        };
        let reviews = vec![
            review("developer", read),
            review("architect", free),
            review("team-lead", given),
        ];
        [(pr.expect("a request"), reviews)].into()
    }
}

pub(crate) fn sample() -> Outcome<Table> {
    let members = [&talk::MEMBERS[..], &MEMBERS[1..]].concat();
    let company = Company::of(&members)?;
    let tasks = company.home.path().join("tasks");
    for (nth, plan) in [SHOP, BUSES].into_iter().enumerate() {
        company.open(&TASKS[nth], nth)?;
        fs::write(
            tasks.join(TASKS[nth].id).join("plan.md"),
            format!("{HEAD}{plan}"),
        )?;
    }
    fs::create_dir_all(tasks.join("order"))?;
    fs::write(tasks.join("order/events.jsonl"), ORDERS)?;
    let cancelled = RowCancelled {
        row: "Voucher".into(),
        state: Some("open".into()),
        word: "W-0009".parse()?,
    };
    company.log(
        "T-0001",
        "2026-05-04T09:30:00+00:00",
        "owner",
        cancelled.into(),
    )?;
    let mut stages = Stages {
        rows: [].into(),
        failed: Some("https://github.com/acme/app/pull/8 is not read yet".to_owned()),
        before: [].into(),
        at: Some("2026-05-04T09:41:00+00:00".parse()?),
    };
    for (key, stage, next, moved, links) in ROWS {
        let mut standing = Standing {
            writes: None,
            stage,
            steps: (stage == Stage::InReview).then_some(StepsDone { done: 3, all: 5 }),
            time: None,
            next: next.to_owned(),
            helps: Vec::new(),
            for_owner: (stage == Stage::Waiting).then(|| OwnerWords {
                says: "waits for".to_owned(),
                lists: true,
            }),
            late: None,
            merged: 0,
            requests: Vec::new(),
            drafts: Vec::new(),
            moved: moved.map(str::parse).transpose()?,
            waits_since: None,
        };
        for link in links {
            let pr = link.trim_end_matches('?').parse()?;
            if link.ends_with('?') {
                standing.drafts.push(link.trim_end_matches('?').parse()?);
            }
            standing.requests.push(pr);
        }
        stages.rows.insert(key.parse()?, standing);
    }
    let said = talk::Told::of(company)?;
    let days = said.desk.write_at(
        Some("Calendar"),
        "2026-05-04T09:00:00Z",
        "T-0001",
        "Which days are closed in May?",
    )?;
    let closed = "The 14th and the 25th.";
    said.desk.answer(
        talk::MEMBERS[0],
        (days.0, &days.1),
        "2026-05-04T09:05:00+00:00",
        closed,
    )?;
    let print = "Print the day on the bill too.";
    said.desk
        .write_at(Some("Calendar"), "2026-05-04T09:20:00Z", "T-0001", print)?;
    let route = WorkTable {
        talk: Arc::new(said.talk()),
        seen: Arc::clone(&said.seen),
        stages: Arc::new(Told::<StagesRoute>(stages)),
        reviews: Arc::new(Called),
    };
    Ok(route.serve(())?)
}
