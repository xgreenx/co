//! What the daemon answers `co task show` and `co order`, asked of its handlers over a store in a folder.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
};

use co_cli::cmd::{
    daemon::{
        moving::Moving,
        own_runs::OwnRuns,
    },
    pages::{
        KeptPages,
        TellsOrders,
        TellsPages,
        Which,
    },
};
use co_core::{
    Body,
    Build,
    Found,
    Home,
    LookEnded,
    LookOpened,
    StaffLimits,
    SystemClock,
    daemon::Serves as _,
};
use co_fixtures::{
    github::FakeGitHub,
    movers::{
        FoundLast,
        none_carried,
    },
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
            movers: Arc::new(FoundLast::of(None)),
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
            stages: Arc::new(stages),
            movers: Arc::new(FoundLast::of(None)),
            carried: none_carried(),
            moving: Moving {
                room,
                runs: Arc::new(OwnRuns::of(Home::at(mail))),
            },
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

/// T-0008 stays with its members, and an order asks nobody who they are. Break: print what its rows share as any task's.
#[test]
fn the_order_of_a_task_that_stays_with_its_members_tells_not_what_its_rows_share() {
    let folder = TaskFolder::open();
    let open = folder.staffed().id;
    folder.create_up_to("T-0008", "Sealed", &session("local_manager"));
    let mail = tempfile::tempdir().expect("a folder");
    let orders = TellsOrders(folder.kept(mail.path()));
    for (task, told) in [(open.as_str(), true), ("T-0008", false)] {
        let plan = "| task | owner | points | shares | state |\n|---|---|---|---|---|\n\
                    | Oven: it bakes | free (developer) | 1 | – | open |\n\
                    | Menu: it lists | free (developer) | 1 | Oven: the prices | open |\n";
        fs::write(folder.root().join(task).join("plan.md"), plan).expect("a plan");
        let which = Which::RowsOf(task.parse().expect("a task"));
        let order = orders.serve(which).expect("the order").text;
        assert_eq!(order.contains(&format!("{task}/Menu")), told, "{order}");
        assert_eq!(order.contains("T-0008 row 2  "), !told, "{order}");
        assert_eq!(order.contains("the prices"), told, "{order}");
    }
}

/// Each row keeps the number of its place. Breaks: list by place alone; or take a row that waits, that is for one member
/// alone, that somebody took, or that stays with the members of its task for one that anybody can take.
#[test]
fn the_rows_that_somebody_can_take_come_first() {
    let folder = TaskFolder::open();
    let open = folder.staffed().id;
    folder.create_up_to("T-0008", "Sealed", &session("local_manager"));
    let sealed = "| Vault: its door | free (developer) | 1 | any | open |\n";
    let rows = "| Alone: it is one's | only dev-2 | 1 | any | open |\n\
                | Taken: it is made | dev-1 (took; was free (developer)) | 1 | any | open |\n\
                | Held: it rests | free (developer) | 1 | any | held (until noon) |\n\
                | After: it follows | free (developer) | 1 | Taken | open |\n\
                | Free: it is anybody's | free (developer) | 1 | any | open |\n\
                | Wish: it is meant for one | dev-1 | 1 | any | open |\n";
    for (task, rows) in [("T-0008", sealed), (open.as_str(), rows)] {
        let plan = format!(
            "| task | owner | points | after | state |\n|---|---|---|---|---|\n{rows}"
        );
        fs::write(folder.root().join(task).join("plan.md"), plan).expect("a plan");
    }
    let mail = tempfile::tempdir().expect("a folder");
    let orders = TellsOrders(folder.kept(mail.path()));
    let placed = orders.serve(Which::AllRows).expect("the order").text;
    let next = orders.next_rows().expect("the rows");
    let is_free = |line: &&str| {
        ["/Free", "/Wish"]
            .iter()
            .any(|row| line.starts_with(&format!("{open}{row}")))
    };
    let (first, rest): (Vec<&str>, Vec<&str>) = placed.lines().skip(1).partition(is_free);
    assert_eq!(first.len(), 2, "{placed}");
    assert_eq!(next, [first, rest].concat());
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

/// The build's `notes.toml` holds T-0008 as a task whose texts stay with its members, and the route names no caller.
/// Breaks, each in turn: leave its title in the order of the tasks; or its rows' names, or what they do, in either order
/// of rows; say of the rows of another task no more than of its own; or quote the line of its log that does not load.
#[test]
fn an_order_there_has_no_word_of_a_task_that_stays_with_its_members() {
    let folder = TaskFolder::open();
    let open = folder.staffed().id;
    folder.create_up_to("T-0008", "Sealed", &session("local_manager"));
    let plan = |row: &str| {
        format!(
            "| task | owner | points | state |\n|---|---|---|---|\n| {row} | free (developer) | 2 | open |\n"
        )
    };
    for (task, row) in [
        (
            "T-0008",
            "Vault: its door | free (developer) | 1 | open |\n| Key: its lock",
        ),
        (open.as_str(), "Oven: it bakes"),
    ] {
        fs::write(folder.root().join(task).join("plan.md"), plan(row)).expect("a plan");
    }
    let mail = tempfile::tempdir().expect("a folder");
    let orders = TellsOrders(folder.kept(mail.path()));
    let order = |which: Which| orders.serve(which).expect("an order");

    let tasks = order(Which::Tasks).text;
    assert!(
        tasks.contains("T-0008  stays with its members\n"),
        "{tasks}"
    );
    let own = order(Which::RowsOf("T-0008".parse().expect("a task")));
    let all = order(Which::AllRows);
    for rows in [&own, &all] {
        for line in [
            "T-0008 row 1  [not started]\n",
            "T-0008 row 2  [not started]\n",
        ] {
            assert!(rows.text.contains(line), "{rows:?}");
        }
        assert_eq!(
            rows.untold.as_deref(),
            Some("how far some rows are is not known")
        );
    }
    for word in ["Vault", "door", "Key", "lock", "free (developer) | 1"] {
        assert!(
            !format!("{tasks}{}{}", own.text, all.text).contains(word),
            "{word}"
        );
    }
    assert!(all.text.contains(&format!("{open}/Oven  ")), "{all:?}");
    assert!(
        all.text.contains("2 points, free (developer): It bakes"),
        "{all:?}"
    );

    let log = folder.root().join("T-0008").join(TaskFile::Log.to_string());
    let mut log = OpenOptions::new().append(true).open(log).expect("the log");
    writeln!(log, r#"{{"at":"the door"}}"#).expect("a line");
    let refused = orders
        .serve(Which::RowsOf("T-0008".parse().expect("a task")))
        .expect_err("no order");
    assert_eq!(refused.to_string(), "co order: T-0008 does not load");
}

/// Break: leave out the looks that closed a row, or name one that found it broken among them.
#[test]
fn a_task_s_page_says_what_the_looks_that_closed_its_rows_saw() {
    let folder = TaskFolder::open();
    let task = folder.staffed().id;
    let looked = |row: &str, found: Found| {
        let opened = LookOpened {
            row: row.to_owned(),
            requests: BTreeSet::new().into(),
        };
        let ended = LookEnded {
            row: row.to_owned(),
            found,
            shown: Vec::new(),
            unsaid: Vec::new(),
        };
        for body in [Body::from(opened), Body::from(ended)] {
            let written = folder.append(&task, &session("local_other"), body, None);
            written.expect("a line");
        }
    };
    looked("Oven", Found::Works("it bakes".to_owned()));
    looked("Door", Found::Fails("it sticks".to_owned()));
    let mail = tempfile::tempdir().expect("a folder");
    let pages = TellsPages(folder.kept(mail.path()));
    let page = pages.serve(task.parse().expect("a task")).expect("a page");
    let (_, closed) = page
        .split_once(
            "What was seen of rows once they were merged:\n  Oven: somebody saw at ",
        )
        .unwrap_or_else(|| panic!("{page}"));
    let (oven, rest) = closed.split_once('\n').expect("a line");
    assert!(oven.ends_with(" that it works: it bakes"), "{oven}");
    assert!(!rest.contains("it sticks"), "{rest}");
}
