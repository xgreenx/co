//! What the owner's page never shows over a store on disk: when the judge is made anew, when it refuses, and what the
//! manager is told of an entry the store holds nothing for.

use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Build,
    MANAGER,
    PrLinked,
    StaffLimits,
};
use co_fixtures::{
    settings::settings,
    tasks::{
        REPO,
        TaskFolder,
        pull,
        session,
    },
};
use co_messages::{
    members::KeptStaff,
    messages::room::{
        Part,
        Room,
    },
};
use co_shown::Screens;
use co_store::task::Task;
use co_watch::{
    duty::Duty,
    unnamed::{
        LostEntries,
        LostEntriesTold,
        StoreScreens,
    },
};
use jiff::Timestamp;

use crate::moves::room;

/// A company with a list, a staffed task whose developer linked pull request 9, and the judge over both.
struct Page {
    folder: TaskFolder,
    task: Task,
    list: PathBuf,
    screens: Arc<StoreScreens>,
    room: Arc<Room>,
}

impl Page {
    /// The page whose list holds `entry` of the task: nothing for the task itself.
    fn hiding(entry: &str) -> Page {
        let folder = TaskFolder::open();
        let task = folder.staffed();
        let build = folder.suite().root().join("page");
        fs::create_dir(&build).expect("the settings folder");
        let store = Arc::clone(folder.shared());
        let staff = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
        let room = room(&folder.suite().root().join("messages"));
        let page = Page {
            list: build.join("page.toml"),
            screens: Arc::new(StoreScreens::of(
                Build::at(build),
                settings(StaffLimits::default()),
                staff,
                Arc::clone(store.reading()),
                Arc::clone(&room),
            )),
            room,
            folder,
            task,
        };
        page.list(entry);
        page
    }

    fn list(&self, entry: &str) {
        let text = format!("unnamed = [\"{}{entry}\"]\n", self.task.id);
        fs::write(&self.list, text).expect("the list");
    }

    fn plan(&self, row: &str) {
        let text = format!(
            "| row | owner |\n|---|---|\n| **{row}. the page** | dry-developer |\n"
        );
        fs::write(self.folder.root().join(&self.task.id).join("plan.md"), text)
            .expect("the plan");
    }

    /// Whether a record of `texts` stays out.
    fn hides(&self, texts: &[&str]) -> bool {
        let screen = self.screens.screen().expect("a judge");
        screen.names(texts.iter().copied(), &[])
    }

    fn link(&self, url: &str) {
        let linked = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        self.folder
            .append(
                &self.task.id,
                &session("local_developer"),
                linked.into(),
                None,
            )
            .expect("the link");
    }
}

/// Break: keep the judge while the list alone is the same, and the pull request linked later shows.
#[test]
fn a_pull_request_a_listed_task_links_later_is_hidden_from_then_on() {
    let page = Page::hiding("");
    let first = page.screens.screen().expect("a judge");
    assert!(Arc::ptr_eq(
        &first,
        &page.screens.screen().expect("a judge")
    ));
    let later = format!("https://github.com/{REPO}/pull/77");
    assert!(!page.hides(&[&later]));

    page.link(&later);

    assert!(page.hides(&[&later]));
}

/// A page that read of the pull request before drops it then. Another list counts by its file alone. Break: count no
/// judge made anew, or every one.
#[test]
fn a_judge_over_the_same_list_that_hides_more_counts_once() {
    let page = Page::hiding("");
    let later = format!("https://github.com/{REPO}/pull/77");
    assert!(!page.hides(&[&later]));
    assert_eq!(
        page.room.moves(Part::Unnamed),
        0,
        "the first judge takes no other's place"
    );

    page.link(&later);
    assert!(page.hides(&[&later]));
    assert!(page.hides(&[&later]));
    assert_eq!(page.room.moves(Part::Unnamed), 1);

    page.list("/Page");
    page.hides(&[&later]);
    assert_eq!(
        page.room.moves(Part::Unnamed),
        1,
        "the file's change is counted by its follower"
    );
}

/// Break: judge by the list read at the start, or hand on why it does not read, which quotes the line.
#[test]
fn a_list_that_breaks_while_the_daemon_runs_refuses() {
    let page = Page::hiding("");
    assert!(page.hides(&[&page.task.id]));

    fs::write(&page.list, format!("unnamed = [\"{}\"", page.task.id)).expect("the list");
    let refused = page.screens.screen().expect_err("a refusal").to_string();
    assert!(!refused.contains(&page.task.id), "{refused}");

    fs::remove_file(&page.list).expect("the list goes");
    assert!(page.screens.screen().is_err());
}

/// Break: pass over the tasks whose log does not read, and their pull requests show.
#[test]
fn a_listed_task_whose_log_does_not_read_refuses() {
    let page = Page::hiding("");
    let log = page.folder.root().join(&page.task.id).join("events.jsonl");
    fs::write(log, "{\"v\": 1, \"kind\": 3}\n").expect("the log");
    let refused = page.screens.screen().expect_err("a refusal").to_string();
    assert!(!refused.contains(&page.task.id), "{refused}");
}

/// Break: hand on the store's own error, which holds the path of the log.
#[test]
fn a_listed_task_whose_log_does_not_open_refuses() {
    let page = Page::hiding("");
    let log = page.folder.root().join(&page.task.id).join("events.jsonl");
    fs::set_permissions(&log, Permissions::from_mode(0o000)).expect("nobody may read it");
    let refused = page.screens.screen().expect_err("a refusal").to_string();
    assert!(!refused.contains(&page.task.id), "{refused}");
}

/// Break: drop the check of the task that records a decision, and any task's entry hides it alone.
#[test]
fn a_decision_stands_in_the_task_that_records_it() {
    let page = Page::hiding("/P-0001");
    let ledger = page.folder.root().join("decisions/events.jsonl");
    fs::create_dir_all(ledger.parent().expect("a folder")).expect("the ledger's folder");
    let row = |task: &str| {
        format!(
            "{{\"v\": 1, \"kind\": \"added\", \"id\": \"P-0001\", \"at\": \"2026-12-20T10:00:00+00:00\", \"said\": \
             \"2026-12-20\", \"words\": \"w\", \"settles\": \"the cellar key\", \"task\": \"{task}\", \"source\": \
             \"chat:1\", \"supersedes\": \"\"}}\n"
        )
    };

    fs::write(&ledger, row(&page.task.id)).expect("the ledger");
    assert!(page.hides(&["as P-0001 says"]));
    assert!(!page.hides(&[&page.task.id]));

    fs::write(&ledger, row("")).expect("the ledger");
    assert!(page.hides(&["as P-0001 says"]));
    assert!(page.hides(&[&page.task.id]));
}

/// A list written after the duty started is heard of. Break: look for a judge with no list there.
#[test]
fn the_manager_hears_of_a_list_that_comes_later() {
    let page = Page::hiding("/D1");
    fs::remove_file(&page.list).expect("no list yet");
    let mut duty = LostEntries {
        screens: page.screens.clone(),
        list: page.list.clone(),
    };
    assert_eq!(duty.follows(), [page.list.parent().expect("a folder")]);
    let mut told = LostEntriesTold::default();
    let mut pass = || {
        duty.pass(&mut told, Timestamp::UNIX_EPOCH)
            .expect("a pass")
            .len()
    };
    assert_eq!(pass(), 0);

    page.list("/D1");

    assert_eq!(pass(), 1);
}

/// Break: tell each lost entry at each pass, or keep it as told once it is found again.
#[test]
fn the_manager_hears_once_of_a_listed_row_that_was_renamed() {
    let page = Page::hiding("/D1");
    page.plan("D1");
    let mut duty = LostEntries {
        screens: page.screens.clone(),
        list: page.list.clone(),
    };
    let mut told = LostEntriesTold::default();
    let mut pass = || {
        let tells = duty.pass(&mut told, Timestamp::UNIX_EPOCH).expect("a pass");
        tells
            .into_iter()
            .map(|tell| (tell.address, tell.text))
            .collect::<Vec<_>>()
    };
    assert!(pass().is_empty());
    assert!(!page.hides(&[&page.task.id]));

    page.plan("Page");
    let tells = pass();
    let [(address, text)] = tells.as_slice() else {
        panic!("one notice: {tells:?}");
    };
    assert_eq!(address, MANAGER);
    assert!(text.contains(&format!("{}/D1", page.task.id)), "{text}");
    assert!(page.hides(&[&page.task.id]));
    assert!(pass().is_empty());

    page.plan("D1");
    assert!(pass().is_empty());
    page.plan("Page");
    assert_eq!(pass().len(), 1);
}
