//! The duties that ask the tasks' questions, at a daemon's start: the staff answers while the message log still opens.

use std::{
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::StaffLimits;
use co_fixtures::{
    github::FakeGitHub,
    settings::settings,
    tasks::TaskFolder,
};
use co_github::{
    FetchLogin,
    Known,
    Mirrors,
    Source,
};
use co_messages::{
    members::KeptStaff,
    messages::room::Room,
};
use co_watch::{
    approved::Approved,
    conflicts::{
        ConflictNews,
        Conflicts,
    },
    duty::Duty,
    onduty::OnDuty,
};
use jiff::Timestamp;

use crate::{
    covers::Asks,
    moves::mailroom,
};

/// How long a pass gets to reach the message log: nothing tells that it waits there.
const REACH: Duration = Duration::from_millis(500);
/// How long an answer of the staff may take before the test fails.
const BOUND: Duration = Duration::from_secs(10);

/// The staffed task and a message log that is still to open.
struct Start {
    tasks: TaskFolder,
    staff: Arc<KeptStaff>,
    room: Arc<Room>,
}

impl Start {
    fn new() -> Start {
        let tasks = TaskFolder::open();
        tasks.staffed();
        Start {
            staff: Arc::new(KeptStaff::of(Arc::clone(tasks.shared().reading()))),
            room: Arc::new(Room::opening()),
            tasks,
        }
    }

    /// The staff answers while a pass of `duty` waits for the message log, and the pass ends once that opens.
    fn answers_beside(&self, mut duty: impl Duty) {
        let (ended, end) = mpsc::channel();
        let pass = thread::spawn(move || {
            let passed = duty.pass(&mut Default::default(), Timestamp::UNIX_EPOCH);
            ended.send(passed.is_ok()).expect("the test waits");
        });
        end.recv_timeout(REACH)
            .expect_err("the pass waits for the log");
        let (said, answer) = mpsc::channel();
        let staff = Arc::clone(&self.staff);
        let asked = thread::spawn(move || {
            let members = staff.read(|_, roster| roster.members().len());
            said.send(members.is_ok()).expect("the test waits");
        });
        let answered = answer.recv_timeout(BOUND);
        self.room
            .open(mailroom(&self.tasks.root().join("messages")));
        assert_eq!(answered, Ok(true), "the staff waited for the message log");
        assert_eq!(end.recv_timeout(BOUND), Ok(true), "the pass");
        pass.join().expect("the pass's thread");
        asked.join().expect("the asking thread");
    }
}

/// Break: read the questions inside `staff.read`.
#[test]
fn the_staff_answers_while_the_approved_requests_wait_for_the_log() {
    let start = Start::new();
    start.answers_beside(Approved {
        staff: Arc::clone(&start.staff),
        room: Arc::clone(&start.room),
        settings: settings(StaffLimits::default()),
        github: Arc::new(FakeGitHub::new()),
        yes: Arc::new(Asks::of(false)),
        known: Known::new(start.tasks.root().join("known")),
        unread: false,
    });
}

/// Break: read the questions inside `staff.read`.
#[test]
fn the_staff_answers_while_the_conflicts_wait_for_the_log() {
    let start = Start::new();
    let (news, heard) = ConflictNews::of();
    let mirrors = Mirrors {
        folder: start.tasks.root().join("mirrors"),
        source: Source {
            address: format!("file://{}/", start.tasks.root().display()),
            protocol: "file",
            login: FetchLogin::Nobody,
            checkouts: Default::default(),
        },
        forks: Arc::default(),
    };
    let (staff, room) = (Arc::clone(&start.staff), Arc::clone(&start.room));
    start.answers_beside(Conflicts::of(
        Arc::new(FakeGitHub::new()),
        OnDuty {
            staff,
            settings: settings(StaffLimits::default()),
        },
        mirrors,
        heard,
        room,
    ));
    drop(news);
}
