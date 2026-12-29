//! Approvals that a dead run left: where they are looked for, and who hears of what.

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    MANAGER,
    PrLinked,
    PrSettled,
    PrState,
    PullRequestRef,
    Whole as _,
};
use co_fixtures::tasks::session;
use co_messages::messages::record::Wake;
use co_watch::{
    duty::{
        Duty,
        Tell,
    },
    leftapprovals::LeftApprovalsDuty,
};

use crate::{
    appapprovals::Site,
    duties::Desk,
};

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const LEFT: &str = "https://github.com/acme/site/pull/12";
const UNREAD: &str = "https://github.com/acme/site/pull/13";
const MERGED: &str = "https://github.com/acme/site/pull/14";
const ELSEWHERE: &str = "https://github.com/acme/other/pull/15";
const NOW: &str = "2026-12-08T12:00:00Z";

impl Desk {
    /// The staffed task links `url`.
    fn links(&self, url: &str) {
        let linked = PrLinked {
            url: url
                .parse::<PullRequestRef>()
                .expect("a pull request")
                .into(),
            author: String::new(),
        };
        self.tasks
            .append("T-0001", &session("local_manager"), linked.into(), None)
            .expect("the link");
    }
}

/// Breaks, each in turn: look at every repository; look at a pull request that merged; stop at the first that GitHub
/// doesn't answer for; tell nobody.
#[test]
fn what_a_dead_run_left_is_taken_back_and_told_once() {
    let desk = Desk::new();
    for url in [UNREAD, LEFT, MERGED, ELSEWHERE] {
        desk.links(url);
    }
    let merged = PrSettled {
        url: MERGED
            .parse::<PullRequestRef>()
            .expect("a pull request")
            .into(),
        state: PrState::Merged,
    };
    desk.tasks
        .append("T-0001", &session("local_manager"), merged.into(), None)
        .expect("the merge");
    // One approval is left on [`LEFT`], and [`UNREAD`] gives no answer.
    let github = Site::leaving(BTreeMap::from([
        (LEFT.to_owned(), Some(vec![HEAD.parse().expect("a commit")])),
        (UNREAD.to_owned(), None),
    ]));
    let mut duty = LeftApprovalsDuty {
        acting: github.clone(),
        repos: vec!["acme/site".parse().expect("a repository")],
        store: Arc::clone(desk.store.reading()),
        tried: Vec::new(),
    };
    let now = NOW.parse().expect("a time");

    let told = duty.pass(&mut (), now).expect("a pass");
    let [
        Tell {
            address,
            text,
            notice: true,
            wake: Wake::Now,
            ..
        },
    ] = &told[..]
    else {
        panic!("{told:?}")
    };
    assert_eq!(address, MANAGER);
    assert!(text.contains(HEAD) && text.contains(LEFT), "{text}");
    let mut looked = github.asked.lock().whole().clone();
    looked.sort();
    assert_eq!(looked, [LEFT, UNREAD]);
    let failed: Vec<bool> = duty
        .tried()
        .iter()
        .map(|one| one.failed.is_some())
        .collect();
    assert_eq!(failed, [false, true], "{:?}", duty.tried());
    let keys: Vec<String> = duty.tried().iter().map(|one| one.key.to_string()).collect();
    assert_eq!(keys, [LEFT, UNREAD].map(|pr| format!("approval {pr}")));

    assert_eq!(duty.pass(&mut (), now).expect("a pass"), []);
}
