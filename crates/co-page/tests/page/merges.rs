//! The topic `merges` of `page.stream`: who switched merging by itself last, and which holds stand; and
//! `page.merge_titles`: what the listed requests are called.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    WATCHER,
    company::OWNER_WORD,
    daemon::Serves as _,
};
use co_fixtures::{
    github::nothing_before,
    tasks::{
        AT,
        HEAD,
        Stopped,
    },
};
use co_github::{
    Act,
    MergeMethod,
    Seen,
    Size,
};
use co_messages::{
    messages::record::{
        Merged,
        PrHold,
        Record,
        SelfMergeEnded,
        SelfMergeOff,
        SelfMergeStarted,
        Switch,
    },
    queue::SelfMergeSwitch,
};
use co_page::{
    link::PrLink,
    merges::{
        By,
        Ended,
        HeldRequest,
        ListedTitles,
        MergeTitles,
        MergedRequest,
        Merges,
        MergesAlone,
        RequestMerges,
        RequestTitle,
        Switched,
        Titles,
    },
};
use co_shown::Line;

use crate::day::{
    HIDDEN,
    OPEN,
    Page,
    at,
    settled,
};

/// The settings' repositories; none for settings that do not read.
struct Alone(Option<&'static str>);

impl MergesAlone for Alone {
    fn repos(&self) -> Result<Vec<Repo>, Refusal> {
        let repo = self
            .0
            .ok_or_else(|| Refusal::new("the settings do not read"))?;
        Ok(vec![repo.parse().expect("a repository")])
    }
}

impl Page {
    /// The route once the messages' log holds `records`.
    fn lists_alone(&self, records: Vec<Record>, alone: Alone) -> RequestMerges {
        RequestMerges {
            room: self.room(records),
            staff: Arc::clone(&self.days.staff),
            alone: Arc::new(alone),
            screens: Arc::clone(&self.days.screens),
            clock: Arc::new(Stopped),
            sizes: self.sizes.clone(),
        }
    }

    /// What the route answers once the messages' log holds `records`.
    fn alone_says(&self, records: Vec<Record>, alone: Alone) -> Merges {
        self.lists_alone(records, alone)
            .serve(())
            .expect("an answer")
    }
}

/// GitHub's title of one request, and which requests it was asked about.
struct Called {
    title: (PullRequestRef, Line),
    asked: Mutex<Vec<PullRequestRef>>,
}

impl Titles for Called {
    fn titles(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<BTreeMap<PullRequestRef, Line>, Refusal> {
        self.asked
            .lock()
            .expect("an unpoisoned list")
            .extend_from_slice(prs);
        Ok([self.title.clone()].into())
    }
}

/// The hold of the request at `url` for `reason`, set at the second `second`.
fn hold(url: &str, second: u32, reason: &str) -> Record {
    Record::PrHeld(PrHold {
        pr: url.parse().expect("a link"),
        by: "local_nobody".into(),
        at: at(second),
        reason: reason.into(),
        finder: None,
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
    let last = |records| {
        Page::open()
            .alone_says(records, Alone(Some("acme/shop")))
            .switched
    };
    let on = Record::SelfMergeOn(switch(OWNER_WORD, 10));
    let off = |url: &str| {
        Record::SelfMergeOff(SelfMergeOff {
            by: WATCHER.into(),
            at: at(20),
            pr: Some(url.parse().expect("a link")),
        })
    };
    let switched = |to, by, second| {
        Some(Switched {
            to,
            by,
            at: at(second),
        })
    };

    assert_eq!(last(Vec::new()), None);
    assert_eq!(
        last(vec![on.clone()]),
        switched(SelfMergeSwitch::On, By::Owner, 10)
    );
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
    assert_eq!(
        repos(Some("acme/shop")).map(names),
        Some(vec!["shop".to_owned()])
    );
    assert_eq!(repos(None), None);
}

/// Break: answer each hold of the log, and a request that merged long ago stays on hold.
#[test]
fn a_hold_ends_with_its_request() {
    let holds = |page: Page| {
        page.alone_says(vec![hold(OPEN, 10, "Wait.")], Alone(None))
            .holds
            .len()
    };
    assert_eq!(holds(Page::open()), 1);

    let after = Page::open();
    after.log(
        "T-0001",
        20,
        "local_manager",
        settled(OPEN, PrState::Merged),
    );
    assert_eq!(holds(after), 0);
}

/// Breaks: leave the size out of a hold or of a merge; or show the size of an earlier head.
#[test]
fn each_listed_request_has_the_size_github_last_told() {
    let page = Page::open();
    let merged = "https://github.com/acme/shop/pull/12";
    let mut records = vec![hold(OPEN, 10, "Wait.")];
    records.extend(alone(
        merged,
        AT,
        Seen::Done {
            link: None,
            by: None,
        },
    ));
    let route = page.lists_alone(records, Alone(None));
    let sizes = || {
        let Merges { holds, merged, .. } = route.serve(()).expect("an answer");
        (holds[0].pr.size, merged[0].pr.size)
    };
    assert_eq!(sizes(), (None, None));
    let size = |files| Size {
        files,
        added: 523,
        removed: 160,
    };
    page.sizes.tells(OPEN, size(4));
    page.sizes.tells(merged, size(5));
    assert_eq!(sizes(), (Some(size(4)), Some(size(5))));
    page.sizes.tells(OPEN, size(6));
    assert_eq!(sizes(), (Some(size(6)), Some(size(5))));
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
    let [
        HeldRequest {
            pr,
            by,
            since,
            reason,
        },
    ] = &holds[..]
    else {
        panic!("one is shown: {holds:?}");
    };
    let shown = PrLink::from(OPEN.parse::<PullRequestRef>().expect("a link"));
    assert_eq!((&pr.pr, by, *since), (&shown, &None, at(30)));
    let reason = reason.as_ref().map(ToString::to_string);
    assert_eq!(reason.as_deref(), Some("The menu is missing."));
    assert_eq!(hidden, 1);
}

/// The merge that the daemon starts of the request at `url` at `moment`, and its end as `seen`.
fn alone(url: &str, moment: &str, seen: Seen) -> [Record; 2] {
    let pr: PullRequestRef = url.parse().expect("a link");
    let at = moment.parse().expect("a moment");
    let start = SelfMergeStarted {
        line: "M-0001".parse().expect("a message"),
        at,
        act: Act::Merge {
            pr: pr.clone(),
            head: HEAD.parse().expect("a commit"),
            base: "main".to_owned(),
            how: MergeMethod::Squash,
            approves: false,
        },
        approved: vec!["ann".to_owned()],
        before: nothing_before(at),
    };
    [
        Record::SelfMergeStarted(start),
        Record::SelfMergeEnded(SelfMergeEnded {
            pr,
            at,
            seen,
            again: false,
        }),
    ]
}

/// Breaks: list the merges of every day; the oldest first; name a request that the page never shows, or drop it from the
/// count; or take a merge that GitHub refused for one that is done.
#[test]
fn what_merged_by_itself_lately_says_how_it_ended() {
    let commit = "c".repeat(40);
    let done = || Seen::Done {
        link: None,
        by: Some("a-merger".to_owned()),
    };
    let refused = Seen::NotDone {
        why: "GitHub refused it".to_owned(),
    };
    let merged = Record::Merged(Merged {
        pr: OPEN.parse().expect("a link"),
        at: AT.parse().expect("a moment"),
        head: HEAD.to_owned(),
        commit: commit.clone(),
    });
    let mut records = Vec::new();
    records.extend(alone(OPEN, "2026-12-09T23:59:59+00:00", done()));
    records.extend(alone(OPEN, "2026-12-10T00:00:00+00:00", refused));
    records.extend(alone(HIDDEN, "2026-12-16T10:00:00+00:00", done()));
    records.extend(alone(OPEN, AT, done()));
    records.push(merged);
    let answer = Page::open().alone_says(records, Alone(None));
    let [last, first] = &answer.merged[..] else {
        panic!("two are shown: {:?}", answer.merged);
    };
    assert_eq!(answer.merged_hidden, 1);
    let MergedRequest {
        at,
        end,
        commit: made,
        approved,
        ..
    } = last;
    assert_eq!(*at, AT.parse().expect("a moment"));
    assert!(
        matches!(end, Ended::Merged(Some(by)) if by.to_string() == "a-merger"),
        "{end:?}"
    );
    assert_eq!(made.as_ref().map(ToString::to_string), Some(commit));
    assert_eq!(
        approved.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["ann"]
    );
    assert!(
        matches!(&first.end, Ended::NotMerged(Some(why)) if why.to_string() == "GitHub refused it"),
        "{first:?}"
    );
    assert_eq!(first.commit, None);
}

/// Breaks: list every merge of a busy week; or leave out an old one that did not merge.
#[test]
fn a_long_list_keeps_each_that_did_not_merge() {
    let refused = Seen::NotDone {
        why: "GitHub refused it".to_owned(),
    };
    let done = || Seen::Done {
        link: None,
        by: None,
    };
    let mut records = Vec::from(alone(OPEN, "2026-12-11T10:00:00+00:00", refused));
    records.extend((0..23).flat_map(|_| alone(OPEN, AT, done())));
    let answer = Page::open().alone_says(records, Alone(None));
    assert_eq!((answer.merged.len(), answer.merged_more), (21, 3));
    let last = answer.merged.last().expect("a merge");
    assert!(matches!(last.end, Ended::NotMerged(_)), "{last:?}");
}

/// Break: say that nobody can tell of a merge whose commit came later.
#[test]
fn a_merge_whose_commit_came_late_is_merged() {
    let untold = Seen::Unknown {
        why: "GitHub did not answer".to_owned(),
        until: None,
    };
    let mut records = Vec::from(alone(OPEN, AT, untold));
    let end = |records: &[Record]| {
        Page::open()
            .alone_says(records.to_vec(), Alone(None))
            .merged[0]
            .end
            .clone()
    };
    assert!(matches!(end(&records), Ended::Untold(Some(_))));
    records.push(Record::Merged(Merged {
        pr: OPEN.parse().expect("a link"),
        at: AT.parse().expect("a moment"),
        head: HEAD.to_owned(),
        commit: "c".repeat(40),
    }));
    assert_eq!(end(&records), Ended::Merged(None));
}

/// Breaks: ask for the title of a request that the page never shows; ask twice for one that two members hold; or leave
/// out those that merged.
#[test]
fn titles_are_asked_for_the_listed_requests_alone() {
    let page = Page::open();
    let [held, merged] =
        [40, 41].map(|number| format!("https://github.com/acme/shop/pull/{number}"));
    let link = |url: &str| url.parse::<PullRequestRef>().expect("a link");
    let second = PrHold {
        pr: link(&held),
        by: "local_somebody".into(),
        at: at(20),
        reason: "Wait too.".into(),
        finder: None,
    };
    let mut records = vec![
        hold(&held, 10, "Wait."),
        Record::PrHeld(second),
        hold(HIDDEN, 30, "Wait."),
    ];
    records.extend(alone(
        &merged,
        AT,
        Seen::Done {
            link: None,
            by: None,
        },
    ));
    records.extend(alone(
        HIDDEN,
        AT,
        Seen::Done {
            link: None,
            by: None,
        },
    ));
    let screen = page.days.screens.screen().expect("the judge");
    let title = Line::of("Show this year's prices", &screen, &[]).expect("a line");
    let called = Arc::new(Called {
        title: (link(&held), title.clone()),
        asked: Mutex::default(),
    });
    let route = ListedTitles {
        merges: Arc::new(page.lists_alone(records, Alone(None))),
        titles: called.clone(),
    };
    let pr = PrLink::from(link(&held));
    let titles = vec![RequestTitle { pr, title }];
    assert_eq!(route.serve(()).expect("an answer"), MergeTitles { titles });
    let asked = called.asked.lock().expect("an unpoisoned list");
    assert_eq!(*asked, [link(&held), link(&merged)]);
}
