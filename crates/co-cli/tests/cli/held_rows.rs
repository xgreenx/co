//! Which rows can be taken and which are offered while a hold leaves some out, and what comes back once it is lifted.

use std::{
    collections::BTreeSet,
    fs,
    sync::Arc,
};

use co_cli::cmd::{
    daemon::Daemon,
    offer::LiveOffers,
};
use co_core::{
    Body,
    Build,
    Found,
    Home,
    LauncherRecord,
    LookEnded,
    LookOpened,
    Pid,
    SessionRecord,
};
use co_fixtures::{
    pr,
    store::git,
    tasks::{
        REPO,
        pull,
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
        record::Matter,
        room::Room,
    },
};
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    resolved::{
        Resolved,
        ResolvedTold,
    },
};
use jiff::Timestamp;

use crate::{
    held_but::Case,
    ten_rows::link_sample,
};

/// Asks whoever takes a row about the points of the owner that it builds.
const ASKS_BEFORE_CODE: &str = r#"
author = "Answer each."
asked_at_once = { small = 5, large = 5, lines = 10 }
[points]
before = "Do you build it as the owner asked?"
[points.question]
name = "as-asked"
text = "Is it built as the owner asked?"
card = "cards/developer.md:4"
"#;

/// The duty that offers the rows of `case`.
struct Offers {
    case: Case,
    /// The company's settings.
    build: Build,
    room: Arc<Room>,
    duty: Resolved<LiveOffers>,
    told: ResolvedTold,
}

impl Offers {
    /// One that has offered what stood before any row was free.
    fn new() -> Offers {
        Offers::of(Case::new(), Build::compiled())
    }

    /// The same for a company with the settings `build`.
    fn of(case: Case, build: Build) -> Offers {
        git(case.folder.suite().root(), &["init", "-q", "-b", "tasks"]);
        fs::write(case.folder.root().join(".git"), "gitdir: ../.git\n")
            .expect("the store's link to its repository");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started = "2026-12-17T10:00:00+00:00".parse().expect("a moment");
        let mailroom =
            Mailroom::start(&case.home.path().join("messages"), &history, started)
                .expect("a mailroom");
        let room = Arc::new(Room::of(mailroom));
        let mut offers = Offers {
            duty: Offers::duty(&case, &build, &room),
            told: ResolvedTold::default(),
            room,
            case,
            build,
        };
        offers.next();
        offers
    }

    fn duty(case: &Case, build: &Build, room: &Arc<Room>) -> Resolved<LiveOffers> {
        let store = Some(case.folder.root().to_owned());
        let daemon =
            Daemon::at(build, Home::at(case.home.path()), store).expect("a daemon");
        let kept = Arc::new(KeptStaff::of(Arc::clone(case.folder.shared().reading())));
        daemon.resolved(room, &kept)
    }

    /// The chat of `member` runs, in the state `status`.
    fn chats(&self, member: &str, status: &str) {
        let own = Pid::own();
        let record = SessionRecord {
            pid: Some(own.0),
            proc_start: Some(own.read().expect("this process").start().started),
            host_session_id: Some(format!("local_{member}")),
            status: Some(status.to_owned()),
            ..SessionRecord::default()
        };
        let records = Home::at(self.case.home.path()).claude_sessions();
        fs::create_dir_all(&records).expect("the folder of the chats' records");
        let record = serde_json::to_vec(&record).expect("a record");
        fs::write(records.join(format!("{member}.json")), record).expect("the record");
    }

    /// The daemon ends and another one starts.
    fn starts_anew(&mut self) {
        self.duty = Offers::duty(&self.case, &self.build, &self.room);
    }

    /// The rows that the next pass offers to anybody.
    fn next(&mut self) -> BTreeSet<String> {
        let tells = self.tells().into_iter();
        let rows = tells.filter_map(|tell| match tell.of {
            Some(Matter::Row(subtask)) => Some(subtask.row),
            _ => None,
        });
        rows.collect()
    }

    /// What the next pass tells anybody.
    fn told(&mut self) -> Vec<String> {
        let tells = self.tells().into_iter();
        tells.map(|tell| tell.text).collect()
    }

    /// The messages of the next pass.
    fn tells(&mut self) -> Vec<Tell> {
        let root = self.case.folder.root();
        git(root, &["add", "-A"]);
        let message = format!("{}: plan.md", self.case.task);
        git(root, &["commit", "-q", "--allow-empty", "-m", &message]);
        self.duty
            .pass(&mut self.told, Timestamp::now())
            .expect("a pass")
    }
}

/// Break: offer a row that does not work like one that nobody built.
#[test]
fn a_row_that_does_not_work_is_offered_with_what_was_found() {
    let mut offers = Offers::new();
    offers.case.plans();
    let opened = LookOpened {
        row: "Page".into(),
        requests: BTreeSet::from([pull(pr!(21)).into()]).into(),
    };
    let ended = LookEnded {
        row: "Page".into(),
        found: Found::Fails("the list is empty\nand its head too".into()),
        shown: Vec::new(),
        unsaid: Vec::new(),
    };
    for body in [Body::from(opened), Body::from(ended)] {
        let by = session("local_manager");
        let written = offers
            .case
            .folder
            .append(&offers.case.task, &by, body, None);
        written.expect("an event");
    }
    let told = offers.told();
    let of = |row: &str| {
        let head = format!(" row {row} is free for a ");
        let text = told.iter().find(|text| text.contains(&head));
        text.expect("it is offered").as_str()
    };
    assert!(
        of("Page")
            .contains("\nIt is built, and does not work: the list is empty\n| Page: "),
        "{}",
        of("Page")
    );
    assert!(!of("Docs").contains("built"), "{}", of("Docs"));
}

/// Breaks: let a row outside be taken; hold the rows left out too; or keep a member from ending the row it has.
#[test]
fn while_work_is_held_only_a_row_left_out_is_taken() {
    let case = Case::new();
    case.plans();
    case.co(
        "dev-1",
        &["take", &case.task, "Page", "--alone", "the page first"],
    );
    case.holds(&["Fee"]);

    let report = case.home.path().join("report.md");
    fs::write(&report, "what was found\n").expect("a report");
    let report = report.display().to_string();
    case.co(
        "dev-1",
        &[
            "finish", &case.task, "Page", "--result", &report, "--part", "1=done",
        ],
    );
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
    let mut offers = Offers::new();
    offers.case.plans();
    offers.case.holds(&["Fee"]);
    assert_eq!(offers.next(), ["Fee".to_owned()].into());
    assert_eq!(offers.next(), BTreeSet::new());

    offers.starts_anew();
    assert_eq!(offers.next(), BTreeSet::new());

    offers.case.lifts();
    assert_eq!(offers.next(), ["Docs".to_owned(), "Page".to_owned()].into());
    assert_eq!(offers.next(), BTreeSet::new());
}

/// Break: offer a row that leaves its feature open where its take asks about the owner's points, and so is refused.
#[test]
fn a_row_is_offered_once_it_says_what_it_builds() {
    let case = Case::new();
    let settings = case.folder.suite().root().join("build");
    link_sample(&settings);
    let questions = settings.join("questions.toml");
    fs::remove_file(&questions).expect("the link to the sample's");
    fs::write(&questions, ASKS_BEFORE_CODE).expect("the questions");
    let mut offers = Offers::of(case, Build::at(&settings));
    offers.case.plans();
    let told = offers.told();
    let [asked] = told.as_slice() else {
        panic!("one message to the lead, not {told:?}")
    };
    assert!(
        asked.starts_with("These rows do not say which feature they serve"),
        "{asked}"
    );
    let plan = offers
        .case
        .folder
        .root()
        .join(&offers.case.task)
        .join("plan.md");
    let silent = fs::read_to_string(&plan).expect("the plan");
    let said = silent.replace("| 1 |  | open |", "| 1 | none | open |");
    assert_ne!(said, silent);
    fs::write(&plan, said).expect("the plan");
    let rows = ["Docs", "Fee", "Page"].map(str::to_owned);
    assert_eq!(offers.next(), rows.into());
}

/// Breaks: call a launched member to a row that its take refuses; or judge the take by anything but the settings in force.
#[test]
fn a_launched_member_is_called_to_its_row_once_the_take_gives_it() {
    let case = Case::new();
    case.hire("neon-1", "developer", "codex");
    let launcher = Home::at(case.home.path()).launchers().join("neon-1");
    fs::create_dir_all(&launcher).expect("the launcher's folder");
    let record = LauncherRecord {
        launcher: Some(Pid::own().read().expect("this process").start()),
        ..LauncherRecord::default()
    };
    record.save(&launcher).expect("the launcher's record");
    let settings = case.folder.suite().root().join("build");
    link_sample(&settings);
    let limits = settings.join("limits.toml");
    fs::remove_file(&limits).expect("the link to the sample's");
    let never = format!(
        "[[limit]]\nmember = \"neon-1\"\nnever = {{ repos = [\"{REPO}\"] }}\nreason = \"a test\"\n"
    );
    fs::write(&limits, never).expect("the limits");

    let mut offers = Offers::of(case, Build::at(&settings));
    offers.case.plans();
    let plan = offers
        .case
        .folder
        .root()
        .join(&offers.case.task)
        .join("plan.md");
    let free = fs::read_to_string(&plan).expect("the plan");
    let named = free.replace(
        "Fee: its part | free (developer)",
        "Fee: its part | only neon-1",
    );
    assert_ne!(named, free);
    fs::write(&plan, named).expect("the plan");
    let of_fee = |tells: Vec<Tell>| {
        let tells = tells
            .into_iter()
            .filter(|tell| tell.text.contains("row `Fee`"));
        tells.map(|tell| tell.text).collect::<Vec<_>>()
    };
    let refused = of_fee(offers.tells());
    let [why] = refused.as_slice() else {
        panic!("one message to the lead, not {refused:?}")
    };
    assert!(
        why.contains("its take would be refused") && why.contains("is not for"),
        "{why}"
    );

    fs::write(&limits, "").expect("the limits");
    offers.starts_anew();
    let called = of_fee(offers.tells());
    let [call] = called.as_slice() else {
        panic!("one call, not {called:?}")
    };
    assert!(
        call.contains(&format!("take {} Fee`", offers.case.task)),
        "{call}"
    );
    assert_eq!(of_fee(offers.tells()), Vec::<String>::new());
}

/// Breaks: call a member whose chat is in a turn; or call one between two turns twice.
#[test]
fn a_member_of_claude_code_is_called_to_its_row_between_two_turns() {
    let mut offers = Offers::new();
    offers.case.plans();
    let plan = offers
        .case
        .folder
        .root()
        .join(&offers.case.task)
        .join("plan.md");
    let free = fs::read_to_string(&plan).expect("the plan");
    let named = free.replace(
        "Fee: its part | free (developer)",
        "Fee: its part | only dev-1",
    );
    assert_ne!(named, free);
    fs::write(&plan, named).expect("the plan");
    let mut called = |status: &str| -> Vec<String> {
        offers.chats("dev-1", status);
        let tells = offers.tells().into_iter();
        let of_fee = tells.filter(|tell| tell.text.contains("row `Fee`"));
        of_fee.map(|tell| tell.address).collect()
    };
    assert_eq!(called("busy"), [""; 0]);
    assert_eq!(
        called("waiting"),
        [""; 0],
        "a question stands in its window"
    );
    assert_eq!(called("idle"), ["local_dev-1"]);
    assert_eq!(called("idle"), [""; 0], "a later pass");
}

/// Breaks: offer a free row in the middle of a turn to a member without one, where it counts as heard though nobody can take it; or
/// pass over one to whom no end of a turn names the row.
#[test]
fn a_free_row_waits_for_the_end_of_a_turn_that_names_it() {
    for (status, names_next, hears) in [
        ("busy", true, false),
        ("busy", false, true),
        ("idle", true, true),
    ] {
        let case = Case::new();
        let settings = case.folder.suite().root().join("build");
        link_sample(&settings);
        let routing = settings.join("routing.toml");
        let sample = fs::read_to_string(&routing).expect("the sample's routing");
        fs::remove_file(&routing).expect("the link to the sample's");
        let next = match names_next {
            true => "next_piece = \"all\"",
            false => "next_piece = []",
        };
        assert!(sample.contains("next_piece = []"));
        fs::write(&routing, sample.replace("next_piece = []", next))
            .expect("the routing");
        let mut offers = Offers::of(case, Build::at(&settings));
        offers.chats("dev-1", status);
        offers.chats("dev-2", status);
        offers.case.plans();
        let tells = offers.tells();
        let is_offer = |tell: &Tell| tell.text.contains(" is free for a ");
        assert_eq!(tells.iter().any(is_offer), hears, "{status}, {next}");
    }
}
