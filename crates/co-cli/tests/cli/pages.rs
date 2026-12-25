//! What the daemon answers `co task show` and `co order`, asked of its handlers over a store in a folder.

use std::sync::{Arc, Mutex};

use co_cli::cmd::pages::{KeptPages, TellsOrders, TellsPages, Which};
use co_core::daemon::Serves as _;
use co_core::{Build, Config, StaffLimits, SystemClock};
use co_fixtures::github::FakeGitHub;
use co_fixtures::tasks::{TaskFolder, session};
use co_messages::members::KeptStaff;
use co_messages::messages::room::Room;
use co_watch::stages::StageReads;
use co_watch::standings::OpenRequests;

/// The daemon's answers over the tasks of `folder`, before it read GitHub.
fn kept(folder: &TaskFolder) -> Arc<KeptPages<FakeGitHub>> {
    let build = Build::compiled();
    let config = Config::load(&build).expect("the build's tables");
    let (store, room) = (Arc::clone(folder.shared().reading()), Arc::new(Room::opening()));
    let stages = StageReads {
        staff: Arc::new(KeptStaff::of(Arc::clone(&store))),
        store: Arc::clone(&store),
        standings: Arc::new(OpenRequests::of(Arc::clone(&room))),
        github: Arc::new(FakeGitHub::new()),
        config: config.clone(),
        limits: Arc::new(StaffLimits::default()),
        room: Arc::clone(&room),
        built: None,
        held: Mutex::default(),
        clock: Arc::new(SystemClock),
    };
    Arc::new(KeptPages {
        config,
        build,
        store,
        room,
        stages: Arc::new(stages),
    })
}

/// Before the first look at GitHub a page and an order stand all the same, and say what is not known. Break: refuse them
/// until the stages are known.
#[test]
fn a_page_and_an_order_do_not_wait_for_github() {
    let folder = TaskFolder::open();
    let task = folder.staffed().id;
    let kept = kept(&folder);
    let id = task.parse().expect("a task");
    let page = TellsPages(Arc::clone(&kept)).serve(id).expect("a page");
    assert!(page.starts_with(&task), "{page}");
    assert!(page.contains("how far they are is not told yet"), "{page}");

    let orders = TellsOrders(kept);
    let tasks = orders.serve(Which::Tasks).expect("the tasks");
    assert!(tasks.text.contains(&task) && tasks.untold.is_none(), "{tasks:?}");
    let rows = orders.serve(Which::AllRows).expect("the rows");
    assert_eq!(rows.untold.as_deref(), Some("GitHub is still being read"));
}

/// The build's `notes.toml` holds T-0008 as a task whose texts stay with its members, and the route names no caller.
/// Break: leave the check to the command.
#[test]
fn a_task_that_stays_with_its_members_has_no_page_there() {
    let folder = TaskFolder::open();
    folder.create_up_to("T-0008", "Sealed", &session("local_manager"));
    let pages = TellsPages(kept(&folder));
    let refused = pages.serve("T-0008".parse().expect("a task")).expect_err("no page");
    assert_eq!(refused.to_string(), "co task show: T-0008 stays with its members");
}
