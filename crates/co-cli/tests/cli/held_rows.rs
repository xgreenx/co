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
    LookEnded,
    LookOpened,
};
use co_fixtures::{
    pr,
    store::git,
    tasks::{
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
        room::Room,
    },
};
use co_watch::{
    duty::Duty as _,
    resolved::{
        Resolved,
        ResolvedTold,
    },
};
use jiff::Timestamp;

use crate::held_but::Case;

/// The duty that offers the rows of `case`.
struct Offers {
    case: Case,
    room: Arc<Room>,
    duty: Resolved<LiveOffers>,
    told: ResolvedTold,
}

impl Offers {
    /// One that has offered what stood before any row was free.
    fn new() -> Offers {
        let case = Case::new();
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
            duty: Offers::duty(&case, &room),
            told: ResolvedTold::default(),
            room,
            case,
        };
        offers.next();
        offers
    }

    fn duty(case: &Case, room: &Arc<Room>) -> Resolved<LiveOffers> {
        let build = Build::compiled();
        let store = Some(case.folder.root().to_owned());
        let daemon =
            Daemon::at(&build, Home::at(case.home.path()), store).expect("a daemon");
        let kept = Arc::new(KeptStaff::of(Arc::clone(case.folder.shared().reading())));
        daemon.resolved(room, &kept)
    }

    /// The daemon ends and another one starts.
    fn starts_anew(&mut self) {
        self.duty = Offers::duty(&self.case, &self.room);
    }

    /// The rows that the next pass offers to anybody.
    fn next(&mut self) -> BTreeSet<String> {
        let told = self.told();
        let rows = told.iter().filter_map(|text| {
            let before = text.split_once(" is free for a ")?.0;
            Some(before.rsplit(' ').next()?.to_owned())
        });
        rows.collect()
    }

    /// What the next pass tells anybody.
    fn told(&mut self) -> Vec<String> {
        let root = self.case.folder.root();
        git(root, &["add", "-A"]);
        let message = format!("{}: plan.md", self.case.task);
        git(root, &["commit", "-q", "--allow-empty", "-m", &message]);
        let tells = self
            .duty
            .pass(&mut self.told, Timestamp::now())
            .expect("a pass");
        tells.into_iter().map(|tell| tell.text).collect()
    }
}

/// Break: offer a row that a look opened again like one that nobody built.
#[test]
fn a_row_that_a_look_opened_again_is_offered_with_what_was_found() {
    let mut offers = Offers::new();
    offers.case.plans();
    let opened = LookOpened {
        row: "Page".into(),
        requests: BTreeSet::from([pull(pr!(21)).into()]).into(),
    };
    let ended = LookEnded {
        row: "Page".into(),
        found: Found::Fails("the list is empty\nand its head too".into()),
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
            .contains("\nIt is built; the last look found: the list is empty\n| Page: "),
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
