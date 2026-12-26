//! `page.stream`: the first answer for the tasks of `page.table` and the staff of `page.members`.

use std::sync::Arc;
use std::time::Duration;

use co_core::daemon::Serves as _;
use co_page::members::{Crew, MembersRoute};
use co_page::stream::{Changes, Stream, Streams, Topic};
use co_page::table::TableRoute;

use crate::{Company, MEMBERS, Outcome, Told, table};

pub(crate) fn sample(crew: Crew) -> Outcome<Changes> {
    let company = Company::of(&MEMBERS)?;
    let table = Arc::new(Told::<TableRoute>(table::sample()?));
    let staff = Arc::new(Told::<MembersRoute>(crew));
    let route = Streams::of(
        vec![table, staff],
        company.room(Vec::new())?,
        "2026-05-04T08:00:00+00:00".parse()?,
    );
    let first = Stream {
        known: None,
        topics: [Topic::Table, Topic::Staff].into(),
        poll: Duration::ZERO,
    };
    Ok(route.serve(first)?)
}
