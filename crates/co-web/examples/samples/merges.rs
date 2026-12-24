//! `page.merges`: merging by itself is on, and two requests are on hold.

use std::sync::Arc;

use co_core::daemon::Serves as _;
use co_core::{Refusal, Repo};
use co_messages::messages::record::{PrHold, Record, Switch};
use co_page::merges::{Merges, MergesAlone, RequestMerges};

use crate::{Company, LEAD, MEMBERS, Outcome};

/// The settings' one repository.
struct Site;

impl MergesAlone for Site {
    fn repos(&self) -> Result<Vec<Repo>, Refusal> {
        let site = "acme/site".parse::<Repo>();
        Ok(vec![site.map_err(|e| Refusal::new(e.to_string()))?])
    }
}

pub fn sample() -> Outcome<Merges> {
    let company = Company::of(&MEMBERS)?;
    let hold = |url: &str, by: &str, at: &str, reason: &str| -> Outcome<Record> {
        Ok(Record::PrHeld(PrHold {
            pr: url.parse()?,
            by: by.into(),
            at: at.parse()?,
            reason: reason.into(),
        }))
    };
    let route = RequestMerges {
        room: company.room(vec![
            Record::SelfMergeOn(Switch {
                by: LEAD.into(),
                at: "2026-05-04T08:40:00+00:00".parse()?,
            }),
            hold(
                "https://github.com/acme/site/pull/31",
                "local_dev",
                "2026-05-04T09:12:00+00:00",
                "The menu shows last year's prices.",
            )?,
            hold(
                "https://github.com/acme/site/pull/34",
                "local_rev",
                "2026-05-04T09:41:00+00:00",
                "It waits for https://github.com/acme/site/pull/33.",
            )?,
        ])?,
        staff: company.staff(),
        alone: Arc::new(Site),
        screens: company.screens(),
    };
    Ok(route.serve(())?)
}
