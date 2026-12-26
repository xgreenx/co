//! `page.stream`: the first answer for the tasks of `page.table`.

use std::sync::Arc;
use std::time::Duration;

use co_core::daemon::Serves as _;
use co_page::stream::{Changes, Stream, Streams};
use co_page::table::TableRoute;

use crate::{Company, MEMBERS, Outcome, Told, table};

pub(crate) fn sample() -> Outcome<Changes> {
    let company = Company::of(&MEMBERS)?;
    let table = Arc::new(Told::<TableRoute>(table::sample()?));
    let route = Streams::of(table, company.room(Vec::new())?, "2026-05-04T08:00:00+00:00".parse()?);
    let first = Stream {
        known: None,
        poll: Duration::ZERO,
    };
    Ok(route.serve(first)?)
}
