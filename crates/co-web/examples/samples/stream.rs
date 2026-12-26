//! `page.stream`: the first answer, for what the samples of its topics' routes tell.

use std::sync::Arc;
use std::time::Duration;

use co_core::daemon::Serves as _;
use co_page::mail::MailRoute;
use co_page::members::{Crew, MembersRoute};
use co_page::merges::MergesRoute;
use co_page::runs::RunsRoute;
use co_page::stream::{Changes, OpenWork, Stream, Streams, Topic};
use co_page::table::TableRoute;
use co_page::tasks::{Standing, TasksRoute};

use crate::{Company, MEMBERS, Outcome, Told, merges, runs, table, talk};

pub(crate) fn sample(crew: Crew, open: Standing) -> Outcome<Changes> {
    let company = Company::of(&MEMBERS)?;
    let work = OpenWork {
        table: Arc::new(Told::<TableRoute>(table::sample()?)),
        open: Arc::new(Told::<TasksRoute>(open)),
    };
    let staff = Arc::new(Told::<MembersRoute>(crew));
    let route = Streams::of(
        vec![
            Arc::new(work),
            staff,
            Arc::new(Told::<RunsRoute>(runs::sample()?)),
            Arc::new(Told::<MergesRoute>(merges::sample()?)),
            Arc::new(Told::<MailRoute>(talk::mail()?)),
        ],
        company.room(Vec::new())?,
        "2026-05-04T08:00:00+00:00".parse()?,
    );
    let first = Stream {
        known: None,
        topics: [Topic::Table, Topic::Staff, Topic::Runs, Topic::Merges, Topic::Mail].into(),
        poll: Duration::ZERO,
    };
    Ok(route.serve(first)?)
}
