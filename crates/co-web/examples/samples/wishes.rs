//! `page.wishes`: what the owner wished for and how far each wish is.

use std::{
    fs,
    sync::Arc,
};

use co_core::daemon::Serves as _;
use co_page::wishes::{
    WishList,
    Wishes,
};

use crate::{
    Company,
    MEMBERS,
    Outcome,
    TASKS,
};

const LIST: &str = "\
# Wishes

## What you do on the page

| # | action | what happens | said | row | state |
|---|---|---|---|---|---|
| 1 | Close a day | The calendar shows it grey at once. | 2 May | https://github.com/acme/site/pull/12, https://github.com/acme/site/pull/14 | live |

## The shop

| # | wish | said | row | state |
|---|---|---|---|---|
| 1 | A calendar of the days without delivery | 1 May, 10:00 | T-0001 Calendar, Paper | planned |
| 2 | Stops by the sea | | T-0002 Stops, Ferry | in work |
| 3 | A second colour | | T-0001 Colour | with you |
| 4 | A paper catalogue | | | dropped: nobody asked for one |
| 5 | Gift cards | | | built: the till takes them from Monday on |
| 6 | A bell at the door | | | hangs since 2 May, 21:30, and rings |
";

/// The rows of the plans its wishes name.
const PLANS: [&str; 2] = [
    "| Calendar | dev-1 (took; was free (developer)) | open |\n| Paper | dev-1 | done |\n",
    "| Stops | dev-1 | done |\n| Ferry | dev-1 | dropped |\n",
];

/// An action and six wishes, one at each state.
pub(crate) fn sample() -> Outcome<Wishes> {
    let company = Company::of(&MEMBERS)?;
    company.set("page.toml", "unnamed = []\nwishes = \"T-0001/wishes.md\"\n")?;
    for (nth, (task, rows)) in TASKS.iter().zip(PLANS).enumerate() {
        company.open(task, nth)?;
        let plan = format!("| row | owner | state |\n|---|---|---|\n{rows}");
        fs::write(company.tasks().join(task.id).join("plan.md"), plan)?;
    }
    fs::write(company.tasks().join("T-0001/wishes.md"), LIST)?;
    let route = WishList {
        questions: company.room(Vec::new())?,
        build: company.build(),
        store: Arc::clone(company.store().reading()),
        staff: company.staff(),
        screens: company.screens(),
    };
    Ok(route.serve(())?)
}
