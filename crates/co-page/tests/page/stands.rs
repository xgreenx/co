//! `page.members`: why a member that does not work stands still.

use co_core::{
    At,
    Blocker,
    MemberName,
    PrState,
    Presence,
    PullRequestRef,
    StaffRow,
    daemon::Serves as _,
};
use co_fixtures::tasks::{
    linked,
    pull,
};
use co_messages::traffic::{
    self,
    OpenAsk,
};
use co_page::{
    members::{
        Stands,
        Unable,
        Wait,
        WaitsFor,
    },
    runs::{
        self,
        QueuedRun,
        RunWork,
        ShownCheck,
        Tested,
        TestedRequest,
    },
};
use co_store::{
    Comes,
    Does,
    LastMover,
    Mover,
};

use crate::{
    day::{
        OPEN,
        Page,
        at,
        blocker,
        settled,
    },
    members::{
        Ended,
        Now,
        row,
    },
    parts::approve,
    tasks::plan,
};

/// dev-1, resting.
fn dev(state: Presence) -> StaffRow {
    StaffRow {
        state,
        ..row("dev-1", "developer")
    }
}

fn name(text: &str) -> MemberName {
    text.parse().expect("a name")
}

/// A company in which dev-1 took the row Cart of T-0001.
fn busy() -> Page {
    let page = Page::open();
    page.write(
        "T-0001",
        "plan.md",
        &plan(&["Cart | dev-1 (took; was free (developer)) | open"]),
    );
    page
}

impl Page {
    /// Why dev-1 stands still, as `now` has the rest.
    pub(crate) fn why(&self, now: Now) -> Option<Stands> {
        let staff = vec![dev(Presence::Idle)];
        let crew = self
            .crews(Now { staff, ..now })
            .serve(())
            .expect("an answer");
        crew.members.into_iter().next().expect("dev-1").stands
    }
}

/// A run of dev-1 in the queue since then, for T-0001; for a task that the page never shows where not `shown`.
fn run(second: u32, shown: bool) -> QueuedRun {
    let what = RunWork {
        task: Some("T-0001".parse().expect("a task")),
        repo: None,
        command: None,
        holds: false,
        hint: false,
        front: None,
    };
    QueuedRun {
        id: 1,
        owner: Some(name("dev-1")),
        what: shown.then_some(what),
        added: at(second),
        started: None,
        ended: None,
    }
}

/// An ask of dev-1 to dev-2 that nobody has answered since then.
fn ask(second: u32) -> OpenAsk {
    OpenAsk {
        id: "M-0001".parse().expect("an id"),
        since: at(second),
        from: name("dev-1"),
        to: name("dev-2"),
        read: None,
        review: false,
        state: traffic::Waits::Waiting,
        task: None,
    }
}

/// The checks of [`OPEN`], one of which runs since then.
fn checks(second: u32, through: bool) -> TestedRequest {
    TestedRequest {
        read: at(second),
        tested: Tested {
            pr: OPEN.parse::<PullRequestRef>().expect("a link").into(),
            title: None,
            owner: Some(name("dev-1")),
            task: None,
            through,
            checks: vec![ShownCheck {
                name: None,
                stands: runs::Stands::Runs,
                since: Some(at(second)),
                ended: None,
            }],
        },
    }
}

fn waits(what: WaitsFor, since: At) -> Wait {
    Wait {
        what: Some(what),
        task: Some("T-0001".parse().expect("a task")),
        since: Some(since),
        ..Wait::default()
    }
}

/// Only a member that could work and does not may wait or be free. Breaks: read a member at its limit as free; or read one that
/// works as waiting.
#[test]
fn a_member_that_cannot_work_says_why() {
    let cases = [
        (Presence::Working, false, None),
        (Presence::Idle, false, Some(Stands::Waits(Wait::default()))),
        (
            Presence::Headless,
            false,
            Some(Stands::Waits(Wait::default())),
        ),
        (
            Presence::Idle,
            true,
            Some(Stands::Unable { why: Unable::Limit }),
        ),
        (
            Presence::Headless,
            true,
            Some(Stands::Unable { why: Unable::Limit }),
        ),
        (
            Presence::Stuck,
            false,
            Some(Stands::Unable {
                why: Unable::Question,
            }),
        ),
        (
            Presence::Down,
            false,
            Some(Stands::Unable { why: Unable::Down }),
        ),
        (
            Presence::Off,
            false,
            Some(Stands::Unable { why: Unable::Off }),
        ),
    ];
    for (state, limited, stands) in cases {
        let now = Now {
            staff: vec![dev(state)],
            limits: Ended(limited.then_some("dev-1").into_iter().collect()),
            ..Now::default()
        };
        let crew = busy().crews(now).serve(()).expect("an answer");
        assert_eq!(
            crew.members[0].stands, stands,
            "{state:?}, at its limit: {limited}"
        );
    }
}

/// Each thing that a member with an open row waits for is told with its task, and with whose move it is. Breaks: leave one of the
/// sources out, and the row alone is told; or tell a run after its end.
#[test]
fn a_member_with_an_open_row_says_what_it_waits_for() {
    let page = busy();
    let queued = Now {
        runs: vec![run(5, true)],
        ..Now::default()
    };
    assert_eq!(
        page.why(queued),
        Some(Stands::Waits(waits(WaitsFor::Run, at(5))))
    );

    let asked = Now {
        asks: vec![ask(6)],
        ..Now::default()
    };
    let answer = Wait {
        task: None,
        whom: vec![name("dev-2")],
        ..waits(WaitsFor::Answer, at(6))
    };
    assert_eq!(page.why(asked), Some(Stands::Waits(answer)));

    let page = busy();
    let raised = Blocker {
        to: "manager".into(),
        ..blocker("The key", &[])
    };
    page.log("T-0001", 7, "local_dev", raised.into());
    let answer = Wait {
        whom: vec![name("manager")],
        ..waits(WaitsFor::Answer, at(7))
    };
    assert_eq!(page.why(Now::default()), Some(Stands::Waits(answer)));

    let page = busy();
    page.log("T-0001", 1, "local_dev", linked(OPEN));
    let own = page.why(Now::default());
    assert_eq!(
        own,
        Some(Stands::Waits(Wait::default())),
        "the move is its own"
    );
    let checked = |through| Now {
        checks: vec![checks(8, through)],
        ..Now::default()
    };
    assert_eq!(
        page.why(checked(false)),
        Some(Stands::Waits(waits(WaitsFor::Run, at(8))))
    );
    let through = page.why(checked(true));
    assert_eq!(
        through,
        Some(Stands::Waits(Wait::default())),
        "what still runs holds nothing up"
    );

    let page = busy();
    page.log("T-0001", 1, "local_dev", linked(OPEN));
    page.log("T-0001", 2, "local_dev", approve("developer"));
    assert_eq!(
        page.why(Now::default()),
        Some(Stands::Waits(waits(WaitsFor::Review, at(2)))),
        "nobody is there to review, and it is not itself whom it waits for"
    );
    page.movers
        .finds(Some(Mover::Nobody(Comes::Other(pull(OPEN)))));
    assert_eq!(
        page.why(Now::default()),
        Some(Stands::Waits(waits(WaitsFor::Merge, at(2)))),
        "the last judgement goes before the log"
    );
    page.movers.finds(Some(Mover::Author(Does::Mend)));
    assert_eq!(
        page.why(Now::default()),
        Some(Stands::Waits(Wait::default())),
        "the move is its own"
    );
    page.movers.finds_last(Some(LastMover {
        mover: Mover::Author(Does::Mend),
        old: true,
    }));
    assert_eq!(
        page.why(Now::default()),
        Some(Stands::Waits(waits(WaitsFor::Review, at(2)))),
        "something changed since, so the log goes first"
    );

    let page = busy();
    page.log("T-0001", 1, "local_dev", linked(OPEN));
    page.log("T-0001", 2, "local_dev", settled(OPEN, PrState::Merged));
    assert_eq!(
        page.why(Now::default()),
        Some(Stands::Waits(Wait::default()))
    );
}

/// Of several waits the oldest is told, whichever source has it. Break: tell the first that is read.
#[test]
fn the_oldest_wait_is_told() {
    for (ran, asked, what) in [(5, 6, WaitsFor::Run), (6, 5, WaitsFor::Answer)] {
        let now = Now {
            runs: vec![run(ran, true)],
            asks: vec![ask(asked)],
            ..Now::default()
        };
        let Some(Stands::Waits(wait)) = busy().why(now) else {
            panic!("it waits");
        };
        assert_eq!((wait.what, wait.since), (Some(what), Some(at(5))));
    }
}

/// A member without an open row is free, whatever it asked, but for a test run that it waits for. Breaks: count a row that is
/// done, or one that nobody took; or let an ask hold a member without a row.
#[test]
fn a_member_without_an_open_row_is_free_until_it_runs_a_test() {
    for owner in [
        "dev-1 (took; was free (developer)) | done",
        "dev-1 | open",
        "free (developer) | open",
    ] {
        let page = Page::open();
        page.write("T-0001", "plan.md", &plan(&[&format!("Cart | {owner}")]));
        page.log("T-0001", 7, "local_dev", blocker("The key", &[]).into());
        let asked = Now {
            asks: vec![ask(6)],
            ..Now::default()
        };
        assert_eq!(page.why(asked), None, "{owner}");
        let queued = Now {
            runs: vec![run(5, true)],
            ..Now::default()
        };
        assert_eq!(
            page.why(queued),
            Some(Stands::Waits(waits(WaitsFor::Run, at(5))))
        );
        let mut hint = run(5, true);
        hint.what.as_mut().expect("its work").hint = true;
        let hinted = Now {
            runs: vec![hint],
            ..Now::default()
        };
        assert_eq!(page.why(hinted), None, "{owner}");
    }
}

/// A wait for what the page never shows reads the same as one that nothing kept explains, with no name and no moment. Break: tell
/// its kind, its moment or whose move it is.
#[test]
fn a_hidden_wait_reads_as_one_that_nobody_can_name() {
    let unexplained = busy().why(Now::default());
    assert_eq!(unexplained, Some(Stands::Waits(Wait::default())));

    let row = "Cart | dev-1 (took; was free (developer)) | open";
    let hidden = Page::open();
    hidden.write("T-0008", "plan.md", &plan(&[row]));
    assert_eq!(hidden.why(Now::default()), unexplained, "a row");
    hidden.log("T-0008", 7, "local_dev", blocker("The key", &[]).into());
    assert_eq!(hidden.why(Now::default()), unexplained, "a blocker");

    let hidden = Page::open();
    hidden.write("T-0008", "plan.md", &plan(&[row]));
    hidden.log("T-0008", 1, "local_dev", linked(OPEN));
    hidden.log("T-0008", 2, "local_dev", approve("developer"));
    assert_eq!(hidden.why(Now::default()), unexplained, "a request");

    let run = Now {
        runs: vec![run(5, false)],
        ..Now::default()
    };
    assert_eq!(Page::open().why(run), unexplained, "a run");
}
