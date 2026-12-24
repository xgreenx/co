//! `page.merges`: who switched merging by itself last, and which holds stand.

use std::sync::Arc;

use co_core::company::OWNER_WORD;
use co_core::daemon::Serves as _;
use co_core::{PrState, PullRequestRef, Refusal, Repo, WATCHER};
use co_messages::messages::record::{PrHold, Record, SelfMergeOff, Switch};
use co_messages::queue::SelfMergeSwitch;
use co_page::link::PrLink;
use co_page::merges::{By, HeldRequest, Merges, MergesAlone, RequestMerges, Switched};

use crate::day::{HIDDEN, OPEN, Page, at, settled};

/// The settings' repositories; none for settings that do not read.
struct Alone(Option<&'static str>);

impl MergesAlone for Alone {
    fn repos(&self) -> Result<Vec<Repo>, Refusal> {
        let repo = self.0.ok_or_else(|| Refusal::new("the settings do not read"))?;
        Ok(vec![repo.parse().expect("a repository")])
    }
}

impl Page {
    /// What the route answers once the messages' log holds `records`.
    fn alone_says(&self, records: Vec<Record>, alone: Alone) -> Merges {
        let route = RequestMerges {
            room: self.room(records),
            staff: Arc::clone(&self.days.staff),
            alone: Arc::new(alone),
            screens: Arc::clone(&self.days.screens),
        };
        route.serve(()).expect("an answer")
    }
}

/// The hold of the request at `url` for `reason`, set at the second `second`.
fn hold(url: &str, second: u32, reason: &str) -> Record {
    Record::PrHeld(PrHold {
        pr: url.parse().expect("a link"),
        by: "local_nobody".into(),
        at: at(second),
        reason: reason.into(),
    })
}

/// The switch of `by` at the second `second`.
fn switch(by: &str, second: u32) -> Switch {
    Switch {
        by: by.into(),
        at: at(second),
    }
}

/// Breaks: answer the switch only while it is on, and nobody reads who ended it; or name a request that the page never
/// shows.
#[test]
fn the_last_switch_says_who_and_when_whichever_way_it_went() {
    let last = |records| Page::open().alone_says(records, Alone(Some("acme/shop"))).switched;
    let on = Record::SelfMergeOn(switch(OWNER_WORD, 10));
    let off = |url: &str| {
        Record::SelfMergeOff(SelfMergeOff {
            by: WATCHER.into(),
            at: at(20),
            pr: Some(url.parse().expect("a link")),
        })
    };
    let switched = |to, by, second| Some(Switched { to, by, at: at(second) });

    assert_eq!(last(Vec::new()), None);
    assert_eq!(last(vec![on.clone()]), switched(SelfMergeSwitch::On, By::Owner, 10));
    let shown = PrLink::from(OPEN.parse::<PullRequestRef>().expect("a link"));
    let ended = |pr| switched(SelfMergeSwitch::Off, By::Co(pr), 20);
    assert_eq!(last(vec![on.clone(), off(OPEN)]), ended(Some(shown)));
    assert_eq!(last(vec![on, off(HIDDEN)]), ended(None));
}

/// Break: take settings that do not read for ones that name none.
#[test]
fn the_repositories_are_the_settings_word_or_unknown() {
    let repos = |alone| Page::open().alone_says(Vec::new(), Alone(alone)).repos;
    let names = |repos: Vec<_>| repos.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(repos(Some("acme/shop")).map(names), Some(vec!["shop".to_owned()]));
    assert_eq!(repos(None), None);
}

/// Break: answer each hold of the log, and a request that merged long ago stays on hold.
#[test]
fn a_hold_ends_with_its_request() {
    let holds = |page: Page| page.alone_says(vec![hold(OPEN, 10, "Wait.")], Alone(None)).holds.len();
    assert_eq!(holds(Page::open()), 1);

    let after = Page::open();
    after.log("T-0001", 20, "local_manager", settled(OPEN, PrState::Merged));
    assert_eq!(holds(after), 0);
}

/// Breaks: name a request that the page never shows; or drop it from the count.
#[test]
fn a_hold_names_its_request_unless_the_page_never_shows_it() {
    let page = Page::open();
    let records = vec![
        hold(HIDDEN, 10, "The price is wrong."),
        hold(OPEN, 30, "The menu\u{202e} is missing."),
    ];
    let Merges { holds, hidden, .. } = page.alone_says(records, Alone(None));
    let [HeldRequest { pr, by, since, reason }] = &holds[..] else {
        panic!("one is shown: {holds:?}");
    };
    let shown = PrLink::from(OPEN.parse::<PullRequestRef>().expect("a link"));
    assert_eq!((pr, by, *since), (&shown, &None, at(30)));
    let reason = reason.as_ref().map(ToString::to_string);
    assert_eq!(reason.as_deref(), Some("The menu is missing."));
    assert_eq!(hidden, 1);
}
