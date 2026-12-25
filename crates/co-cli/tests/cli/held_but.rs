//! `co staff hold --except`: a hold of all work on the owner's word, with the rows it leaves out. Which rows can be taken
//! and which are offered while it stands, and what comes back once it is lifted.

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use co_cli::cmd::daemon::Daemon;
use co_cli::cmd::msg::ring::Company;
use co_cli::cmd::offer::LiveOffers;
use co_core::daemon::{Request, Route as _};
use co_core::{At, Build, Home, StaffLimits, Way, WordId};
use co_fixtures::member_name;
use co_fixtures::store::git;
use co_fixtures::tasks::TaskFolder;
use co_messages::envelope::{HeldRoute, StandsRoute, Told};
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::room::Room;
use co_messages::msg::decisions::DecisionsRoute;
use co_messages::queue::Item;
use co_messages::word::{NotSaid, Said, ShowRoute, Word};
use co_review::next_piece::{GivenPiece, PieceRoute};
use co_store::log::LogRow as _;
use co_store::roster::{Change, FOLDER};
use co_store::store::{Store, StoreError};
use co_watch::duty::Duty as _;
use co_watch::resolved::{Resolved, ResolvedTold};
use co_watch::ring::Staff as _;
use jiff::Timestamp;
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::member::Member;
use crate::ran::{Ran, short_home};
use crate::stand_in::{Answer, StandIn};

/// The owner's words: a stop, and that it ends.
const WORDS: [(&str, &str, &str); 2] = [
    ("W-0001", "2026-12-17T10:31:00+00:00", "Stop all tasks."),
    ("W-0002", "2099-01-01T00:00:00+00:00", "Go on with everything."),
];

/// A task with three free rows, its lead, the manager, two developers and the duty that offers rows.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    task: String,
    room: Arc<Room>,
    duty: Resolved<LiveOffers>,
    told: ResolvedTold,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = short_home();
        git(folder.suite().root(), &["init", "-q", "-b", "tasks"]);
        fs::write(folder.root().join(".git"), "gitdir: ../.git\n").expect("the store's link to its repository");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let mailroom = Mailroom::start(&home.path().join("messages"), &history, moment()).expect("a mailroom");
        let room = Arc::new(Room::of(mailroom));
        let mut case = Case {
            duty: Case::duty(&folder, &home, &room),
            told: ResolvedTold::default(),
            room,
            folder,
            home,
            task,
        };
        case.serve();
        for (name, role) in [
            ("dev-1", "developer"),
            ("dev-2", "developer"),
            ("team-lead", "team-lead"),
            ("manager", "manager"),
        ] {
            case.hire(name, role);
        }
        case.offered();
        case
    }

    /// The duty as a daemon that starts now has it.
    fn duty(folder: &TaskFolder, home: &TempDir, room: &Arc<Room>) -> Resolved<LiveOffers> {
        let build = Build::compiled();
        let daemon = Daemon::at(&build, Home::at(home.path()), Some(folder.root().to_owned())).expect("a daemon");
        let kept = Arc::new(KeptStaff::of(Arc::clone(folder.shared().reading())));
        daemon.resolved(room, &kept)
    }

    /// Answers the members' commands as the daemon does, with [`WORDS`] in its log.
    fn serve(&self) {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        stand_in.serve(|asked: Request<Box<RawValue>>| match asked.route.as_str() {
            ShowRoute::NAME => {
                let id: WordId = serde_json::from_str(asked.ask.get()).expect("a word's number");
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
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line]));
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
    fn co(&self, name: &str, args: &[&str]) -> String {
        let ran = self.run(name, args);
        assert_eq!(ran.code, Some(0), "{name}: co {args:?}\n{}{}", ran.out, ran.err);
        ran.out
    }

    /// The same, which must be refused: why.
    #[track_caller]
    fn refused(&self, name: &str, args: &[&str]) -> String {
        let ran = self.run(name, args);
        assert_eq!(ran.code, Some(1), "{name}: co {args:?}\n{}{}", ran.out, ran.err);
        ran.err
    }

    /// Has the task's lead write its plan with the rows `Fee`, `Page` and `Docs`, each free.
    fn plans(&self) {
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
    fn holds(&self, except: &[&str]) {
        let except: Vec<String> = except.iter().map(|row| self.named(row)).collect();
        let except = except.iter().flat_map(|row| ["--except", row.as_str()]);
        let args: Vec<&str> = ["staff", "hold", "--word", "W-0001"]
            .into_iter()
            .chain(except)
            .collect();
        self.co("manager", &args);
    }

    #[track_caller]
    fn lifts(&self) {
        self.co("manager", &["staff", "lift", "--word", "W-0002"]);
    }

    /// What `co next` prints for `name`.
    #[track_caller]
    fn next(&self, name: &str) -> String {
        self.co(name, &["next"])
    }

    /// The rows that the next pass of the duty offers to anybody.
    fn offered(&mut self) -> BTreeSet<String> {
        git(self.folder.root(), &["add", "-A"]);
        let message = format!("{}: plan.md", self.task);
        git(self.folder.root(), &["commit", "-q", "--allow-empty", "-m", &message]);
        let tells = self.duty.pass(&mut self.told, Timestamp::now()).expect("a pass");
        let rows = tells.iter().filter_map(|tell| {
            let before = tell.text.split_once(" is free for a ")?.0;
            Some(before.rsplit(' ').next()?.to_owned())
        });
        rows.collect()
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
    case.refused("dev-1", &["staff", "hold", "--word", "W-0001", "--except", &fee]);
    case.refused("manager", &["staff", "hold", "--word", "W-0009", "--except", &fee]);
    let nowhere = case.named("Nowhere");
    case.refused("manager", &["staff", "hold", "--word", "W-0001", "--except", &nowhere]);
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

/// Breaks: end the turns of all members while a hold leaves rows out; or go on ringing while it leaves none out.
#[test]
fn a_hold_that_leaves_rows_out_stops_no_turn() {
    let case = Case::new();
    case.plans();
    let stops = || {
        let store = Arc::new(Store::folder(case.folder.root()));
        let kept = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
        let company = Company::of(Arc::clone(store.reading()), kept, StaffLimits::default());
        company.read().held()
    };
    case.holds(&["Fee"]);
    assert_eq!(stops(), Some(false));
    case.lifts();
    case.holds(&[]);
    assert_eq!(stops(), Some(true));
}

/// Breaks: let a row outside be taken; hold the rows left out too; or keep a member from ending the row it has.
#[test]
fn while_work_is_held_only_a_row_left_out_is_taken() {
    let case = Case::new();
    case.plans();
    case.co("dev-1", &["take", &case.task, "Page"]);
    case.holds(&["Fee"]);

    let report = case.home.path().join("report.md");
    fs::write(&report, "what was found\n").expect("a report");
    let report = report.display().to_string();
    case.co("dev-1", &["finish", &case.task, "Page", "--result", &report]);
    case.co("dev-2", &["take", &case.task, "Fee"]);
    let why = case.refused("dev-1", &["take", &case.task, "Docs"]);
    assert!(why.contains("held"), "{why}");

    case.lifts();
    case.co("dev-1", &["take", &case.task, "Docs"]);
}

/// Breaks: offer a row outside; hold back the rows left out; forget the hold when the daemon starts anew; count an offer
/// held back as made; or make up for each pass that was missed.
#[test]
fn a_hold_keeps_offers_back_and_its_end_brings_each_once() {
    let mut case = Case::new();
    case.plans();
    case.holds(&["Fee"]);
    assert_eq!(case.offered(), ["Fee".to_owned()].into());
    assert_eq!(case.offered(), BTreeSet::new());

    case.duty = Case::duty(&case.folder, &case.home, &case.room);
    assert_eq!(case.offered(), BTreeSet::new());

    case.lifts();
    assert_eq!(case.offered(), ["Docs".to_owned(), "Page".to_owned()].into());
    assert_eq!(case.offered(), BTreeSet::new());
}
