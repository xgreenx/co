//! `page.day`: which events it answers, to whom, and what it keeps off the page.

use std::{
    collections::BTreeMap,
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Blocker,
    Body,
    Build,
    ChangeId,
    ChangeName,
    Config,
    Created,
    Decision,
    Event,
    Fix,
    Moved,
    Orbit,
    PrLinked,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    ReposAdded,
    Resolved,
    RowMoved,
    Tags,
    TakeSaid,
    Taken,
    TaskId,
    Trigger,
    Verdict,
    daemon::Serves as _,
    details::Details,
};
use co_fixtures::{
    movers::FoundLast,
    tasks::{
        assigned,
        linked,
        numbered,
        pull,
        step,
        subject,
    },
};
use co_github::Size;
use co_messages::members::KeptStaff;
use co_page::{
    day::{
        Ask,
        Day,
        DayRoute,
        Days,
        Did,
        Happened,
    },
    link::Sizes,
};
use co_shown::{
    Line,
    PageList,
    PageScreen,
    Screens,
    Stored,
};
use co_store::{
    raised::{
        Raised,
        TaskQuestions,
        TellsQuestions,
    },
    store::{
        CURRENT,
        Store,
    },
    task::Step,
};
use tempfile::TempDir;

/// A pull request the page may show, and one a listed task links.
pub(crate) const OPEN: &str = "https://github.com/acme/shop/pull/9";
pub(crate) const HIDDEN: &str = "https://github.com/acme/shop/pull/71";
/// What the page never shows here: a task, a row of another, a pull request and a decision.
pub(crate) const LIST: &str = r#"unnamed = ["T-0008", "T-0004/Prices", "https://github.com/acme/shop/pull/70", "T-0008/P-0012"]"#;

/// The judge over the list of a build, for a store that holds T-0004's row Prices, and T-0008's decision and pull
/// request [`HIDDEN`].
pub(crate) struct Listed(pub(crate) Build);

impl Screens for Listed {
    fn screen(&self) -> Result<Arc<PageScreen>, Refusal> {
        let prices = Stored {
            rows: ["Prices".to_owned()].into(),
            ..Stored::default()
        };
        let hidden = Stored {
            prs: vec![HIDDEN.parse().expect("a link")],
            decisions: ["P-0012".parse().expect("a decision")].into(),
            ..Stored::default()
        };
        let stored = [("T-0004", prices), ("T-0008", hidden)];
        let stored = stored
            .map(|(task, held)| (task.parse().expect("a task"), held))
            .into();
        let approvals = Config::load(&Build::compiled())
            .expect("the settings")
            .approvals;
        Ok(Arc::new(PageList::of(&self.0)?.screen(&stored, approvals)?))
    }
}

/// The questions asked in the tasks.
#[derive(Default)]
pub(crate) struct Asked(Mutex<Vec<(TaskId, Raised)>>);

impl Asked {
    /// `raised` is asked in `task`.
    pub(crate) fn add(&self, task: &str, raised: Raised) {
        let task = task.parse().expect("a task");
        self.0.lock().expect("the questions").push((task, raised));
    }
}

impl TellsQuestions for Asked {
    fn of(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        let asked = self.0.lock().expect("the questions");
        let own = asked.iter().filter(|(task, _)| tasks.contains(task));
        Ok(own.cloned().collect())
    }
}

/// The task logs of a company, its list, and the route over both.
pub(crate) struct Page {
    pub(crate) home: TempDir,
    pub(crate) questions: Arc<Asked>,
    pub(crate) movers: Arc<FoundLast>,
    pub(crate) days: Days,
    pub(crate) sizes: Arc<Counted>,
}

/// How much requests change, as a test has GitHub tell it.
#[derive(Default)]
pub(crate) struct Counted(Mutex<BTreeMap<PullRequestRef, Size>>);

impl Counted {
    /// Has GitHub tell that the request at `url` changes `size`.
    pub(crate) fn tells(&self, url: &str, size: Size) {
        let pr = url.parse().expect("a link");
        self.0.lock().expect("an unpoisoned map").insert(pr, size);
    }
}

impl Sizes for Counted {
    fn size(&self, pr: &PullRequestRef) -> Option<Size> {
        self.0.lock().expect("an unpoisoned map").get(pr).copied()
    }
}

impl Page {
    /// A company whose manager opened T-0001 and the listed T-0008, which links [`HIDDEN`].
    pub(crate) fn open() -> Page {
        let page = Page::unlisted();
        fs::write(page.home.path().join("build/page.toml"), LIST).expect("a list");
        page
    }

    /// The same without a list.
    fn unlisted() -> Page {
        let home = tempfile::tempdir().expect("a folder");
        let build = home.path().join("build");
        fs::create_dir(&build).expect("a build folder");
        fs::write(build.join("projects.toml"), "shop = [\"acme/shop\"]\n")
            .expect("the projects");
        let routing = Build::compiled()
            .text("routing.toml")
            .expect("the routing table");
        fs::write(build.join("routing.toml"), routing).expect("the routing table");
        let store = Arc::new(Store::folder(home.path().join("tasks")));
        let page = Page {
            days: Days {
                staff: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
                screens: Arc::new(Listed(Build::at(build))),
            },
            home,
            questions: Arc::default(),
            sizes: Arc::default(),
            movers: Arc::new(FoundLast::of(None)),
        };
        for task in ["T-0001", "T-0008"] {
            page.log(task, 0, "local_manager", created());
            page.log(
                task,
                0,
                "local_manager",
                assigned("manager", "local_manager", "manager"),
            );
            page.log(
                task,
                0,
                "local_manager",
                assigned("developer", "local_dev", "dev-1"),
            );
        }
        page.log("T-0008", 1, "local_dev", linked(HIDDEN));
        page
    }

    /// `body` in the log of `task`, by `session`, `second` seconds into the day.
    pub(crate) fn log(&self, task: &str, second: u32, session: &str, body: Body) {
        let event = Event {
            at: at(second),
            session: session.into(),
            body,
        };
        self.line(task, &event.to_json().expect("a line"));
    }

    pub(crate) fn line(&self, task: &str, line: &str) {
        let folder = self.home.path().join("tasks").join(task);
        fs::create_dir_all(&folder).expect("a task's folder");
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join(CURRENT));
        writeln!(log.expect("the log"), "{line}").expect("a line in the log");
    }

    fn ask(&self, ask: Ask) -> Day {
        self.days.serve(ask).expect("an answer")
    }
}

/// The moment `second` seconds into the day.
pub(crate) fn at(second: u32) -> At {
    let (day, hour) = (18 + second / 86400, second / 3600 % 24);
    let (minute, second) = (second / 60 % 60, second % 60);
    let text = format!("2026-12-{day}T{hour:02}:{minute:02}:{second:02}+00:00");
    text.parse().expect("a moment")
}

fn since(second: u32) -> Ask {
    Ask {
        task: None,
        since: Some(at(second)),
    }
}

pub(crate) fn created() -> Body {
    Created {
        title: "Shop".into(),
        repos: vec!["acme/shop".into()],
        differs: None,
    }
    .into()
}

pub(crate) fn settled(url: &str, state: PrState) -> Body {
    PrSettled {
        url: pull(url).into(),
        state,
    }
    .into()
}

pub(crate) fn taken(row: &str) -> Body {
    Taken {
        role: "developer".into(),
        member: "local_dev".into(),
        name: "dev-1".into(),
        row: row.into(),
        repos: Vec::new(),
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    }
    .into()
}

pub(crate) fn blocker(what: &str, options: &[&str]) -> Blocker {
    Blocker {
        id: "B1".into(),
        role: "developer".into(),
        what: what.into(),
        to: "team-lead".into(),
        options: options.iter().map(|&option| option.into()).collect(),
        recommend: String::new(),
        details: None,
    }
}

pub(crate) fn resolved(decision: &str) -> Body {
    Resolved {
        blocker: "B1".into(),
        decision: decision.into(),
    }
    .into()
}

pub(crate) fn verdict(on: &str) -> Verdict {
    Verdict {
        subject: subject(on).into(),
        sha: None,
        role: "developer".into(),
        decision: Decision::Changes,
        checks: Vec::new(),
        note: String::new(),
        required: Default::default(),
        name: String::new(),
        base_sha: None,
        findings: Vec::new(),
        read: None,
        since_base: None,
        since: None,
        since_bytes: 0,
        unled: false,
        beside: None,
        lifts: BTreeMap::new(),
        judged: Vec::new(),
        answered: Vec::new(),
        back: Vec::new(),
        act: None,
        taken: None,
        rounds: Vec::new(),
        from_summary: false,
    }
}

/// Each kind the page draws comes with its own fields, oldest first over the tasks, by the member's name; a kind it
/// draws nowhere stays out. Break: no sort, and T-0002's step comes after T-0001's later one.
#[test]
fn each_event_comes_once_oldest_first_with_its_member_s_name() {
    let page = Page::open();
    page.log("T-0001", 1, "local_dev", taken("Cart"));
    page.log("T-0001", 3, "local_dev", linked(OPEN));
    page.log(
        "T-0001",
        4,
        "local_dev",
        ReposAdded { repos: Vec::new() }.into(),
    );
    page.log("T-0001", 5, "local_gone", verdict(OPEN).into());
    page.log(
        "T-0001",
        6,
        "local_dev",
        blocker("Which colour?", &["red", "blue"]).into(),
    );
    page.log("T-0001", 7, "local_manager", resolved("red"));
    page.log("T-0001", 8, "local_dev", settled(OPEN, PrState::Merged));
    page.log(
        "T-0001",
        9,
        "local_manager",
        Moved {
            to: Orbit::Now,
            word: None,
        }
        .into(),
    );
    let moved = RowMoved {
        row: "Cart".into(),
        to: Some(Orbit::Later),
        word: None,
    };
    page.log("T-0001", 10, "local_manager", moved.into());
    page.log("T-0002", 0, "local_manager", created());
    page.log("T-0002", 2, "local_manager", step(Step::Execution, ""));
    // T-0002 does not link it: a row's change went into it, and T-0001 tells of the merge.
    page.log("T-0002", 8, "local_dev", settled(OPEN, PrState::Merged));

    let day = page.ask(since(1));

    let happened = |second, task: &str, by: Option<&str>, did| Happened {
        at: at(second),
        task: task.parse().expect("a task"),
        by: by.map(|name| name.parse().expect("a name")),
        did,
    };
    let screen = page.days.screens.screen().expect("the judge");
    let line = |text: &str| Line::of(text, &screen, &[]).expect("a line");
    let pr = || OPEN.parse().expect("a link");
    let expected = [
        happened(
            1,
            "T-0001",
            Some("dev-1"),
            Did::Taken {
                row: Some(line("Cart")),
            },
        ),
        happened(
            2,
            "T-0002",
            Some("manager"),
            Did::Stepped {
                step: Some(line("execution")),
            },
        ),
        happened(3, "T-0001", Some("dev-1"), Did::Linked { pr: pr() }),
        happened(
            5,
            "T-0001",
            None,
            Did::Judged {
                pr: Some(pr()),
                decision: Decision::Changes,
            },
        ),
        happened(
            6,
            "T-0001",
            Some("dev-1"),
            Did::Blocked {
                to: Some(line("team-lead")),
            },
        ),
        happened(7, "T-0001", Some("manager"), Did::Resolved),
        happened(
            8,
            "T-0001",
            Some("dev-1"),
            Did::Settled {
                pr: pr(),
                state: PrState::Merged,
            },
        ),
        happened(9, "T-0001", Some("manager"), Did::Moved { to: Orbit::Now }),
        happened(
            10,
            "T-0001",
            Some("manager"),
            Did::RowMoved {
                row: Some(line("Cart")),
                to: Some(Orbit::Later),
            },
        ),
    ];
    assert_eq!(day.events, expected);
    assert_eq!((day.next, day.unread), (None, 0));
    let titles =
        ["T-0001", "T-0002"].map(|task| (task.parse().expect("a task"), line("Shop")));
    assert_eq!(day.titles, titles.into());
}

/// The day names a numbered change by the request that shows it, whichever name a record holds, and not one whose request
/// the page never shows. Breaks: take the link from the record alone, and none of the last three is told; tell no request
/// that shows a change opened before it, and the first is not; or judge the words
/// of a record by its number, and the second request shows.
#[test]
fn a_change_with_a_number_is_told_by_its_request() {
    let page = Page::open();
    let listed = "https://github.com/acme/shop/pull/70";
    let writes = |task: &str, url: &str| {
        for body in numbered(url) {
            page.log(task, 1, "local_dev", body);
        }
        let name = || ChangeName::from(ChangeId::after(0));
        let link = PrLinked {
            url: name().into(),
            author: String::new(),
        };
        let end = PrSettled {
            url: name().into(),
            state: PrState::Merged,
        };
        page.log(task, 2, "local_dev", link.into());
        page.log(task, 3, "local_gone", verdict("C-0001").into());
        page.log(task, 4, "local_dev", end.into());
    };
    writes("T-0001", OPEN);
    page.log("T-0004", 0, "local_manager", created());
    writes("T-0004", listed);

    let day = page.ask(since(1));

    let told: Vec<(&str, &Did)> = day
        .events
        .iter()
        .map(|event| (event.task.as_str(), &event.did))
        .collect();
    let pr = || pull(OPEN);
    let expected = [
        Did::Linked { pr: pr() },
        Did::Linked { pr: pr() },
        Did::Judged {
            pr: Some(pr()),
            decision: Decision::Changes,
        },
        Did::Settled {
            pr: pr(),
            state: PrState::Merged,
        },
    ];
    assert_eq!(told, expected.each_ref().map(|did| ("T-0001", did)));
}

/// The answer crosses the socket and comes back the same, each event's fields on one level. Break: two fields of one
/// name in [`Happened`] and [`Did`].
#[test]
fn an_answer_reads_back_as_it_was_written() {
    let page = Page::open();
    page.log("T-0001", 1, "local_dev", linked(OPEN));
    page.log("T-0001", 2, "local_dev", verdict("route").into());

    let day = page.ask(since(0));

    let text = serde_json::to_string(&day).expect("JSON");
    assert_eq!(serde_json::from_str::<Day>(&text).expect("the answer"), day);
    assert!(
        text.contains(r#""by":"dev-1","kind":"linked","pr":"#),
        "{text}"
    );
}

/// A listed task's own events, one of another task that links its pull request, and one that names a listed thing in
/// any field all stay out; the event beside each of them stays. Break: judge the fields the answer holds alone, and
/// the verdict's note, its finding and the blocker's option go through; or take a title unread.
#[test]
fn no_event_names_what_the_page_never_shows() {
    let page = Page::open();
    let noted = Verdict {
        note: "as in t-8".into(),
        ..verdict(OPEN)
    };
    let found = Verdict {
        findings: vec![Tags {
            place: "src/lib.rs:4".into(),
            severity: None,
            mend: None,
            goes_out: None,
            trigger: Trigger::Realistic,
            fix: Fix::Small,
            rule: "P-0012".into(),
            text: String::new(),
        }],
        ..verdict(OPEN)
    };
    let details = Details {
        task: None,
        step: String::new(),
        why: String::new(),
        act: Vec::new(),
        because: String::new(),
        choices: Vec::new(),
        takes: String::new(),
        by: None,
        undo: String::new(),
        holds: vec!["T-0008/Till".parse().expect("a hold")],
        his: None,
    };
    let detailed = Blocker {
        details: Some(details),
        ..blocker("Which?", &[])
    };
    page.log("T-0004", 0, "local_manager", created());
    let hidden = [
        ("T-0008", step(Step::Execution, "")),
        ("T-0001", linked(HIDDEN)),
        (
            "T-0001",
            settled("https://github.com/acme/shop/pull/70", PrState::Merged),
        ),
        ("T-0001", noted.into()),
        ("T-0001", found.into()),
        (
            "T-0001",
            blocker("Which?", &["as T-0008 does", "none"]).into(),
        ),
        ("T-0001", detailed.into()),
        ("T-0001", resolved("by P-0012")),
        ("T-0001", step(Step::Execution, "after #70")),
        ("T-0001", step(Step::Execution, "T\u{200b}-0008 waits")),
        ("T-0004", taken("Prices")),
    ];
    for (task, body) in hidden {
        page.log(task, 1, "local_dev", body);
    }
    let named = Created {
        title: "After T-0008".into(),
        repos: Vec::new(),
        differs: None,
    };
    page.log("T-0005", 0, "local_manager", named.into());
    page.log("T-0005", 2, "local_dev", taken("Till"));
    page.log("T-0001", 2, "local_dev", taken("Prices"));
    page.log("T-0004", 2, "local_dev", taken("Cart"));
    page.log("T-0001", 2, "local_dev", verdict(OPEN).into());
    let day = page.ask(since(1));
    let shown = day.events;
    let seconds: Vec<At> = shown.iter().map(|event| event.at).collect();
    assert_eq!(seconds, [at(2); 4], "{shown:?}");
    let titled: Vec<&str> = day.titles.keys().map(|task| task.as_str()).collect();
    assert_eq!(titled, ["T-0001", "T-0004"]);
}

/// Asked by its id, a listed task answers as one that does not exist, and another answers with its own events alone.
/// Break: refuse a listed task, and its reader learns that there is one.
#[test]
fn one_task_answers_with_its_own_events_and_a_listed_one_with_none() {
    let page = Page::open();
    page.log("T-0002", 0, "local_manager", created());
    let of = |task: &str| {
        page.ask(Ask {
            task: Some(task.parse().expect("a task")),
            since: None,
        })
    };

    assert_eq!(of("T-0001").events.len(), 3);
    assert_eq!(of("T-0002").events.len(), 1);
    assert_eq!(of("T-0008"), of("T-9999"));
}

/// Without the list, or with one that does not read, the route refuses. Break: take a missing file for an empty list.
#[test]
fn no_list_no_answer() {
    let page = Page::unlisted();
    assert!(page.days.serve(Ask::default()).is_err());

    fs::write(
        page.home.path().join("build/page.toml"),
        r#"unnamed = ["T-8"]"#,
    )
    .expect("a list");
    assert!(page.days.serve(Ask::default()).is_err());

    fs::write(page.home.path().join("build/page.toml"), LIST).expect("a list");
    assert!(page.days.serve(Ask::default()).is_ok());
}

/// More events than one answer holds come in several, each once: an answer ends where a moment does. Break: cut at
/// [`DayRoute::MOST`] sharp, and the last moment's events come twice.
#[test]
fn a_long_day_comes_in_answers_that_share_no_event() {
    let page = Page::open();
    let rows = DayRoute::MOST + 5;
    for row in 0..rows {
        let second = u32::try_from(1 + row / 3).expect("a second");
        page.log("T-0001", second, "local_dev", taken(&format!("R{row}")));
    }

    let first = page.ask(since(1));
    let next = first.next.expect("a second answer");
    let second = page.ask(Ask {
        task: None,
        since: Some(next),
    });

    assert!(first.events.len() >= DayRoute::MOST);
    assert_eq!(second.next, None);
    let told = first.events.into_iter().chain(second.events);
    let told: Vec<String> = told
        .map(|event| match event.did {
            Did::Taken { row: Some(row) } => row.to_string(),
            other => panic!("{other:?}"),
        })
        .collect();
    let want: Vec<String> = (0..rows).map(|row| format!("R{row}")).collect();
    assert_eq!(told, want);
}

/// A log that does not read is counted, and the other tasks still answer; a listed task's is not even counted. Break:
/// leave [`Day::unread`] at none.
#[test]
fn a_log_that_does_not_read_is_counted() {
    let page = Page::open();
    page.line("T-0003", "no event");
    page.line("T-0008", "no event");

    let day = page.ask(Ask::default());

    assert_eq!(day.unread, 1);
    assert_eq!(day.events.len(), 3);
}

/// A member's name is a field too: one named after a listed task shows in no event it wrote, nor where another
/// task assigned it by its session alone. Break: judge the event's own texts alone.
#[test]
fn a_member_named_after_a_listed_task_shows_nowhere() {
    let page = Page::open();
    page.log(
        "T-0001",
        1,
        "local_manager",
        assigned("developer", "local_fix", "t8-fix"),
    );
    page.log("T-0001", 2, "local_fix", step(Step::Execution, ""));
    page.log("T-0002", 0, "local_manager", created());
    page.log(
        "T-0002",
        3,
        "local_manager",
        assigned("developer", "local_fix", ""),
    );
    page.log("T-0001", 4, "local_dev", linked(OPEN));

    let day = page.ask(since(1));

    let moments: Vec<At> = day.events.iter().map(|event| event.at).collect();
    assert_eq!(moments, [at(4)]);
}
