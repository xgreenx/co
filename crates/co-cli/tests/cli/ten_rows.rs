//! A task of ten rows from its written plan to its close, through the commands of its members, the duty that offers
//! rows and what GitHub tells: how each row stands after each act and who is offered it, with nobody typing a state.

use std::fs;
use std::sync::Arc;

use co_cli::cmd::daemon::Daemon;
use co_cli::cmd::offer::LiveOffers;
use co_core::daemon::{Request, Route as _};
use co_core::{At, Body, Build, Home, Left, MemberName, PrLinked, PrRow, PrSettled, PrState, TaskId};
use co_fixtures::store::git;
use co_fixtures::tasks::{TaskFolder, pull, session};
use co_fixtures::{member_name, pr};
use co_messages::envelope::{Outgoing, Recipient, SendRoute, SentTo, StandsRoute};
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::questions::{Asked, Ended, How, Question};
use co_messages::messages::record::Record;
use co_messages::messages::room::Room;
use co_messages::msg::decisions::DecisionsRoute;
use co_messages::question::{AnswerRoute, Answered, Answering, AskRoute, Asking, Placed, RaisedRoute, Reply};
use co_messages::queue::Item;
use co_review::next_piece::{GivenPiece, PieceRoute};
use co_store::Waits;
use co_store::log::LogRow as _;
use co_store::raised::TellsQuestions as _;
use co_store::roster::{Change, FOLDER};
use co_store::store::StoreError;
use co_store::task::{TaskFile, Tasks as _};
use co_watch::duty::Duty as _;
use co_watch::resolved::{Resolved, ResolvedTold};
use co_watch::rowfree::TakesBack as _;
use jiff::Timestamp;
use serde::Deserialize;
use serde::de::IgnoredAny;
use tempfile::TempDir;

use crate::member::Member;
use crate::ran::{Ran, short_home};
use crate::stand_in::{Answer, StandIn};

/// The request of the row `Page`, for whose merge `Wire` waits.
const REQUEST: &str = pr!(21);

/// The plan as its lead writes it, the one time that anybody writes it: rows of three roles, one that waits for two
/// rows, one for a merge, one kept for a member and one meant for another.
const ROWS: [(&str, &str, &str); 10] = [
    ("Shape", "free (architect)", ""),
    ("Store", "free (developer)", ""),
    ("Fee", "free (developer)", ""),
    ("Clean", "free (developer)", ""),
    ("Page", "free (developer)", "Shape"),
    ("Docs", "free (developer)", "Shape, Store"),
    ("Wire", "free (developer)", REQUEST),
    ("Names", "only dev-1", "Page"),
    ("Check", "dev-2", "Fee"),
    ("Release", "free (release-operator)", "Names, Docs, Wire"),
];

/// Of the states that a command should write, those that `co plan` still takes from the plan's writer. Whoever builds that
/// takes them out.
const STILL_TYPED: [&str; 2] = ["done", "dropped"];

/// What a route is asked.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Message(Outgoing),
    Question(Box<Asking>),
    Answer(Answering),
    Tasks(Vec<TaskId>),
    Other(IgnoredAny),
}

/// The task, its members and the duty that offers its rows.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    task: String,
    duty: Resolved<LiveOffers>,
    told: ResolvedTold,
    /// How each row stood after the last act.
    stood: Vec<String>,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = short_home();
        git(folder.suite().root(), &["init", "-q", "-b", "tasks"]);
        fs::write(folder.root().join(".git"), "gitdir: ../.git\n").expect("the store's link to its repository");
        let build = Build::compiled();
        let daemon = Daemon::at(&build, Home::at(home.path()), Some(folder.root().to_owned())).expect("a daemon");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started = "2026-12-17T10:00:00+00:00".parse().expect("a moment");
        let mailroom = Mailroom::start(&home.path().join("messages"), &history, started).expect("a mailroom");
        let room = Arc::new(Room::of(mailroom));
        let kept = Arc::new(KeptStaff::of(Arc::clone(folder.shared().reading())));
        let mut case = Case {
            duty: daemon.resolved(&room, &kept),
            told: ResolvedTold::default(),
            stood: Vec::new(),
            folder,
            home,
            task,
        };
        case.serve(room);
        for (name, role) in [
            ("dev-1", "developer"),
            ("dev-2", "developer"),
            ("dev-3", "developer"),
            ("arch-1", "architect"),
            ("rel-1", "release-operator"),
        ] {
            case.hire(name, role);
        }
        case.commits();
        case.told();
        case
    }

    /// Answers the members' commands as the daemon does: a question and its answer go into `room`, which the duty reads.
    fn serve(&self, room: Arc<Room>) {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        stand_in.serve(
            move |asked: Request<Option<Written>>| match (asked.route.as_str(), asked.ask) {
                (SendRoute::NAME, Some(Written::Message(outgoing))) => Answer::of(&sent(&outgoing)),
                (AskRoute::NAME, Some(Written::Question(asking))) => Answer::of(&ask(&room, *asking)),
                (AnswerRoute::NAME, Some(Written::Answer(answering))) => Answer::of(&answer(&room, answering)),
                (RaisedRoute::NAME, Some(Written::Tasks(tasks))) => {
                    Answer::of(&(*room).of(&tasks).expect("its questions"))
                }
                (DecisionsRoute::NAME | StandsRoute::NAME, _) => Answer::of(&None::<String>),
                (PieceRoute::NAME, _) => Answer::of(&None::<GivenPiece>),
                _ => Answer::of(&Vec::<Item>::new()),
            },
        );
    }

    fn hire(&self, name: &str, role: &str) {
        self.staff(&Change::Hired {
            at: moment(),
            session: format!("local_{name}"),
            name: name.to_owned(),
            role: role.to_owned(),
            harness: "claude".to_owned(),
        });
    }

    /// Writes `change` into the staff's log.
    fn staff(&self, change: &Change) {
        let line = change.line().expect("a roster line");
        let written = self
            .folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line]));
        written.expect("the staff's log");
        self.commits();
    }

    /// `co <args>` run by the member `name`.
    fn run(&self, name: &str, args: &[&str], input: &str) -> Ran {
        Member {
            home: self.home.path(),
            store: self.folder.root(),
            session: &format!("local_{name}"),
        }
        .co(&format!("claude-{name}"), args, input)
    }

    /// The same, which must succeed.
    fn co(&self, name: &str, args: &[&str]) {
        let ran = self.run(name, args, "");
        assert_eq!(ran.code, Some(0), "{name}: co {args:?}\n{}{}", ran.out, ran.err);
    }

    /// `co plan` run by the task's lead with `text` for the plan.
    fn plans(&self, text: &str) -> Ran {
        let base = self.home.path().join("base.md");
        let stands = self.folder.store().text(&self.task, TaskFile::Plan);
        fs::write(&base, stands.expect("the plan")).expect("a base");
        let base = base.display().to_string();
        let args = ["plan", &self.task, "plan.md", "--body-file", "-", "--base-file", &base];
        self.run("team-lead", &args, text)
    }

    fn takes(&self, name: &str, row: &str) {
        self.co(name, &["take", &self.task, row]);
    }

    /// `name` ends `row` with a report, which stands outside the store.
    fn finishes(&self, name: &str, row: &str) {
        let report = self.home.path().join("report.md");
        fs::write(&report, "what was found\n").expect("a report");
        self.co(
            name,
            &["finish", &self.task, row, "--result", &report.display().to_string()],
        );
    }

    /// What the watcher and `co pr link` write into the task's log, as `name`.
    fn writes(&self, name: &str, body: impl Into<Body>) {
        let written = self
            .folder
            .append(&self.task, &session(&format!("local_{name}")), body.into(), None);
        written.expect("an event");
    }

    /// Commits what the members wrote, as each write of a company's store does.
    fn commits(&self) {
        git(self.folder.root(), &["add", "-A"]);
        git(
            self.folder.root(),
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                &format!("{}: plan.md", self.task),
            ],
        );
    }

    /// How each row stands now, as `co` works it out.
    fn stands(&self) -> Vec<String> {
        let reading = self.folder.shared().reading();
        let tasks = reading.tasks().expect("the tasks").tasks;
        let id: TaskId = self.task.parse().expect("an id");
        let questions = (*self.duty.room).of(&[id]).expect("its questions");
        let waits = Waits::of(
            &tasks,
            |id| reading.text(id, TaskFile::Plan),
            Timestamp::now(),
            &questions,
        );
        let waits = waits.expect("the plans");
        let rows = waits.rows(&self.task).iter();
        rows.map(|row| format!("{} {}", row.id(), waits.state(&self.task, row)))
            .collect()
    }

    /// Whom the next pass of the duty tells what about which row.
    fn told(&mut self) -> Vec<String> {
        let tells = self.duty.pass(&mut self.told, Timestamp::now()).expect("a pass");
        tells
            .into_iter()
            .map(|tell| {
                let name = tell.address.trim_start_matches("local_");
                let row = |says: &str| {
                    let before = tell.text.lines().next()?.split_once(says)?.0;
                    Some(before.rsplit(' ').next()?.trim_matches('`').to_owned())
                };
                let news = [
                    (" is free for a ", "may take"),
                    (" waits for nothing now: go on", "goes on with"),
                    (" is done, says ", "hears the end of"),
                    (" is linked in no task", "hears of the unknown"),
                ];
                let told = news
                    .iter()
                    .find_map(|(says, what)| Some(format!("{name} {what} {}", row(says)?)));
                told.unwrap_or_else(|| format!("{name}: {}", tell.text))
            })
            .collect()
    }

    /// Checks what the last act changed: the rows that stand otherwise now, then who was told what.
    #[track_caller]
    fn then(&mut self, expected: &[&str]) {
        self.commits();
        let (now, told) = (self.stands(), self.told());
        let changed = now.iter().filter(|line| !self.stood.contains(line));
        let lines: Vec<&String> = changed.chain(&told).collect();
        assert_eq!(lines, expected);
        self.stood = now;
    }
}

fn moment() -> At {
    "2026-12-17T10:00:00+00:00".parse().expect("a moment")
}

/// What the daemon answers a sent message.
fn sent(outgoing: &Outgoing) -> SentTo {
    let name = outgoing.address.replace("local_", "");
    SentTo {
        id: "M-0001".parse().expect("an id"),
        to: vec![Recipient {
            name: member_name(&name),
            session: outgoing.address.parse().expect("a session"),
            rang: true,
            due: None,
            deaf: None,
        }],
        unopened: Vec::new(),
        passed_over: Vec::new(),
        question: None,
        line: None,
    }
}

/// Puts dev-2's question to the task's lead.
fn ask(room: &Room, asking: Asking) -> Placed {
    let question = Question {
        id: "Q-0001".parse().expect("an id"),
        at: Timestamp::now().into(),
        asker: "local_dev-2".to_owned(),
        about: asking.about,
        what: asking.what,
        why: asking.why,
        choices: asking.choices,
        recommend: asking.recommend,
        because: asking.because.unwrap_or_default(),
        blocks: asking.blocks,
        needs: asking.needs,
        told: asking.told,
    };
    let id = question.id;
    let asked = Asked {
        question,
        to: "team-lead".to_owned(),
        ask: "M-0001".parse().expect("an id"),
    };
    room.add(vec![Record::QuestionAsked(asked)]).expect("the question");
    Placed {
        id,
        to: "team-lead".to_owned(),
        members: vec![member_name("dry-team-lead")],
        item: None,
    }
}

fn answer(room: &Room, answering: Answering) -> Answered {
    let Reply::Answer { words, strike } = answering.act else {
        panic!("no answer: {:?}", answering.act);
    };
    let ended = Ended {
        id: answering.id,
        by: "local_team-lead".to_owned(),
        at: Timestamp::now().into(),
        how: How::Answered { words, struck: strike },
    };
    room.add(vec![Record::QuestionEnded(ended)]).expect("the answer");
    Answered::Ended {
        heard: Vec::<MemberName>::new(),
        nobody: Vec::new(),
    }
}

/// Breaks: offer a row that waits; keep a row for the member who is gone; hold a row past the answer or the merge it waits
/// for; or let `co finish` tell nobody.
#[test]
fn ten_rows_go_from_written_to_closed_and_nobody_types_a_state() {
    let mut case = Case::new();
    let task = case.task.clone();

    let rows = ROWS.map(|(row, owner, after)| format!("| {row}: its part | {owner} | {after} | open |\n"));
    let plan = format!("| task | owner | after | state |\n|---|---|---|---|\n{}", rows.concat());
    let ran = case.plans(&plan);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    case.then(&[
        "Shape is ready for free (architect)",
        "Store is ready for free (developer)",
        "Fee is ready for free (developer)",
        "Clean is ready for free (developer)",
        "Page waits for `Shape`",
        "Docs waits for `Shape`, `Store`",
        "Wire waits for `https://github.com/ada/company/pull/21` (linked in no task)",
        "Names waits for `Page`",
        "Check waits for `Fee`",
        "Release waits for `Names`, `Docs`, `Wire`",
        "arch-1 may take Shape",
        "dev-1 may take Store",
        "dev-2 may take Store",
        "dev-3 may take Store",
        "dev-1 may take Fee",
        "dev-2 may take Fee",
        "dev-3 may take Fee",
        "dev-1 may take Clean",
        "dev-2 may take Clean",
        "dev-3 may take Clean",
        "manager hears of the unknown https://github.com/ada/company/pull/21",
    ]);

    let typed = ["done", "dropped", "in review", "waiting"].into_iter().filter(|state| {
        let typed = plan.replacen("| open |", &format!("| {state} |"), 1);
        let taken = case.plans(&typed).code == Some(0);
        assert!(
            !taken || case.plans(&plan).code == Some(0),
            "{state}: the plan is not put back"
        );
        taken
    });
    assert_eq!(typed.collect::<Vec<_>>(), STILL_TYPED);

    let early = case.run("dev-1", &["take", &task, "Page"], "");
    assert_ne!(early.code, Some(0), "a row that waits was taken: {}", early.out);
    case.takes("arch-1", "Shape");
    case.takes("dev-1", "Store");
    case.takes("dev-2", "Fee");
    case.takes("dev-3", "Clean");
    case.then(&[
        "Shape is taken by arch-1",
        "Store is taken by dev-1",
        "Fee is taken by dev-2",
        "Clean is taken by dev-3",
    ]);

    let row = format!("{task}/Fee");
    case.co(
        "dev-2",
        &[
            "leave",
            &row,
            "May the fee be zero?",
            "--why",
            "Two readings.",
            "--choice",
            "yes: It is zero.",
            "--choice",
            "no: It stays.",
            "--no-clone",
            "--done",
            "nothing",
            "--left",
            "all",
            "--tried",
            "nothing",
            "--known",
            "nothing",
            "--changes",
            "what is written",
        ],
    );
    case.then(&["Fee waits for `Q-0001`"]);

    case.finishes("arch-1", "Shape");
    case.then(&[
        "Shape is done",
        "Page is ready for free (developer)",
        "Docs waits for `Store`",
        "dev-2 may take Page",
        "manager hears the end of Shape",
    ]);

    case.takes("dev-2", "Page");
    let url = pull(REQUEST);
    let author = String::new();
    case.writes(
        "dev-2",
        PrLinked {
            url: url.clone(),
            author,
        },
    );
    case.writes(
        "dev-2",
        PrRow {
            url: url.clone(),
            row: "Page".to_owned(),
        },
    );
    case.then(&[
        "Page is in review in https://github.com/ada/company/pull/21",
        "Wire waits for `https://github.com/ada/company/pull/21`",
    ]);

    case.writes(
        "dev-2",
        PrSettled {
            url,
            state: PrState::Merged,
        },
    );
    case.then(&["Page is taken by dev-2", "Wire is ready for free (developer)"]);

    case.co("dev-2", &["finish", &task, "Page"]);
    case.then(&[
        "Page is done",
        "Names is ready for only dev-1",
        "dev-1 goes on with Names",
        "dev-2 may take Wire",
        "manager hears the end of Page",
    ]);

    case.staff(&Change::Fired {
        at: moment(),
        name: "dev-3".to_owned(),
    });
    let left = Left {
        name: "dev-3".to_owned(),
        row: "Clean".to_owned(),
        waits: Vec::new(),
        branch: None,
        done: "unknown".to_owned(),
        left: "unknown".to_owned(),
        tried: "unknown".to_owned(),
        known: "unknown".to_owned(),
        changes: "nothing".to_owned(),
        because: Some("dev-3 left the staff".to_owned()),
    };
    let id: TaskId = task.parse().expect("an id");
    let taken = case
        .folder
        .store()
        .load(&task)
        .expect("the task")
        .row_takes
        .get("Clean")
        .map(|take| take.at);
    case.duty
        .offers
        .looks
        .take_back(&id, taken, left)
        .expect("the row back");
    case.then(&["Clean is ready for free (developer)", "dev-2 may take Clean"]);

    case.co("team-lead", &["answer", "Q-0001", "yes"]);
    case.then(&["Fee is ready for free (developer)", "dev-2 may take Fee"]);

    case.finishes("dev-1", "Store");
    case.then(&[
        "Store is done",
        "Docs is ready for free (developer)",
        "dev-2 may take Docs",
        "manager hears the end of Store",
    ]);

    let last: [(&str, &str, &[&str]); 7] = [
        (
            "dev-2",
            "Fee",
            &["Check is ready for dev-2", "dev-2 goes on with Check"],
        ),
        ("dev-1", "Names", &["Release waits for `Docs`, `Wire`"]),
        ("dev-2", "Check", &[]),
        ("dev-1", "Docs", &["Release waits for `Wire`"]),
        (
            "dev-2",
            "Wire",
            &["Release is ready for free (release-operator)", "rel-1 may take Release"],
        ),
        ("dev-1", "Clean", &[]),
        ("rel-1", "Release", &[]),
    ];
    for (name, row, then) in last {
        case.takes(name, row);
        case.finishes(name, row);
        let (done, heard) = (format!("{row} is done"), format!("manager hears the end of {row}"));
        case.then(&[&[done.as_str()], then, &[heard.as_str()]].concat());
    }
    for step in ["knowledge", "learning", "done"] {
        case.co("manager", &["step", &task, step, "--note", "all ten rows are done"]);
    }
    case.then(&[]);
}
