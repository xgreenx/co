//! Approvals that a dead run left: where they are looked for, and who hears of what.

use std::{
    mem,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Doer,
    MANAGER,
    PrLinked,
    PrSettled,
    PrState,
    PullRequestRef,
    Sha,
};
use co_fixtures::tasks::session;
use co_github::{
    Act,
    ActError,
    Acting,
    Before,
    HeldBack,
    Seen,
};
use co_messages::messages::record::Wake;
use co_watch::{
    duty::{
        Duty,
        Tell,
    },
    leftapprovals::LeftApprovalsDuty,
};

use crate::duties::Desk;

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const LEFT: &str = "https://github.com/acme/site/pull/12";
const UNREAD: &str = "https://github.com/acme/site/pull/13";
const MERGED: &str = "https://github.com/acme/site/pull/14";
const ELSEWHERE: &str = "https://github.com/acme/other/pull/15";
const NOW: &str = "2026-12-08T12:00:00Z";

/// GitHub: one approval is left on [`LEFT`], and [`UNREAD`] gives no answer.
#[derive(Clone, Default)]
struct Left {
    looked: Arc<Mutex<Vec<String>>>,
    taken: Arc<Mutex<bool>>,
}

impl Acting for Left {
    fn before(&self, _: &Act, _: &Doer, _: bool) -> Result<Before, ActError> {
        Err(ActError::NoStart)
    }

    fn start(&self, act: &Act, _: &Doer, _: &Before) -> Seen {
        panic!("{act:?} was started")
    }

    fn seen(&self, act: &Act, _: &Before, _: Option<&str>) -> Seen {
        panic!("{act:?} was read")
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }

    fn take_back_left(&self, pr: &PullRequestRef) -> Result<Vec<Sha>, ActError> {
        let url = pr.to_string();
        self.looked.lock().expect("the looks").push(url.clone());
        match &*url {
            UNREAD => Err(ActError::Stands("no answer".to_owned())),
            _ if mem::replace(&mut *self.taken.lock().expect("the approval"), true) => {
                Ok(Vec::new())
            }
            _ => Ok(vec![HEAD.parse().expect("a commit")]),
        }
    }
}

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
    let github = Left::default();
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
    let mut looked = github.looked.lock().expect("the looks").clone();
    looked.sort();
    assert_eq!(looked, [LEFT, UNREAD]);
    let failed: Vec<bool> = duty
        .tried()
        .iter()
        .map(|one| one.failed.is_some())
        .collect();
    assert_eq!(failed, [false, true], "{:?}", duty.tried());

    assert_eq!(duty.pass(&mut (), now).expect("a pass"), []);
}
