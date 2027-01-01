//! The topic `merges`: merging by itself is on, two requests are on hold, one merged by itself and one didn't; and
//! `page.merge_titles`: what one of each is called.

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    PullRequestRef,
    Refusal,
    Repo,
    daemon::Serves as _,
};
use co_github::{
    Act,
    Before,
    MergeMethod,
    Seen,
};
use co_messages::messages::record::{
    Merged,
    PrHold,
    Record,
    SelfMergeEnded,
    SelfMergeStarted,
    Switch,
};
use co_page::merges::{
    ListedTitles,
    MergeTitles,
    Merges,
    MergesAlone,
    RequestMerges,
    Titles,
};
use co_shown::Line;

use crate::{
    Company,
    Counted,
    Hand,
    LEAD,
    MEMBERS,
    NOW,
    Outcome,
};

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
        approved: vec!["rev-1".into(), "lead-1".into()],
        before: Before {
            at,
            by: None,
            program: false,
            newest: None,
            approvals: Vec::new(),
            base: None,
            draft: false,
            pressed: false,
        },
    }))
}

/// GitHub shows of it at `at` what `seen` says.
fn ended(number: u64, at: &str, seen: Seen) -> Outcome<Record> {
    Ok(Record::SelfMergeEnded(SelfMergeEnded {
        pr: pull(number)?,
        at: at.parse()?,
        seen,
        again: false,
    }))
}

/// What GitHub calls the requests.
struct Named(BTreeMap<PullRequestRef, Line>);

impl Titles for Named {
    fn titles(
        &self,
        _: &[PullRequestRef],
    ) -> Result<BTreeMap<PullRequestRef, Line>, Refusal> {
        Ok(self.0.clone())
    }
}

pub(crate) fn sample() -> Outcome<Merges> {
    let company = Company::of(&MEMBERS)?;
    Ok(company.request_merges()?.serve(())?)
}

pub(crate) fn titles() -> Outcome<MergeTitles> {
    let company = Company::of(&MEMBERS)?;
    let merges = company.request_merges()?;
    let screen = merges.screens.screen()?;
    let named = |number, title: &str| -> Outcome<(PullRequestRef, Line)> {
        let pr = pull(number)?;
        let title = Line::of(title, &screen, std::slice::from_ref(&pr.repo))
            .map_err(|_| "the title is hidden")?;
        Ok((pr, title))
    };
    let titles = [
        named(28, "Show the opening hours")?,
        named(31, "Print the menu for summer")?,
    ]
    .into();
    let route = ListedTitles {
        merges: Arc::new(merges),
        titles: Arc::new(Named(titles)),
    };
    Ok(route.serve(())?)
}

impl Company {
    /// The route of the requests that merge by themselves.
    fn request_merges(&self) -> Outcome<RequestMerges> {
        let hold = |url: &str, by: &str, at: &str, reason: &str| -> Outcome<Record> {
            Ok(Record::PrHeld(PrHold {
                pr: url.parse()?,
                by: by.into(),
                at: at.parse()?,
                reason: reason.into(),
                finder: None,
            }))
        };
        Ok(RequestMerges {
            sizes: Arc::new(Counted),
            room: self.room(vec![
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
            staff: self.staff(),
            alone: Arc::new(Site),
            screens: self.screens(),
            clock: Arc::new(Hand::at(NOW)?),
        })
    }
}
