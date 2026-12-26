//! What the daemon answers `co task show` and `co order`, asked of its handlers over a store in a folder.

use std::{
    fs::OpenOptions,
    io::Write as _,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
};

use co_cli::cmd::pages::{
    KeptPages,
    TellsOrders,
    TellsPages,
    Which,
};
use co_core::{
    Build,
    StaffLimits,
    SystemClock,
    daemon::Serves as _,
};
use co_fixtures::{
    github::FakeGitHub,
    settings::settings,
    tasks::{
        TaskFolder,
        session,
    },
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        room::Room,
    },
};
use co_store::task::TaskFile;
use co_sys::Used;
use co_watch::{
    placeline::PlaceLine,
    rowruns::RowRuns,
    stages::{
        LastTold,
        StageReads,
    },
    standings::OpenRequests,
};

/// The tasks that a daemon answers about.
trait KeptAnswers {
    /// The daemon's answers over them and an empty mailroom in `mail`, before it read GitHub.
    fn kept(&self, mail: &Path) -> Arc<KeptPages<FakeGitHub>>;
}

impl KeptAnswers for TaskFolder {
    fn kept(&self, mail: &Path) -> Arc<KeptPages<FakeGitHub>> {
        let build = Build::compiled();
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started = "2026-12-17T10:00:00+00:00".parse().expect("a moment");
        let mailroom = Mailroom::start(mail, &history, started).expect("a mailroom");
        let (store, room) = (
            Arc::clone(self.shared().reading()),
            Arc::new(Room::of(mailroom)),
        );
        let stages = StageReads {
            staff: Arc::new(KeptStaff::of(Arc::clone(&store))),
            store: Arc::clone(&store),
            standings: Arc::new(OpenRequests::of(Arc::clone(&room))),
            github: Arc::new(FakeGitHub::new()),
            settings: settings(StaffLimits::default()),
            build: build.clone(),
            room: Arc::clone(&room),
            program: None,
            held: Mutex::default(),
            line: Arc::new(
                PlaceLine::open(
                    mail.join(PlaceLine::FILE),
                    Arc::clone(&room),
                    Arc::new(SystemClock),
                )
                .expect("a line"),
            ),
            runs: Arc::new(RowRuns::of(None)),
            last: LastTold::open(mail.join(LastTold::FILE)),
            clock: Arc::new(SystemClock),
        };
        Arc::new(KeptPages {
            settings: settings(StaffLimits::default()),
            build,
            store,
            room,
            stages: Arc::new(stages),
        })
    }
}

/// Before the first look at GitHub a page and an order stand all the same, and say what is not known. Break: refuse them
/// until the stages are known.
#[test]
fn a_page_and_an_order_do_not_wait_for_github() {
    let folder = TaskFolder::open();
    let task = folder.staffed().id;
    let mail = tempfile::tempdir().expect("a folder");
    let kept = folder.kept(mail.path());
    let id = task.parse().expect("a task");
    let page = TellsPages(Arc::clone(&kept)).serve(id).expect("a page");
    assert!(page.starts_with(&task), "{page}");
    assert!(
        page.contains("; of some it is not known: GitHub is still being read"),
        "{page}"
    );

    let orders = TellsOrders(kept);
    let tasks = orders.serve(Which::Tasks).expect("the tasks");
    assert!(
        tasks.text.contains(&task) && tasks.untold.is_none(),
        "{tasks:?}"
    );
    let rows = orders.serve(Which::AllRows).expect("the rows");
    assert_eq!(
        rows.untold.as_deref(),
        Some("how far some rows are is not known: GitHub is still being read")
    );
}

/// The build's `notes.toml` holds T-0008 as a task whose texts stay with its members, and the route names no caller.
/// Break: leave the check to the command.
#[test]
fn a_task_that_stays_with_its_members_has_no_page_there() {
    let folder = TaskFolder::open();
    folder.create_up_to("T-0008", "Sealed", &session("local_manager"));
    let mail = tempfile::tempdir().expect("a folder");
    let pages = TellsPages(folder.kept(mail.path()));
    let refused = pages
        .serve("T-0008".parse().expect("a task"))
        .expect_err("no page");
    assert_eq!(
        refused.to_string(),
        "co task show: T-0008 stays with its members"
    );
}

/// A page rests on the tasks that the store keeps read, so a line still being written to the log hides nothing. Break:
/// load the task from its log for its page.
#[test]
fn a_page_stands_while_its_log_is_written() {
    let folder = TaskFolder::open();
    let task = folder.staffed().id;
    let mail = tempfile::tempdir().expect("a folder");
    let kept = folder.kept(mail.path());
    let log = folder.root().join(&task).join(TaskFile::Log.to_string());
    let mut log = OpenOptions::new().append(true).open(log).expect("the log");
    log.write_all(br#"{"at":"2026-12-"#)
        .expect("the start of a line");

    let before = Used::so_far().looks;
    let page = TellsPages(kept).serve(task.parse().expect("a task"));
    assert!(page.expect("a page").starts_with(&task));
    // One of the page, and one of how far its rows are.
    assert_eq!(Used::so_far().looks - before, 2);
}
