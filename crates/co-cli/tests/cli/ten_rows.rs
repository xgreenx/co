//! A task of ten rows from its written plan to its close, through the commands of its members, the duty that offers
//! rows and what GitHub tells: how each row stands after each act, who is offered it and what whoever ended one starts
//! next, with nobody typing a state.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    os::unix::fs::symlink,
    path::Path,
    sync::Arc,
};

use co_cli::cmd::{
    daemon::{
        Daemon,
        moving::{
            Moving,
            OwnMoves,
        },
        own_runs::OwnRuns,
    },
    offer::LiveOffers,
};
use co_core::{
    At,
    Body,
    Build,
    Home,
    Left,
    MemberName,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    TaskId,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::{
    member_name,
    pr,
    store::git,
    tasks::{
        TaskFolder,
        pull,
        session,
    },
};
use co_messages::{
    answer::{
        Answer as Answers,
        Identify as _,
    },
    envelope::{
        Outgoing,
        Recipient,
        SendRoute,
        SentTo,
        StandsRoute,
    },
    members::KeptStaff,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        questions::{
            Asked,
            Ended,
            How,
            Question,
        },
        record::{
            Record,
            Sent as Logged,
        },
        room::Room,
    },
    msg::decisions::DecisionsRoute,
    question::{
        AnswerRoute,
        Answered,
        Answering,
        AskRoute,
        Asking,
        Placed,
        RaisedRoute,
        Reply,
    },
    queue::Item,
};
use co_review::{
    at_rest::{
        Moves,
        MovesRoute,
    },
    next_piece::{
        GivenPiece,
        Looking,
        OnTheWay,
        PieceAsk,
        PieceRoute,
    },
};
use co_store::{
    Waits,
    log::LogRow as _,
    order::Subtask,
    raised::TellsQuestions as _,
    roster::{
        Began,
        Change,
        FOLDER,
        Rest,
        Roster,
    },
    store::StoreError,
    task::{
        TaskFile,
        Tasks as _,
    },
};
use co_watch::{
    duty::Duty as _,
    resolved::{
        Resolved,
        ResolvedTold,
    },
    rowfree::TakesBack as _,
    waitends::Staying as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use tempfile::TempDir;

use crate::{
    member::Member,
    ran::{
        Ran,
        short_home,
    },
    stand_in::{
        Answer,
        StandIn,
    },
    writes::{
        CALLER,
        Seat,
    },
};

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
    /// Who ended a row with that act.
    ended: Option<String>,
}

impl Case {
    fn new() -> Case {
        Case::starting("[]")
    }

    /// The same, where the members that `fresh` names begin an empty conversation once a row of theirs has ended.
    fn starting(fresh: &str) -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = short_home();
        git(folder.suite().root(), &["init", "-q", "-b", "tasks"]);
        fs::write(folder.root().join(".git"), "gitdir: ../.git\n")
            .expect("the store's link to its repository");
        let build = naming(&folder.suite().root().join("build"), fresh);
        let daemon = Daemon::at(
            &build,
            Home::at(home.path()),
            Some(folder.root().to_owned()),
        )
        .expect("a daemon");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started = "2026-12-17T10:00:00+00:00".parse().expect("a moment");
        let mailroom = Mailroom::start(&home.path().join("messages"), &history, started)
            .expect("a mailroom");
        let room = Arc::new(Room::of(mailroom));
        let kept = Arc::new(KeptStaff::of(Arc::clone(folder.shared().reading())));
        let mut case = Case {
            duty: daemon.resolved(&room, &kept),
            told: ResolvedTold::default(),
            stood: Vec::new(),
            ended: None,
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

    /// Answers the members' commands as the daemon does: a question and its answer go into `room`, which the duty reads. Of
    /// what goes on beside its own work, each caller hears dev-1's.
    fn serve(&self, room: Arc<Room>) {
        let moves = OwnMoves {
            store: Arc::clone(self.folder.shared()),
            moving: self.moving(),
        };
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        stand_in.serve(move |asked: Request<Option<Written>>| {
            match (asked.route.as_str(), asked.ask) {
                (SendRoute::NAME, Some(Written::Message(outgoing))) => {
                    Answer::of(&outgoing.sent())
                }
                (AskRoute::NAME, Some(Written::Question(asking))) => {
                    Answer::of(&room.ask(*asking))
                }
                (AnswerRoute::NAME, Some(Written::Answer(answering))) => {
                    Answer::of(&room.answer(answering))
                }
                (RaisedRoute::NAME, Some(Written::Tasks(tasks))) => {
                    Answer::of(&(*room).of(&tasks).expect("its questions"))
                }
                (DecisionsRoute::NAME | StandsRoute::NAME, _) => {
                    Answer::of(&None::<String>)
                }
                (PieceRoute::NAME, _) => Answer::of(&None::<GivenPiece>),
                (MovesRoute::NAME, _) => {
                    let asking = Seat(Some("local_dev-1")).asking(&CALLER);
                    let own = Answers::<MovesRoute>::answer(
                        &moves,
                        &asking.expect("a member"),
                        (),
                    );
                    Answer::of(&own.expect("what goes on beside its work"))
                }
                _ => Answer::of(&Vec::<Item>::new()),
            }
        });
    }

    /// What moves the members' rows on: the asks and the questions of the duty's room, and the runs under the home.
    fn moving(&self) -> Moving {
        Moving {
            room: Arc::clone(&self.duty.room),
            runs: Arc::new(OwnRuns::of(Home::at(self.home.path()))),
        }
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
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]));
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
        assert_eq!(
            ran.code,
            Some(0),
            "{name}: co {args:?}\n{}{}",
            ran.out,
            ran.err
        );
    }

    /// `co plan` run by the task's lead with `text` for the plan.
    fn plans(&self, text: &str) -> Ran {
        let base = self.home.path().join("base.md");
        let stands = self.folder.store().text(&self.task, TaskFile::Plan);
        fs::write(&base, stands.expect("the plan")).expect("a base");
        let base = base.display().to_string();
        let args = [
            "plan",
            &self.task,
            "plan.md",
            "--body-file",
            "-",
            "--base-file",
            &base,
        ];
        self.run("team-lead", &args, text)
    }

    fn takes(&self, name: &str, row: &str) {
        self.co(
            name,
            &[
                "take",
                &self.task,
                row,
                "--alone",
                "each row is another's part",
            ],
        );
    }

    /// Dev-2 asked the task's lead about its row `Fee`, `minutes` ago.
    fn asks_about_fee(&self, minutes: i64) {
        let asking = Asking {
            about: format!("{}/Fee", self.task).parse().expect("a row"),
            what: "May the fee be zero?".to_owned(),
            why: "Two readings.".to_owned(),
            choices: Vec::new(),
            recommend: None,
            because: None,
            topic: None,
            kept_by: None,
            needs: Vec::new(),
            told: Vec::new(),
            owner: None,
            unlike: Vec::new(),
            blocks: false,
        };
        let at = Timestamp::now() - SignedDuration::from_mins(minutes);
        self.duty.room.asked_at(asking, at);
    }

    /// `co finish` of `name` with `results`.
    fn ends(&mut self, name: &str, row: &str, results: &[&str]) {
        self.co(
            name,
            &[&["finish", &self.task, row, "--part", "1=done"], results].concat(),
        );
        self.ended = Some(name.to_owned());
    }

    /// `name` ends `row` with a report, which stands outside the store.
    fn finishes(&mut self, name: &str, row: &str) {
        let report = self.home.path().join("report.md");
        fs::write(&report, "what was found\n").expect("a report");
        self.ends(name, row, &["--result", &report.display().to_string()]);
    }

    /// What the watcher and `co pr link` write into the task's log, as `name`.
    fn writes(&self, name: &str, body: impl Into<Body>) {
        let written = self.folder.append(
            &self.task,
            &session(&format!("local_{name}")),
            body.into(),
            None,
        );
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
        let waits = Waits::of(&tasks, |id| reading.plan(id), &questions);
        let waits = waits.expect("the plans");
        let rows = waits.rows(&self.task).iter();
        rows.map(|row| format!("{} {}", row.id(), waits.state(&self.task, row)))
            .collect()
    }

    /// Whom the next pass of the duty tells what about which row.
    fn told(&mut self) -> Vec<String> {
        let tells = self
            .duty
            .pass(&mut self.told, Timestamp::now())
            .expect("a pass");
        tells
            .into_iter()
            .map(|tell| {
                let name = tell.address.trim_start_matches("local_");
                let row = |says: &str| {
                    let before =
                        tell.text.lines().find_map(|line| line.split_once(says))?.0;
                    Some(before.rsplit(' ').next()?.trim_matches('`').to_owned())
                };
                let news = [
                    (" is free for a ", "may take"),
                    (" waits for nothing now: go on", "goes on with"),
                    (" is done, says ", "hears the end of"),
                    (" is linked in no task", "hears of the unknown"),
                ];
                let told = news.iter().find_map(|(says, what)| {
                    Some(format!("{name} {what} {}", row(says)?))
                });
                told.unwrap_or_else(|| format!("{name}: {}", tell.text))
            })
            .collect()
    }

    /// The row that the member `name` starts next, as the daemon names it to whoever ends one.
    fn next(&self, name: &str) -> Option<String> {
        let roster = Roster::of(&**self.folder.shared().reading()).expect("the roster");
        let session = format!("local_{name}");
        let looking = Looking {
            member: roster.by_session(&session)?,
            ask: PieceAsk::Ended,
            moves: &Moves::default(),
            on_the_way: &OnTheWay::default(),
            now: Timestamp::now(),
        };
        let looks = &self.duty.offers.looks;
        let set = looks.settings();
        let piece = looks.company(&set).next_piece(&looking);
        Some(piece.expect("a look")?.free.row.id().to_owned())
    }

    /// Checks what the last act changed: the rows that stand otherwise now, who was told what, and what whoever ended a row
    /// starts next.
    #[track_caller]
    fn then(&mut self, expected: &[&str]) {
        self.commits();
        let (now, told) = (self.stands(), self.told());
        let next = self.ended.take().map(|name| match self.next(&name) {
            Some(row) => format!("{name} starts {row} next"),
            None => format!("{name} has nothing to start"),
        });
        let changed = now.iter().filter(|line| !self.stood.contains(line));
        let lines: Vec<&String> = changed.chain(&told).chain(&next).collect();
        assert_eq!(lines, expected);
        self.stood = now;
    }
}

/// Puts a link to each table of the sample's settings into the new folder `at`.
pub(crate) fn link_sample(at: &Path) {
    fs::create_dir(at).expect("a folder");
    for entry in fs::read_dir(Build::compiled().path()).expect("the sample") {
        let entry = entry.expect("a table");
        symlink(entry.path(), at.join(entry.file_name())).expect("a table");
    }
}

/// The sample's settings in the new folder `at`, with a next piece named to every member; those that `fresh` names start anew.
fn naming(at: &Path, fresh: &str) -> Build {
    link_sample(at);
    let routing = at.join("routing.toml");
    let table = fs::read_to_string(&routing).expect("the routing table");
    fs::remove_file(&routing).expect("the link to it");
    let table = table.replacen("next_piece = []", "next_piece = \"all\"", 1);
    fs::write(
        &routing,
        table.replacen(
            "fresh_start = [\"dev-2\"]",
            &format!("fresh_start = {fresh}"),
            1,
        ),
    )
    .expect("a routing table");
    Build::at(at)
}

fn moment() -> At {
    "2026-12-17T10:00:00+00:00".parse().expect("a moment")
}

/// A message that a member sends.
trait Sent {
    /// What the daemon answers it.
    fn sent(&self) -> SentTo;
}

impl Sent for Outgoing {
    fn sent(&self) -> SentTo {
        let name = self.address.replace("local_", "");
        SentTo {
            action: None,
            id: "M-0001".parse().expect("an id"),
            to: vec![Recipient {
                name: member_name(&name),
                session: self.address.parse().expect("a session"),
                rang: true,
                due: None,
                deaf: None,
            }],
            unopened: Vec::new(),
            passed_over: Vec::new(),
            draft: None,
            question: None,
            line: None,
        }
    }
}

/// The room that keeps the members' questions.
trait Questions {
    /// Puts dev-2's question to the task's lead.
    fn ask(&self, asking: Asking) -> Placed {
        self.asked_at(asking, Timestamp::now())
    }

    /// The same, asked at `at`.
    fn asked_at(&self, asking: Asking, at: Timestamp) -> Placed;

    /// Ends a question with the lead's answer.
    fn answer(&self, answering: Answering) -> Answered;
}

impl Questions for Room {
    fn asked_at(&self, asking: Asking, at: Timestamp) -> Placed {
        let question = Question {
            id: "Q-0001".parse().expect("an id"),
            at: at.into(),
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
        self.add(vec![Record::QuestionAsked(asked)])
            .expect("the question");
        Placed {
            id,
            to: "team-lead".to_owned(),
            members: vec![member_name("dry-team-lead")],
            item: None,
        }
    }

    fn answer(&self, answering: Answering) -> Answered {
        let Reply::Answer { words, strike } = answering.act else {
            panic!("no answer: {:?}", answering.act);
        };
        let ended = Ended {
            id: answering.id,
            by: "local_team-lead".to_owned(),
            at: Timestamp::now().into(),
            how: How::Answered {
                words,
                struck: strike,
            },
            item: None,
        };
        self.add(vec![Record::QuestionEnded(ended)])
            .expect("the answer");
        Answered::Ended {
            heard: Vec::<MemberName>::new(),
            nobody: Vec::new(),
        }
    }
}

/// The daemon's own company hears of the question that a member asked about its row. Break: let it know no moves, and no
/// wait of a member ends for the daemon.
#[test]
fn the_daemon_knows_until_when_a_member_stays_with_its_row() {
    let case = Case::new();
    let row = "| Fee: its part | free (developer) | | 1 | open |\n";
    let plan = format!(
        "| task | owner | after | points | state |\n|---|---|---|---|---|\n{row}"
    );
    assert_eq!(case.plans(&plan).code, Some(0));
    case.takes("dev-2", "Fee");
    let ends = || case.duty.offers.ends().expect("the waits").ends;
    assert_eq!(ends(), BTreeSet::new());
    let about = format!("{}/Fee", case.task);
    case.co(
        "dev-2",
        &[
            "ask",
            &about,
            "May the fee be zero?",
            "--why",
            "Two readings.",
        ],
    );
    let members: Vec<String> = ends().into_iter().map(|(_, member)| member).collect();
    assert_eq!(members, ["local_dev-2"]);
}

/// A member that asked 20 minutes ago and does nothing else is named another row by the daemon, once. Breaks: name none
/// while the answer is open, or the same row at each look.
#[test]
fn a_member_whose_wait_is_over_is_named_another_row() {
    let case = Case::new();
    let plan = "| task | owner | after | points | state |\n|---|---|---|---|---|\n\
                | Fee: its part | free (developer) | | 1 | open |\n\
                | Page: its part | free (developer) | | 1 | open |\n";
    assert_eq!(case.plans(plan).code, Some(0));
    case.takes("dev-2", "Fee");
    let named = || {
        let after = case.duty.offers.after("local_dev-2", Timestamp::now());
        after.expect("a look")
    };
    case.asks_about_fee(20);
    let line = named().expect("another row");
    assert!(line.contains("Page"), "{line}");
    assert_eq!(named(), None);
}

/// A row that comes free later goes to a member that asked about its own row, once it stays with that no more. Breaks: read
/// only the plan for whether a member is free, and the row goes to nobody; or offer it at once.
#[test]
fn a_member_that_waits_for_an_answer_is_offered_a_later_row() {
    for (minutes, offered) in [(20, true), (5, false)] {
        let mut case = Case::new();
        let plan = "| task | owner | after | points | state |\n|---|---|---|---|---|\n\
                    | Fee: its part | free (developer) | | 1 | open |\n\
                    | Bell: its part | free (developer) | | 1 | open |\n\
                    | Menu: its part | free (developer) | | 1 | open |\n";
        assert_eq!(case.plans(plan).code, Some(0));
        for (name, row) in [("dev-1", "Bell"), ("dev-2", "Fee"), ("dev-3", "Menu")] {
            case.takes(name, row);
        }
        case.asks_about_fee(minutes);
        case.commits();
        case.told();
        let stands = case.folder.store().text(&case.task, TaskFile::Plan);
        let page = "| Page: its part | free (developer) | | 1 | open |\n";
        let plan = format!("{}{page}", stands.expect("the plan"));
        assert_eq!(case.plans(&plan).code, Some(0));
        case.commits();
        let told = case.told();
        let hears = told.iter().any(|one| one == "dev-2 may take Page");
        assert_eq!(hears, offered, "asked {minutes} minutes ago: {told:?}");
        let others = told.iter().filter(|one| one.contains(" may take ")).count();
        assert_eq!(others, usize::from(offered), "{told:?}");
    }
}

/// Two members ended their rows, and one was put to rest since. Break: tell the one at rest that it may take another row.
#[test]
fn a_member_at_rest_hears_nothing_at_the_end_of_its_wait() {
    let mut case = Case::starting("\"all\"");
    for name in ["dev-2", "dev-3"] {
        case.staff(&Change::Began(Began {
            at: moment(),
            session: format!("local_{name}"),
            conversation: format!("claude-{name}"),
            empty: false,
        }));
    }
    let plan = "| task | owner | after | points | state |\n|---|---|---|---|---|\n\
                | Fee: its part | free (developer) | | 1 | open |\n\
                | Page: its part | free (developer) | | 1 | open |\n";
    assert_eq!(case.plans(plan).code, Some(0));
    for (name, row) in [("dev-2", "Fee"), ("dev-3", "Page")] {
        case.takes(name, row);
        case.finishes(name, row);
    }
    case.staff(&Change::Rest(Rest {
        at: moment(),
        name: "dev-2".to_owned(),
        by: "local_team-lead".to_owned(),
        why: "little is left of its plan".to_owned(),
        size: None,
    }));
    let after = |session: &str| {
        let after = case.duty.offers.after(session, Timestamp::now());
        after.expect("a look")
    };
    assert_eq!(after("local_dev-2"), None);
    let line = after("local_dev-3").expect("a word to the other one");
    assert!(line.contains("you may take another one"), "{line}");
}

/// Breaks: offer a row that waits; keep a row for the member who is gone; hold a row past the answer or the merge it waits
/// for; end a row that nobody saw live; name nothing to a member that ends one; let `co plan` take a state that a command
/// writes; or let `co finish` tell nobody.
#[test]
fn ten_rows_go_from_written_to_closed_and_nobody_types_a_state() {
    let mut case = Case::new();
    let task = case.task.clone();

    let rows = ROWS.map(|(row, owner, after)| {
        format!("| {row}: its part | {owner} | {after} | 1 | open |\n")
    });
    let plan = format!(
        "| task | owner | after | points | state |\n|---|---|---|---|---|\n{}",
        rows.concat()
    );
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
        "dev-3 may take Store",
        "dev-1 may take Fee",
        "dev-2 may take Clean",
        "team-lead hears of the unknown https://github.com/ada/company/pull/21",
    ]);

    let typed = ["done", "in review", "waiting"]
        .into_iter()
        .filter(|state| {
            let typed = plan.replacen("| open |", &format!("| {state} |"), 1);
            let taken = case.plans(&typed).code == Some(0);
            assert!(
                !taken || case.plans(&plan).code == Some(0),
                "{state}: the plan is not put back"
            );
            taken
        });
    assert_eq!(
        typed.collect::<Vec<_>>(),
        [""; 0],
        "a state that a command writes was typed"
    );

    let early = case.run("dev-1", &["take", &task, "Page"], "");
    assert_ne!(
        early.code,
        Some(0),
        "a row that waits was taken: {}",
        early.out
    );
    case.takes("arch-1", "Shape");
    case.takes("dev-1", "Store");
    // Who parks a row stays with it at first, so this one leaves the staff and dev-2 takes what comes next.
    case.hire("dev-4", "developer");
    case.takes("dev-4", "Fee");
    case.takes("dev-3", "Clean");
    case.then(&[
        "Shape is taken by arch-1",
        "Store is taken by dev-1",
        "Fee is taken by dev-4",
        "Clean is taken by dev-3",
    ]);

    let row = format!("{task}/Fee");
    case.co(
        "dev-4",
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
    case.staff(&Change::Fired {
        at: moment(),
        name: "dev-4".to_owned(),
    });
    case.then(&["Fee waits for `Q-0001`"]);

    case.finishes("arch-1", "Shape");
    case.then(&[
        "Shape is done",
        "Page is ready for free (developer)",
        "Docs waits for `Store`",
        "dev-2 may take Page",
        "team-lead hears the end of Shape",
        "arch-1 has nothing to start",
    ]);

    case.takes("dev-2", "Page");
    let url = pull(REQUEST);
    let author = String::new();
    case.writes(
        "dev-2",
        PrLinked {
            url: url.clone().into(),
            author,
        },
    );
    case.writes(
        "dev-2",
        PrRow {
            url: url.clone().into(),
            row: "Page".to_owned(),
            beside: Vec::new(),
        },
    );
    case.then(&[
        "Page is in review in https://github.com/ada/company/pull/21",
        "Wire waits for `https://github.com/ada/company/pull/21`",
    ]);

    case.writes(
        "dev-2",
        PrSettled {
            url: url.into(),
            state: PrState::Merged,
        },
    );
    case.then(&[
        "Page is taken by dev-2",
        "Wire is ready for free (developer)",
    ]);

    let unseen = case.run("dev-2", &["finish", &task, "Page"], "");
    assert!(
        unseen.code == Some(1) && unseen.err.contains("--seen"),
        "{}",
        unseen.err
    );
    let seen = "opened the page in the sample shop, and it lists the ten goods";
    case.ends("dev-2", "Page", &["--seen", seen]);
    case.then(&[
        "Page is done",
        "Names is ready for only dev-1",
        "dev-1 goes on with Names",
        "team-lead hears the end of Page",
        "dev-2 starts Wire next",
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
        back: None,
        handed_on: BTreeMap::new().into(),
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
    case.then(&[
        "Clean is ready for free (developer)",
        "dev-2 may take Clean",
    ]);

    case.co("team-lead", &["answer", "Q-0001", "yes"]);
    case.then(&["Fee is ready for free (developer)", "dev-2 may take Fee"]);

    case.finishes("dev-1", "Store");
    case.then(&[
        "Store is done",
        "Docs is ready for free (developer)",
        "dev-2 may take Docs",
        "team-lead hears the end of Store",
        "dev-1 starts Names next",
    ]);

    let nobody_can_begin = format!(
        "team-lead: These open tasks have no open subtask, so nobody can begin work on them. Give each its subtasks with \
         `co plan`, or close it.\n- {task} Gate dry run"
    );
    let last: [(&str, &str, &[&str], &[&str]); 7] = [
        (
            "dev-2",
            "Fee",
            &["Check is ready for dev-2", "dev-2 goes on with Check"],
            &["dev-2 starts Check next"],
        ),
        (
            "dev-1",
            "Names",
            &["Release waits for `Docs`, `Wire`"],
            &["dev-1 starts Wire next"],
        ),
        ("dev-2", "Check", &[], &["dev-2 starts Wire next"]),
        (
            "dev-1",
            "Docs",
            &["Release waits for `Wire`"],
            &["dev-1 starts Wire next"],
        ),
        (
            "dev-2",
            "Wire",
            &[
                "Release is ready for free (release-operator)",
                "rel-1 may take Release",
            ],
            &["dev-2 has nothing to start"],
        ),
        ("dev-1", "Clean", &[], &["dev-1 has nothing to start"]),
        (
            "rel-1",
            "Release",
            &[],
            &[&nobody_can_begin, "rel-1 has nothing to start"],
        ),
    ];
    for (name, row, now, next) in last {
        case.takes(name, row);
        case.finishes(name, row);
        let (done, heard) = (
            format!("{row} is done"),
            format!("team-lead hears the end of {row}"),
        );
        case.then(&[&[done.as_str()], now, &[heard.as_str()], next].concat());
    }
    for step in ["knowledge", "learning", "done"] {
        case.co(
            "manager",
            &["step", &task, step, "--note", "all ten rows are done"],
        );
    }
    case.then(&[]);
}

/// Dev-1 has `Bell` and asks the lead about it: the daemon tells the ask with the row and when it was sent, and the member
/// stays with the row at first. Breaks: tell that member's asks without the row; or give another one at once.
#[test]
fn who_asks_about_its_row_stays_with_it_at_first() {
    let case = Case::new();
    let plan = "| task | owner | after | points | state |\n|---|---|---|---|---|\n\
                | Bell: its part | free (developer) | | 1 | open |\n\
                | Menu: its part | free (developer) | | 1 | open |\n";
    let ran = case.plans(plan);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    case.takes("dev-1", "Bell");
    let menu = ["take", &case.task, "Menu", "--alone", "another's part"];
    let refused = case.run("dev-1", &menu, "");
    assert!(refused.err.contains("Bell in work"), "{}", refused.err);

    let ask = Logged {
        id: case.duty.room.read(|mailroom| mailroom.next_id()),
        at: Timestamp::now().into(),
        sender: "local_dev-1".to_owned(),
        name: "dev-1".to_owned(),
        to: vec!["local_team-lead".to_owned()],
        address: "team-lead".to_owned(),
        text: "Which bell?".to_owned(),
        files: Vec::new(),
        meeting: None,
        notice: false,
        no_deadline: false,
        answer: false,
        reply: None,
        asks_back: false,
        acts: Vec::new(),
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
        about: Some(Subtask {
            task: case.task.parse().expect("an id"),
            row: "Bell".to_owned(),
        }),
        from: None,
        teller: None,
    };
    case.duty
        .room
        .add(vec![Record::Sent(ask)])
        .expect("the ask");
    let refused = case.run("dev-1", &menu, "");
    assert!(refused.err.contains("Bell in work"), "{}", refused.err);
    let roster = Roster::of(case.folder.store()).expect("the staff");
    let member = roster.by_session("local_dev-1").expect("dev-1");
    let told = case.moving().of(member).expect("what it waits for");
    let rows: Vec<&str> = told
        .asks
        .iter()
        .filter_map(|ask| Some(ask.about.as_ref()?.row.as_str()))
        .collect();
    assert_eq!(rows, ["Bell"]);
}
