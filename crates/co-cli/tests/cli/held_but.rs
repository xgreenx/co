//! `co staff hold --except`: a hold of all work on the owner's word, with the rows it leaves out: who may say it, what
//! every member reads of it, and that it ends nobody's turn.

use std::{
    fs,
    sync::Arc,
};

use co_cli::cmd::msg::ring::Company;
use co_core::{
    At,
    ForWhom,
    StaffLimits,
    Way,
    WordId,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::{
    member_name,
    tasks::TaskFolder,
};
use co_ledger::gripes::Minutes;
use co_messages::{
    envelope::{
        HeldRoute,
        StandsRoute,
        Told,
    },
    members::KeptStaff,
    msg::decisions::DecisionsRoute,
    queue::Item,
    word::{
        NotSaid,
        Said,
        ShowRoute,
        Word,
    },
};
use co_review::{
    allowance::Bounds,
    at_rest::{
        Moves,
        MovesRoute,
    },
    holds::Untold,
    next_piece::{
        GivenPiece,
        PieceRoute,
    },
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
    },
    store::{
        Store,
        StoreError,
    },
};
use co_watch::ring::Staff as _;
use serde_json::value::RawValue;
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
};

/// The owner's words: a stop, and that it ends.
const WORDS: [(&str, &str, &str); 2] = [
    ("W-0001", "2026-12-17T10:31:00+00:00", "Stop all tasks."),
    (
        "W-0002",
        "2099-01-01T00:00:00+00:00",
        "Go on with everything.",
    ),
];

/// A task with three free rows, its lead, the manager and two developers.
pub(crate) struct Case {
    pub(crate) folder: TaskFolder,
    pub(crate) home: TempDir,
    pub(crate) task: String,
}

impl Case {
    pub(crate) fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = short_home();
        let case = Case { folder, home, task };
        case.serve();
        for (name, role) in [
            ("dev-1", "developer"),
            ("dev-2", "developer"),
            ("team-lead", "team-lead"),
            ("manager", "manager"),
        ] {
            case.hire(name, role);
        }
        case
    }

    /// Answers the members' commands as the daemon does, with [`WORDS`] in its log.
    fn serve(&self) {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        stand_in.serve(|asked: Request<Box<RawValue>>| match asked.route.as_str() {
            ShowRoute::NAME => {
                let id: WordId =
                    serde_json::from_str(asked.ask.get()).expect("a word's number");
                let said = WORDS
                    .iter()
                    .map(|(id, at, text)| said(id, at, text))
                    .find(|said| said.id == id);
                said.map_or_else(
                    || Answer::refused(&NotSaid::NoWord(id).to_string()),
                    |said| Answer::of(&said),
                )
            }
            DecisionsRoute::NAME | StandsRoute::NAME => Answer::of(&None::<String>),
            PieceRoute::NAME => Answer::of(&None::<GivenPiece>),
            MovesRoute::NAME => Answer::of(&Moves::default()),
            HeldRoute::NAME => Answer::of(&None::<Told>),
            _ => Answer::of(&Vec::<Item>::new()),
        });
    }

    fn hire(&self, name: &str, role: &str) {
        let hired = Change::Hired {
            at: moment(),
            session: format!("local_{name}"),
            name: name.to_owned(),
            role: role.to_owned(),
            harness: "claude".to_owned(),
        };
        let line = hired.line().expect("a roster line");
        let written = self
            .folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]));
        written.expect("the staff's log");
    }

    /// `co <args>` run by the member `name`.
    fn run(&self, name: &str, args: &[&str]) -> Ran {
        Member {
            home: self.home.path(),
            store: self.folder.root(),
            session: &format!("local_{name}"),
        }
        .co(&format!("claude-{name}"), args, "")
    }

    /// The same, which must succeed: what it prints.
    #[track_caller]
    pub(crate) fn co(&self, name: &str, args: &[&str]) -> String {
        let ran = self.run(name, args);
        assert_eq!(
            ran.code,
            Some(0),
            "{name}: co {args:?}\n{}{}",
            ran.out,
            ran.err
        );
        ran.out
    }

    /// The same, which must be refused: why.
    #[track_caller]
    pub(crate) fn refused(&self, name: &str, args: &[&str]) -> String {
        let ran = self.run(name, args);
        assert_eq!(
            ran.code,
            Some(1),
            "{name}: co {args:?}\n{}{}",
            ran.out,
            ran.err
        );
        ran.err
    }

    /// The same for arguments that `co` does not take.
    #[track_caller]
    pub(crate) fn misused(&self, name: &str, args: &[&str]) {
        let ran = self.run(name, args);
        assert_eq!(
            ran.code,
            Some(2),
            "{name}: co {args:?}\n{}{}",
            ran.out,
            ran.err
        );
    }

    /// Has the task's lead write its plan with the rows `Fee`, `Page` and `Docs`, each free.
    pub(crate) fn plans(&self) {
        let file = |name: &str, text: &str| {
            let path = self.home.path().join(name);
            fs::write(&path, text).expect("a file");
            path.display().to_string()
        };
        let base = file("base.md", &self.folder.file(&self.task, "plan.md"));
        let rows = "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
                    | Fee: its part | free (developer) |  | 1 |  | open |\n\
                    | Page: its part | free (developer) |  | 1 |  | open |\n\
                    | Docs: its part | free (developer) |  | 1 |  | open |\n";
        let body = file("plan.md", rows);
        let args = [
            "plan",
            &self.task,
            "plan.md",
            "--body-file",
            &body,
            "--base-file",
            &base,
        ];
        self.co("team-lead", &args);
    }

    /// The row `row` as `--except` names it.
    fn named(&self, row: &str) -> String {
        format!("{}/{row}", self.task)
    }

    /// The manager holds all work but the rows `except`.
    #[track_caller]
    pub(crate) fn holds(&self, except: &[&str]) {
        let except: Vec<String> = except.iter().map(|row| self.named(row)).collect();
        let except = except.iter().flat_map(|row| ["--except", row.as_str()]);
        let args: Vec<&str> = ["staff", "hold", "--word", "W-0001"]
            .into_iter()
            .chain(except)
            .collect();
        self.co("manager", &args);
    }

    #[track_caller]
    pub(crate) fn lifts(&self) {
        self.co("manager", &["staff", "lift", "--word", "W-0002"]);
    }

    /// What `co next` prints for `name`.
    #[track_caller]
    fn next(&self, name: &str) -> String {
        self.co(name, &["next"])
    }
}

fn moment() -> At {
    "2026-12-17T10:00:00+00:00".parse().expect("a moment")
}

/// The owner's word `id` to the manager, said at `at`.
fn said(id: &str, at: &str, text: &str) -> Said {
    Said {
        id: id.parse().expect("a word's number"),
        form: "1".repeat(32).parse().expect("a form's number"),
        at: at.parse().expect("a moment"),
        browser: "this Mac, Safari".to_owned(),
        way: Way::Inside,
        sentence: "as the page showed it".to_owned(),
        word: Some(Word::Line {
            to: member_name("manager"),
            text: text.to_owned(),
        }),
        files: Vec::new(),
    }
}

/// Breaks: let a developer hold or lift; leave out a row that no plan has; hold on a word that the owner never said; or
/// keep what goes on from the members.
#[test]
fn a_hold_that_leaves_rows_out_is_the_managers_and_every_member_reads_it() {
    let case = Case::new();
    case.plans();
    let fee = case.named("Fee");
    case.refused(
        "dev-1",
        &["staff", "hold", "--word", "W-0001", "--except", &fee],
    );
    case.refused(
        "manager",
        &["staff", "hold", "--word", "W-0009", "--except", &fee],
    );
    let nowhere = case.named("Nowhere");
    case.refused(
        "manager",
        &["staff", "hold", "--word", "W-0001", "--except", &nowhere],
    );
    assert!(!case.next("dev-1").contains("held"));

    case.holds(&["Fee", "Page"]);
    let next = case.next("dev-1");
    for part in ["held", &fee, &case.named("Page")] {
        assert!(next.contains(part), "{part}: {next}");
    }
    case.refused("dev-1", &["staff", "lift", "--word", "W-0002"]);
    assert_eq!(case.next("dev-1"), next);
    case.lifts();
    assert!(!case.next("dev-1").contains("held"));
}

/// Breaks: read the list for the rows it names alone, and a row written into a task that goes on is held; or name a task
/// that the store does not have.
#[test]
fn a_row_written_into_a_task_that_goes_on_can_be_taken() {
    let case = Case::new();
    let nowhere = ["staff", "hold", "--word", "W-0001", "--except", "T-9999"];
    case.refused("manager", &nowhere);
    case.co(
        "manager",
        &["staff", "hold", "--word", "W-0001", "--except", &case.task],
    );
    case.plans();
    case.co(
        "dev-1",
        &[
            "take",
            &case.task,
            "Docs",
            "--alone",
            "the page stands alone",
        ],
    );
}

/// Breaks: end the turns of all members while a hold leaves rows out; or go on ringing while it leaves none out.
#[test]
fn a_hold_that_leaves_rows_out_stops_no_turn() {
    let case = Case::new();
    case.plans();
    let stops = || {
        let store = Arc::new(Store::folder(case.folder.root()));
        let kept = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
        let company = Company {
            store: Arc::clone(store.reading()),
            kept,
            limits: StaffLimits::default(),
            fresh_start: ForWhom::default(),
            fresh_reviews: None,
            bounds: Bounds {
                allowance: 5,
                stuck: Minutes(15),
            },
            questions: Box::new(Untold),
            stages: Box::new(Untold),
            moves: Box::new(Untold),
        };
        company.read().held()
    };
    case.holds(&["Fee"]);
    assert_eq!(stops(), Some(false));
    case.lifts();
    case.holds(&[]);
    assert_eq!(stops(), Some(true));
}

/// Breaks: let a team lead or a developer choose the row; or take a whole task or a row that no plan has.
#[test]
fn the_manager_lets_one_row_go_on_by_its_name() {
    let case = Case::new();
    case.plans();
    let page = case.named("Page");
    let lets = |row: &str| ["staff", "let", row, "--word", "W-0002"].map(str::to_owned);
    let args = lets(&page);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    case.holds(&["Fee"]);
    for name in ["dev-1", "team-lead"] {
        case.refused(name, &args);
    }
    for row in [case.task.clone(), case.named("Nowhere"), case.named("Pag")] {
        let args = lets(&row);
        case.refused(
            "manager",
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
        );
    }
    assert!(!case.next("dev-1").contains(&page));
    assert_eq!(case.co("manager", &args), format!("{page} goes on\n"));
    let next = case.next("dev-1");
    assert!(
        next.contains(&page) && next.contains(&case.named("Fee")),
        "{next}"
    );
    case.refused(
        "dev-1",
        &[
            "take",
            &case.task,
            "Docs",
            "--alone",
            "the page stands alone",
        ],
    );
}
