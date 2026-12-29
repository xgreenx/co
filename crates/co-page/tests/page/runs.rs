//! The topic `runs` of `page.stream`: which requests and runs it shows, what it says of a hidden one, and how often it
//! reads a run.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::{
    At,
    Clock as _,
    MemberName,
    PrState,
    Refusal,
    TaskId,
    daemon::Serves as _,
};
use co_fixtures::{
    github::ci_at,
    tasks::{
        HEAD,
        Stopped,
        linked,
    },
};
use co_github::{
    CheckStands,
    HeadCheck,
    Login,
    Outcome,
};
use co_page::runs::{
    How,
    KnownChecks,
    QueuedRun,
    RecentRuns,
    RunEnd,
    RunQueue,
    Stands,
    TestRuns,
    ToldChecks,
};
use co_run::{
    Adder,
    End,
    Entry,
    InTurn,
    Lane,
    Out,
    State,
    What,
};
use jiff::SignedDuration;

use crate::{
    day::{
        HIDDEN,
        OPEN,
        Page,
        settled,
    },
    members::Now,
};

/// The moment `minutes` before the stopped clock's.
fn ago(minutes: i64) -> At {
    let moment = Stopped.now() - SignedDuration::from_mins(minutes);
    moment.into()
}

/// What GitHub last told, `minutes` ago, of the request at `url`: `checks`, each by its name.
fn told(url: &str, minutes: i64, checks: &[(&str, CheckStands)]) -> ToldChecks {
    let mut ci = ci_at(HEAD, None, "prices", "main");
    ci.title = "Show this year's prices".into();
    ci.checks = checks
        .iter()
        .map(|&(name, stands)| HeadCheck {
            name: name.into(),
            stands,
        })
        .collect();
    ToldChecks {
        pr: url.parse().expect("a link"),
        ci,
        read: ago(minutes),
    }
}

/// The checks as GitHub last told of them.
struct Github(Mutex<Vec<ToldChecks>>);

impl KnownChecks for Github {
    fn told(&self, since: At) -> Vec<ToldChecks> {
        let mut told = self.0.lock().expect("the checks");
        told.drain(..).filter(|one| one.read >= since).collect()
    }
}

/// The queue's runs, and the number of each one that was read.
struct Queue {
    runs: Vec<(Entry, State)>,
    read: Mutex<Vec<u64>>,
}

impl RunQueue for Queue {
    fn runs(
        &self,
        from: u64,
        asked: &dyn Fn(u64) -> bool,
    ) -> Result<Vec<(Entry, State)>, Refusal> {
        let named = |run: &&(Entry, State)| run.0.id >= from && asked(run.0.id);
        let runs: Vec<(Entry, State)> = self.runs.iter().filter(named).cloned().collect();
        self.read
            .lock()
            .expect("the numbers")
            .extend(runs.iter().map(|run| run.0.id));
        Ok(runs)
    }

    fn begins(&self, since: At) -> Result<u64, Refusal> {
        let wanted =
            |(entry, state): &&(Entry, State)| state.open() || entry.added >= since;
        let next = self.runs.iter().map(|(entry, _)| entry.id + 1).max();
        let begins = self
            .runs
            .iter()
            .filter(wanted)
            .map(|(entry, _)| entry.id)
            .min();
        Ok(begins.or(next).unwrap_or_default())
    }
}

/// The run `id` of dev-1 for `task`, which `state` tells of, asked for an hour ago; it had its turn, and an end by
/// itself, at `started` and `ended`.
fn run(
    id: u64,
    task: &str,
    state: State,
    started: Option<At>,
    ended: Option<At>,
) -> (Entry, State) {
    let end = match &state {
        State::Ended(end) => Some(end.clone()),
        _ => None,
    };
    let what = What {
        owner: "dev-1".into(),
        task: Some(task.parse().expect("a task")),
        row: None,
        repo: Some("acme/shop".parse().expect("a repository")),
        clone: "/work/shop".into(),
        folder: "".into(),
        commit: None,
        of_commit: false,
        tree: None,
        command: vec!["cargo".into(), "test".into()],
        lane: Lane::Main,
        front: None,
        alone: false,
        mac: None,
        server: None,
        public: false,
        part: None,
        in_turn: None,
        carries: Vec::new(),
        carried_by: None,
        picked: None,
        push: None,
        trial: false,
        adder: Adder::default(),
        github: None,
    };
    let entry = Entry {
        v: 1,
        id,
        what,
        added: ago(60),
        passes: None,
        process: None,
        started,
        place: None,
        quiet: false,
        slow_server: None,
        cleared: None,
        tells: None,
        shut: None,
        losses: 0,
        ended,
        end,
    };
    (entry, state)
}

impl Page {
    /// The route over what GitHub `told` and the `runs` of the queue.
    fn tests(&self, told: Vec<ToldChecks>, runs: Vec<(Entry, State)>) -> Tests {
        let queue = Arc::new(Queue {
            runs,
            read: Mutex::default(),
        });
        let route = RecentRuns::of(
            Arc::new(Github(Mutex::new(told))),
            Some(queue.clone()),
            Arc::clone(&self.days.staff),
            Arc::clone(&self.days.screens),
            Arc::new(Stopped),
        );
        Tests { route, queue }
    }
}

/// The route, and the queue it reads.
struct Tests {
    route: RecentRuns,
    queue: Arc<Queue>,
}

impl Tests {
    fn answer(&self) -> TestRuns {
        self.route.serve(()).expect("an answer")
    }

    /// The queue's runs in the answer.
    fn here(&self) -> Vec<QueuedRun> {
        self.answer().here.expect("the queue")
    }
}

/// An open request comes with the time of its read and each check that waits, runs or told how it ended. Break: take
/// out the filter on the time, on the settled ones, or on the hidden ones, and a second request comes; or name no
/// member and task.
#[test]
fn an_open_request_shows_its_checks_as_last_read() {
    let page = Page::open();
    let merged = "https://github.com/acme/shop/pull/10";
    page.log("T-0001", 1, "local_dev", linked(merged));
    page.log("T-0001", 2, "local_dev", settled(merged, PrState::Merged));
    page.log("T-0001", 3, "local_dev", linked(OPEN));
    let goes = [("tests", CheckStands::Runs(Some(ago(4))))];
    let over = |minutes| CheckStands::Ended {
        outcome: Some(Outcome::Passed),
        started: Some(ago(minutes + 1)),
        ended: Some(ago(minutes)),
    };
    let checks = [
        ("tests", CheckStands::Runs(Some(ago(4)))),
        ("tests on a Mac", CheckStands::Waits(Some(ago(5)))),
        ("lints", over(2)),
        (
            "docs",
            CheckStands::Ended {
                outcome: None,
                started: Some(ago(5)),
                ended: Some(ago(5)),
            },
        ),
    ];
    let tests = page.tests(
        vec![
            told(OPEN, 1, &checks),
            told(HIDDEN, 1, &goes),
            told(merged, 1, &goes),
            told("https://github.com/acme/shop/pull/11", 181, &goes),
            told(
                "https://github.com/acme/shop/pull/12",
                1,
                &[("tests", over(200))],
            ),
        ],
        Vec::new(),
    );
    let TestRuns { requests, .. } = tests.answer();
    let [request] = requests.as_slice() else {
        panic!("one request: {requests:?}")
    };
    assert_eq!((request.tested.pr.number, &request.read), (9, &ago(1)));
    assert_eq!(
        request.tested.owner.as_ref().map(MemberName::as_str),
        Some("dev-1")
    );
    assert_eq!(
        request.tested.task.as_ref().map(TaskId::as_str),
        Some("T-0001")
    );
    assert_eq!(
        request.tested.title.as_ref().map(|title| title.as_str()),
        Some("Show this year's prices")
    );
    let shown = request.tested.checks.iter().map(|check| {
        let name = check.name.as_ref().map(|name| name.as_str());
        (name, check.stands, check.since, check.ended)
    });
    assert_eq!(
        Vec::from_iter(shown),
        [
            (Some("tests"), Stands::Runs, Some(ago(4)), None),
            (Some("tests on a Mac"), Stands::Waits, Some(ago(5)), None),
            (Some("lints"), Stands::Passed, Some(ago(3)), Some(ago(2))),
        ]
    );
}

/// A request is through once each check that its base requires passed, and not where none is required; a stranger's
/// title stays out. Break: ask for no required check at all, or show the title whoever opened the request.
#[test]
fn a_request_is_through_once_what_its_base_requires_passed() {
    let page = Page::open();
    let request = |required: &[&str], passed: &[&str]| {
        let mut told = told(OPEN, 1, &[("tests on a Mac", CheckStands::Waits(None))]);
        told.ci.required = required.iter().map(ToString::to_string).collect();
        told.ci.passed = passed.iter().map(ToString::to_string).collect();
        told.ci.opener = Login::from("someone");
        let tests = page.tests(vec![told], Vec::new());
        let request = tests.answer().requests.remove(0);
        assert_eq!(request.tested.title, None);
        request.tested.through
    };
    assert!(request(&["ci"], &["lints", "ci"]));
    assert!(!request(&["ci"], &["lints"]));
    assert!(!request(&[], &["lints"]));
}

/// A run says what it is for, and a command that holds a key stays out; one of a task that the page never shows says only
/// whose it is and when. Break: judge the command without the task, or take a command that stays out for none.
#[test]
fn a_run_of_a_hidden_task_says_only_that_it_goes() {
    let page = Page::open();
    let mut keyed = run(6, "T-0001", State::Waiting, None, None);
    keyed.0.what.command = vec!["deploy".into(), format!("ghp_{}", "a1B2".repeat(9))];
    let runs = vec![
        run(4, "T-0001", State::Running, Some(ago(2)), None),
        run(5, "T-0008", State::Waiting, None, None),
        keyed,
    ];
    let tests = page.tests(Vec::new(), runs);
    let here = tests.here();
    let [shown, hidden, keyed] = here.as_slice() else {
        panic!("three runs: {here:?}")
    };
    let work = shown.what.as_ref().expect("what it is for");
    assert_eq!(work.task.as_ref().map(|task| task.as_str()), Some("T-0001"));
    assert_eq!(
        work.command.as_ref().map(|command| command.as_str()),
        Some("cargo test")
    );
    assert_eq!(shown.started, Some(ago(2)));
    let bare = QueuedRun {
        id: 5,
        owner: Some("dev-1".parse().expect("a name")),
        what: None,
        added: ago(60),
        started: None,
        ended: None,
    };
    assert_eq!(*hidden, bare);
    let kept = keyed.what.as_ref().expect("what it is for");
    assert_eq!((&kept.command, kept.holds), (&None, false));
}

/// Breaks: read a run that gets its words in turn as one that its owner waits for, and a free member stands as waiting for it; or
/// read any other run as a hint.
#[test]
fn a_run_that_nobody_waits_for_is_read_as_a_hint() {
    let page = Page::open();
    let mut hint = run(4, "T-0001", State::Waiting, None, None);
    hint.0.what.in_turn = Some(InTurn {
        tree: HEAD.parse().expect("a tree"),
        option: "--word".into(),
        first: "0".into(),
        words: vec!["1".into()],
        names: Vec::new(),
        sets: Vec::new(),
    });
    let awaited = run(5, "T-0001", State::Waiting, None, None);
    for (queued, is_hint) in [(hint, true), (awaited, false)] {
        let runs = page.tests(Vec::new(), vec![queued]).here();
        let work = runs.first().and_then(|run| run.what.as_ref());
        assert_eq!(work.map(|work| work.hint), Some(is_hint));
        let now = Now {
            runs,
            ..Now::default()
        };
        assert_eq!(page.why(now).is_none(), is_hint);
    }
}

/// Each end comes in the owner's words for it, and one from before the time shown is left out. Break: call a run taken
/// out failed, or keep each run that ended.
#[test]
fn a_run_tells_how_it_ended() {
    let page = Page::open();
    let out = State::Out {
        out: Out {
            by: "dev-1".into(),
            why: "a newer one asks the same".into(),
            at: ago(8),
        },
        building: false,
    };
    let over = |id, end, minutes| {
        run(
            id,
            "T-0001",
            State::Ended(end),
            Some(ago(minutes + 1)),
            Some(ago(minutes)),
        )
    };
    let runs = vec![
        over(1, End::Passed, 181),
        over(2, End::Passed, 12),
        over(3, End::Failed(Some(101)), 11),
        over(4, End::Answered("passed on GitHub".into()), 10),
        over(5, End::Moved, 9),
        run(6, "T-0001", out, None, None),
        run(
            7,
            "T-0001",
            State::Died { building: false },
            Some(ago(7)),
            None,
        ),
    ];
    let tests = page.tests(Vec::new(), runs);
    let here = tests.here();
    let ends = here.into_iter().map(|run| (run.id, run.ended));
    let end = |id, how, minutes| {
        (
            id,
            Some(RunEnd {
                at: ago(minutes),
                how,
            }),
        )
    };
    assert_eq!(
        Vec::from_iter(ends),
        [
            end(2, How::Passed, 12),
            end(3, How::Failed, 11),
            end(4, How::Answered, 10),
            end(5, How::NotRun, 9),
            end(6, How::NotRun, 8),
        ]
    );
}

/// Of the many runs that ended the newest ends are told of, beside each run that waits: a long one that ended last too.
/// Break: cut the list with the open ones in it, or by the runs' numbers.
#[test]
fn the_newest_ends_are_told() {
    let page = Page::open();
    let over = |id| {
        run(
            id,
            "T-0001",
            State::Ended(End::Passed),
            Some(ago(3)),
            Some(ago(2)),
        )
    };
    let last = u64::try_from(TestRuns::ENDED).expect("a number") + 3;
    let waits = run(1, "T-0001", State::Waiting, None, None);
    let long = run(
        2,
        "T-0001",
        State::Ended(End::Failed(Some(1))),
        Some(ago(50)),
        Some(ago(1)),
    );
    let runs = [waits, long]
        .into_iter()
        .chain((3..=last).map(over))
        .collect();
    let told: Vec<u64> = page
        .tests(Vec::new(), runs)
        .here()
        .iter()
        .map(|run| run.id)
        .collect();
    assert_eq!(told, Vec::from_iter([1, 2].into_iter().chain(5..=last)));
}

/// The queue keeps every run it ever had: one that ended is read once and told of again. Break: ask the queue for all
/// of its runs each time.
#[test]
fn a_run_that_ended_is_read_once() {
    let page = Page::open();
    let runs = vec![
        run(
            1,
            "T-0001",
            State::Ended(End::Passed),
            Some(ago(3)),
            Some(ago(2)),
        ),
        run(2, "T-0001", State::Waiting, None, None),
    ];
    let tests = page.tests(Vec::new(), runs);
    assert_eq!(tests.answer(), tests.answer());
    assert_eq!(*tests.queue.read.lock().expect("the numbers"), [1, 2, 2]);
}

/// The first answer after a start reads no run that ended and was added before the answer's hours. Break: begin at the
/// queue's first run.
#[test]
fn the_first_answer_reads_no_run_that_is_over_for_long() {
    let page = Page::open();
    let long_ago = |id| {
        let (mut entry, state) = run(
            id,
            "T-0001",
            State::Ended(End::Passed),
            Some(ago(299)),
            Some(ago(298)),
        );
        entry.added = ago(300);
        (entry, state)
    };
    let runs = vec![
        long_ago(1),
        long_ago(2),
        run(
            3,
            "T-0001",
            State::Ended(End::Passed),
            Some(ago(3)),
            Some(ago(2)),
        ),
        run(4, "T-0001", State::Waiting, None, None),
    ];
    let tests = page.tests(Vec::new(), runs);
    let told: Vec<u64> = tests.here().iter().map(|run| run.id).collect();
    assert_eq!(told, [3, 4]);
    assert_eq!(*tests.queue.read.lock().expect("the numbers"), [3, 4]);
}
