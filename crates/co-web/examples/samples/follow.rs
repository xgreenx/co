//! `page.follow`: the marks of a company in which nothing moved yet.

use std::time::Duration;

use co_core::daemon::Serves as _;
use co_page::follow::{
    Follow,
    Followed,
    Follows,
    Marks,
};

use crate::{
    Company,
    MEMBERS,
    Outcome,
};

pub(crate) fn sample() -> Outcome<Marks> {
    let company = Company::of(&MEMBERS)?;
    let route = Follows::of(
        company.room(Vec::new())?,
        "2026-05-04T08:00:00+00:00".parse()?,
    );
    let first = Follow {
        known: None,
        poll: Duration::ZERO,
    };
    match route.serve(first)? {
        Followed::Marks(marks) => Ok(marks),
        Followed::Unchanged => Err("the first ask got no marks".into()),
    }
}
