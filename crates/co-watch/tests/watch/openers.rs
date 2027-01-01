//! The requests that rows review: whose opener is asked of GitHub, and what the log says of one from outside.

use std::{
    collections::BTreeMap,
    fs,
    sync::{
        Arc,
        atomic::Ordering,
    },
};

use co_core::{
    PrOutside,
    StaffLimits,
    WATCHER,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        head_by,
        opened,
    },
    settings::settings,
    tasks::{
        TaskFolder,
        pull,
        session,
    },
};
use co_github::{
    Head,
    PullRequest,
};
use co_store::{
    store::Store,
    task::{
        TaskFile,
        Tasks as _,
    },
};
use co_watch::{
    duty::Duty as _,
    openers::Openers,
};

const TASK: &str = "T-0001";
const THEIRS: &str = "https://github.com/ada/engine/pull/7";
const OURS: &str = "https://github.com/ada/engine/pull/8";
const UNREAD: &str = "https://github.com/ada/engine/pull/9";
/// The files cell of a row that reviews its own link.
const READS: &str = "review";

/// Breaks: record a request of our own, and the stop lets its review go on; take a row that changes files for a review;
/// ask again for an opener that is known; end the pass at a request that GitHub does not show; or ask for that one at
/// each pass, or never again.
#[test]
fn the_opener_of_a_reviewed_request_is_recorded_once_where_it_is_from_outside() {
    let tasks = TaskFolder::open();
    tasks.create("a tool", &session("local_lead"));
    let rows = [
        ("Unread", UNREAD, READS, "open"),
        ("Theirs", THEIRS, READS, "open"),
        ("Ours", OURS, READS, "open"),
        (
            "Builds",
            "https://github.com/ada/engine/pull/10",
            "ada/engine: src/a.rs",
            "open",
        ),
        (
            "Ended",
            "https://github.com/ada/engine/pull/11",
            READS,
            "done",
        ),
    ];
    let rows = rows.map(|(row, link, files, state)| {
        let files = files.replace(READS, &format!("review {link}"));
        format!("| {row}: the review of {link}, beside {OURS} | free (developer) | {files} | {state} |\n")
    });
    let text = format!(
        "| task | owner | files | state |\n|---|---|---|---|\n{}",
        rows.concat()
    );
    fs::write(
        tasks.root().join(TASK).join(TaskFile::Plan.to_string()),
        text,
    )
    .unwrap();
    let theirs = PullRequest {
        author: "grace".into(),
        bot: false,
        ..opened(pull(THEIRS), "a")
    };
    let github = Arc::new(FakeGitHub {
        prs: BTreeMap::from([
            (THEIRS.to_owned(), theirs),
            (OURS.to_owned(), opened(pull(OURS), "b")),
        ]),
        ..FakeGitHub::new()
    });
    let mut duty = Openers {
        store: Arc::new(Store::folder(tasks.root())),
        github: Arc::clone(&github),
        settings: settings(StaffLimits::default()),
        ours: Default::default(),
        hidden: Default::default(),
        strangers: Default::default(),
    };

    let passes = [
        ("2026-12-22T14:00:00Z", 3),
        ("2026-12-22T14:01:00Z", 3),
        ("2026-12-23T13:59:00Z", 3),
        ("2026-12-23T14:00:00Z", 4),
        ("2026-12-23T14:01:00Z", 4),
    ];
    for (now, asked) in passes {
        assert!(duty.pass(&mut (), now.parse().unwrap()).unwrap().is_empty());
        let task = Store::folder(tasks.root()).load(TASK).unwrap();
        let outside: Vec<_> = task
            .outside
            .iter()
            .map(|(pr, by)| (pr.to_string(), by.as_str()))
            .collect();
        assert_eq!(outside, [(THEIRS.to_owned(), "grace")]);
        assert!(
            task.events
                .iter()
                .skip(1)
                .all(|event| event.session == WATCHER)
        );
        assert_eq!(task.events.len(), 2);
        assert_eq!(github.pull_reads.load(Ordering::Relaxed), asked, "{now}");
    }
}

/// Breaks: leave the request of a coworker a stranger's; take a stranger's for a coworker's; ask of one again that is known; or
/// know none while GitHub does not give one of them.
#[test]
fn a_coworkers_request_is_known_from_a_strangers() {
    let tasks = TaskFolder::open();
    tasks.create("a tool", &session("local_lead"));
    for url in [THEIRS, UNREAD, OURS] {
        let opened = PrOutside {
            url: pull(url),
            author: "grace".to_owned(),
        };
        tasks
            .append(TASK, &session(WATCHER), opened.into(), None)
            .unwrap();
    }
    let stranger = Head {
        member: false,
        ..head_by("grace", "b")
    };
    let github = Arc::new(FakeGitHub {
        head_states: BTreeMap::from([
            (THEIRS.to_owned(), head_by("grace", "a")),
            (UNREAD.to_owned(), stranger),
        ]),
        ..FakeGitHub::new()
    });
    let mut duty = Openers {
        store: Arc::new(Store::folder(tasks.root())),
        github: Arc::clone(&github),
        settings: settings(StaffLimits::default()),
        ours: Default::default(),
        hidden: Default::default(),
        strangers: Default::default(),
    };
    for now in ["2026-12-22T14:00:00Z", "2026-12-22T14:01:00Z"] {
        duty.pass(&mut (), now.parse().unwrap()).unwrap();
        let task = Store::folder(tasks.root()).load(TASK).unwrap();
        assert!(task.is_coworkers(&pull(THEIRS)));
        assert!(!task.is_coworkers(&pull(UNREAD)));
        assert!(!task.is_coworkers(&pull(OURS)), "GitHub does not give it");
        assert_eq!(task.events.len(), 5, "{now}");
    }
}
