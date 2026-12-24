//! `page.merges`: merging by itself is on, two requests are on hold, one merged by itself and one didn't.

use std::sync::Arc;

use co_core::daemon::Serves as _;
use co_core::{PullRequestRef, Refusal, Repo};
use co_github::{Act, Before, MergeMethod, Seen};
use co_messages::messages::record::{Merged, PrHold, Record, SelfMergeEnded, SelfMergeStarted, Switch};
use co_page::merges::{Merges, MergesAlone, RequestMerges};

use crate::{Company, Hand, LEAD, MEMBERS, NOW, Outcome};

/// The settings' one repository.
struct Site;

impl MergesAlone for Site {
    fn repos(&self) -> Result<Vec<Repo>, Refusal> {
        let site = "acme/site".parse::<Repo>();
        Ok(vec![site.map_err(|e| Refusal::new(e.to_string()))?])
    }
}

/// The head of each request that merges by itself.
const HEAD: &str = "3333333333333333333333333333333333333333";

fn pull(number: u64) -> Outcome<PullRequestRef> {
    Ok(format!("https://github.com/acme/site/pull/{number}").parse()?)
}

/// The daemon starts the merge of the request `number` at `at`.
fn started(number: u64, at: &str) -> Outcome<Record> {
    let at = at.parse()?;
    Ok(Record::SelfMergeStarted(SelfMergeStarted {
        line: "M-0001".parse()?,
        at,
        act: Act::Merge {
            pr: pull(number)?,
            head: HEAD.parse()?,
            base: "main".into(),
            how: MergeMethod::Squash,
            approves: false,
        },
        approved: vec!["developer rev-1".into(), "team-lead lead-1".into()],
        before: Before {
            at,
            by: None,
            program: false,
            newest: None,
            approvals: Vec::new(),
            base: None,
            draft: false,
        },
    }))
}

/// GitHub shows of it at `at` what `seen` says.
fn ended(number: u64, at: &str, seen: Seen) -> Outcome<Record> {
    Ok(Record::SelfMergeEnded(SelfMergeEnded {
        pr: pull(number)?,
        at: at.parse()?,
        seen,
    }))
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
            started(28, "2026-05-04T08:50:00+00:00")?,
            ended(
                28,
                "2026-05-04T08:50:20+00:00",
                Seen::Done {
                    link: None,
                    by: Some("acme-merger".into()),
                },
            )?,
            Record::Merged(Merged {
                pr: pull(28)?,
                at: "2026-05-04T08:51:00+00:00".parse()?,
                head: HEAD.into(),
                commit: "5".repeat(40),
            }),
            started(29, "2026-05-04T09:30:00+00:00")?,
            ended(
                29,
                "2026-05-04T09:30:20+00:00",
                Seen::NotDone {
                    why: "GitHub asks for one more approval".into(),
                },
            )?,
        ])?,
        staff: company.staff(),
        alone: Arc::new(Site),
        screens: company.screens(),
        clock: Arc::new(Hand::at(NOW)?),
    };
    Ok(route.serve(())?)
}
