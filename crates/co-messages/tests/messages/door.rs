//! The door of the owner's page: who gets in, on what, and what is kept of it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use co_core::{Clock, Refusal};
use co_fixtures::member_name;
use co_messages::answer::Asking;
use co_messages::door::{
    BrowserIn, BrowserLabel, Chats, Door, DoorError, Entered, EntryCode, Knock, Knocked, LetIn, Look, Pass,
};
use co_messages::members::{Reach, Staff};
use co_session::prompt::Prompted;
use co_store::roster::Directory;
use jiff::{SignedDuration, Timestamp};
use tempfile::TempDir;

pub(crate) const BOSS: &str = "local_boss";
pub(crate) const DEV: &str = "local_dev";

/// A clock the test moves.
pub(crate) struct Hands(pub(crate) Mutex<Timestamp>);

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        *self.0.lock().expect("the clock")
    }
}

/// The company: one manager, one developer, and what a person typed to each.
#[derive(Default)]
pub(crate) struct Office(Mutex<BTreeMap<String, Vec<Prompted>>>);

impl Staff for Office {
    fn reach(&self) -> Result<Reach, Refusal> {
        Ok(Reach {
            directory: Arc::new(Directory {
                roles: BTreeMap::from([("manager".to_owned(), BTreeSet::from([BOSS.to_owned()]))]),
                ..Directory::default()
            }),
        })
    }
}

impl Office {
    /// Puts a prompt of `words` into `member`'s conversation, sent at `at`.
    pub(crate) fn said(&self, member: &str, words: &str, person: bool, at: Timestamp) {
        let prompt = Prompted {
            uuid: "u-1".to_owned(),
            at: SystemTime::from(at),
            person,
            words: words.to_owned(),
            cwd: String::new(),
        };
        let mut typed = self.0.lock().expect("the chats");
        typed.entry(member.to_owned()).or_default().push(prompt);
    }
}

impl Chats for Office {
    fn typed(&self, member: &str) -> Result<Vec<Prompted>, Refusal> {
        let typed = self.0.lock().expect("the chats");
        Ok(typed.get(member).cloned().unwrap_or_default())
    }
}

pub(crate) struct Desk {
    folder: TempDir,
    clock: Arc<Hands>,
    office: Arc<Office>,
    pub(crate) door: Arc<Door>,
}

pub(crate) fn label(text: &str) -> BrowserLabel {
    text.parse().expect("a browser's name")
}

pub(crate) fn asking(member: &str) -> Asking {
    Asking {
        name: member_name("me"),
        member: member.parse().expect("a session"),
        session: member.parse().expect("a session"),
    }
}

impl Desk {
    pub(crate) fn new() -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        let clock = Arc::new(Hands(Mutex::new("2026-12-18T12:00:00Z".parse().expect("a moment"))));
        let office = Arc::new(Office::default());
        let door = Arc::new(Door::open(
            folder.path().join(Door::FILE),
            office.clone(),
            office.clone(),
            clock.clone(),
        ));
        Desk {
            folder,
            clock,
            office,
            door,
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.path().join(Door::FILE)
    }

    /// The daemon started anew on the same file.
    fn restart(&mut self) {
        self.door = Arc::new(Door::open(
            self.file(),
            self.office.clone(),
            self.office.clone(),
            self.clock.clone(),
        ));
    }

    pub(crate) fn wind(&self, by: SignedDuration) {
        *self.clock.0.lock().expect("the clock") += by;
    }

    fn knock(&self) -> Knocked {
        let knock = Knock {
            device: label("100.64.0.7"),
            browser: label("Safari on macOS"),
        };
        self.door.knock(knock).expect("a code")
    }

    /// Puts a prompt of `words` into `member`'s conversation now.
    fn said(&self, member: &str, words: &str, person: bool) {
        self.office.said(member, words, person, self.clock.now());
    }

    fn let_in(&self, member: &str, code: &EntryCode, name: &str) -> Result<BrowserIn, DoorError> {
        let ask = LetIn {
            code: code.clone(),
            name: label(name),
        };
        self.door.let_in(&asking(member), ask)
    }

    /// The passes to look and to press of a browser let in under `name`, and the pass of its knock.
    pub(crate) fn inside(&self, name: &str) -> (Pass, Pass, Pass) {
        let Knocked { code, pass, .. } = self.knock();
        self.said(BOSS, &format!("let it in: {code}"), true);
        self.let_in(BOSS, &code, name).expect("let in");
        let Entered::In { look, press, .. } = self.door.enter(&pass).expect("an answer") else {
            panic!("{name} is not let in");
        };
        (look, press, pass)
    }

    /// The browser that looks with `pass`.
    fn looks(&self, pass: &Pass, uses: bool) -> Option<String> {
        let look = Look {
            pass: pass.clone(),
            uses,
        };
        self.door.look(&look).expect("an answer").map(|name| name.to_string())
    }
}

/// Breaks: give the pass to look for the one to press, or keep the pass of the knock alive after the first look.
#[test]
fn a_browser_is_let_in_once_on_the_code_the_owner_typed() {
    let mut desk = Desk::new();
    let Knocked { code, pass, until } = desk.knock();
    assert_eq!(desk.door.enter(&pass).expect("an answer"), Entered::Waits { until });
    desk.said(
        BOSS,
        &format!("Mine is {}, please.", code.to_string().to_lowercase()),
        true,
    );
    let inside = desk.let_in(BOSS, &code, "Safari, this Mac").expect("let in");
    assert_eq!(inside.knock.browser, label("Safari on macOS"));
    desk.restart();

    let entered = desk.door.enter(&pass).expect("an answer");
    assert_eq!(desk.door.enter(&pass).expect("an answer"), entered);
    let Entered::In { name, look, press } = entered else {
        panic!("it is let in");
    };
    assert_eq!(name, label("Safari, this Mac"));
    assert_eq!(desk.looks(&press, true), None);
    assert_eq!(desk.looks(&pass, true), None);
    assert_eq!(desk.looks(&look, true).as_deref(), Some("Safari, this Mac"));
    assert_eq!(desk.door.enter(&pass).expect("an answer"), Entered::Gone);
    let kept = fs::read_to_string(desk.file()).expect("the file");
    assert!(
        !kept.contains("salt"),
        "nothing is left to make the passes with: {kept}"
    );
    let again = desk.let_in(BOSS, &code, "Another").expect_err("a code lets in once");
    assert!(matches!(again, DoorError::NoCode(_)), "{again}");
}

/// Breaks: take a prompt the app wrote, a pasted text, one from before the knock or one to another member; say of a
/// pasted code that nobody typed it; or find the code inside a longer word.
#[test]
fn a_code_counts_only_as_the_owner_types_it_to_the_manager_who_uses_it() {
    let desk = Desk::new();
    let refused = |code: &EntryCode| {
        let refused = desk.let_in(BOSS, code, "Safari").expect_err("nobody typed it");
        assert!(matches!(refused, DoorError::Untyped(_)), "{refused}");
    };
    let first = desk.knock().code;
    desk.said(BOSS, "go on", true);
    refused(&first);
    desk.said(BOSS, &format!("a message: {first}"), false);
    refused(&first);
    desk.said(
        BOSS,
        &format!("<pasted_content id=\"1\">{first}</pasted_content> what is it?"),
        true,
    );
    let pasted = desk.let_in(BOSS, &first, "Safari").expect_err("it was pasted");
    assert!(matches!(pasted, DoorError::Pasted(_)), "{pasted}");
    let second = desk.knock().code;
    refused(&second);
    desk.said(DEV, &second.to_string(), true);
    refused(&second);
    desk.said(BOSS, &format!("x{second}y"), true);
    refused(&second);

    desk.said(BOSS, &first.to_string(), true);
    let member = desk.let_in(DEV, &first, "Safari").expect_err("a developer");
    assert!(matches!(member, DoorError::NotManager), "{member}");
    desk.let_in(BOSS, &first, "Safari").expect("let in");
}

/// Break: compare no time, and a code from an older line lets in a browser that drew the same one later.
#[test]
fn a_code_typed_before_the_browser_asked_counts_for_nothing() {
    let desk = Desk::new();
    let Knocked { code, .. } = desk.knock();
    desk.wind(SignedDuration::from_secs(-1));
    desk.said(BOSS, &code.to_string(), true);
    desk.wind(SignedDuration::from_secs(1));
    let refused = desk.let_in(BOSS, &code, "Safari").expect_err("typed too early");
    assert!(matches!(refused, DoorError::Untyped(_)), "{refused}");
}

/// Breaks: leave a browser that was taken out its passes, or the pass of its knock.
#[test]
fn a_browser_taken_out_opens_nothing_more() {
    let mut desk = Desk::new();
    let (look, press, pass) = desk.inside("Safari");
    let member = desk.door.put_out(&asking(DEV), &label("Safari"));
    assert!(matches!(member, Err(DoorError::NotManager)));
    desk.door.put_out(&asking(BOSS), &label("Safari")).expect("out");
    for restarted in [false, true] {
        if restarted {
            desk.restart();
        }
        assert_eq!(desk.looks(&look, true), None);
        assert_eq!(desk.looks(&press, true), None);
        assert_eq!(desk.door.enter(&pass).expect("an answer"), Entered::Gone);
    }
    let gone = desk.door.put_out(&asking(BOSS), &label("Safari"));
    assert!(matches!(gone, Err(DoorError::NoBrowser(_))));
}

/// Breaks: let a code last longer, count no waiting browser out, or give the newest away for an older one.
#[test]
fn a_code_ends_after_ten_minutes_or_behind_five_newer_ones() {
    let desk = Desk::new();
    let first = desk.knock();
    let newer: Vec<Knocked> = (0..5).map(|_| desk.knock()).collect();
    assert_eq!(desk.door.enter(&first.pass).expect("an answer"), Entered::Gone);
    let last = newer.last().expect("five");
    let waits = desk.door.enter(&last.pass).expect("an answer");
    assert_eq!(waits, Entered::Waits { until: last.until });
    assert_eq!(desk.door.list(&asking(BOSS)).expect("a list").waiting.len(), 5);

    desk.said(BOSS, &last.code.to_string(), true);
    desk.wind(SignedDuration::from_mins(10));
    assert_eq!(desk.door.enter(&last.pass).expect("an answer"), Entered::Gone);
    let late = desk.let_in(BOSS, &last.code, "Safari").expect_err("too late");
    assert!(matches!(late, DoorError::NoCode(_)), "{late}");
    assert!(desk.door.list(&asking(BOSS)).expect("a list").waiting.is_empty());
}

/// Break: keep the way in open for a browser that never came, and its knock's pass is worth both others for good.
#[test]
fn a_browser_let_in_that_never_looks_is_out_after_ten_minutes() {
    let desk = Desk::new();
    let Knocked { code, pass, .. } = desk.knock();
    desk.said(BOSS, &code.to_string(), true);
    desk.wind(SignedDuration::from_mins(9));
    desk.let_in(BOSS, &code, "Safari").expect("let in");
    desk.wind(SignedDuration::from_mins(9));
    let Entered::In { look, .. } = desk.door.enter(&pass).expect("an answer") else {
        panic!("it has ten minutes from when it was let in");
    };
    desk.wind(SignedDuration::from_mins(1));
    assert_eq!(desk.door.enter(&pass).expect("an answer"), Entered::Gone);
    assert_eq!(desk.looks(&look, true), None);
    assert!(desk.door.list(&asking(BOSS)).expect("a list").inside.is_empty());
}

/// Break: take a page that stands open for one the owner uses, and its browser stays let in for good.
#[test]
fn a_browser_nobody_uses_for_thirty_days_is_out() {
    let days = |n: i64| SignedDuration::from_hours(24 * n);
    let desk = Desk::new();
    let (used, ..) = desk.inside("Used");
    let (open, ..) = desk.inside("Open");
    for (name, pass) in [("Used", &used), ("Open", &open)] {
        assert_eq!(desk.looks(pass, true).as_deref(), Some(name));
    }
    desk.wind(days(20));
    assert_eq!(desk.looks(&used, true).as_deref(), Some("Used"));
    assert_eq!(desk.looks(&open, false).as_deref(), Some("Open"));
    desk.wind(days(10));
    assert_eq!(desk.looks(&used, false).as_deref(), Some("Used"));
    assert_eq!(desk.looks(&open, false), None);
    let inside = desk.door.list(&asking(BOSS)).expect("a list").inside;
    assert_eq!(
        inside.iter().map(|one| one.name.to_string()).collect::<Vec<_>>(),
        ["Used"]
    );
    // The name of one that is out is free again.
    desk.inside("Open");
    let taken = desk.knock().code;
    desk.said(BOSS, &taken.to_string(), true);
    let taken = desk.let_in(BOSS, &taken, "Used").expect_err("a name in use");
    assert!(matches!(taken, DoorError::Taken(_)), "{taken}");
}

/// Breaks: write a pass into the file or into a log, or leave the file readable by others.
#[test]
fn no_pass_stands_in_the_file_or_in_a_log() {
    let desk = Desk::new();
    let (look, press, pass) = desk.inside("Safari");
    let kept = fs::read_to_string(desk.file()).expect("the file");
    let mode = fs::metadata(desk.file()).expect("the file").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    for pass in [look, press, pass] {
        assert_eq!(format!("{pass:?}"), "Pass(..)");
        assert!(!kept.contains(&String::from(pass)), "{kept}");
    }
}

/// Break: take a file that does not read for an empty one, and the next browser let in writes the others out of it.
#[test]
fn a_file_that_does_not_read_lets_nobody_in_and_stays_as_it_is() {
    let mut desk = Desk::new();
    let (look, ..) = desk.inside("Safari");
    for text in ["{", r#"{"v":2,"browsers":[]}"#] {
        fs::write(desk.file(), text).expect("the file");
        desk.restart();
        let ask = Look {
            pass: look.clone(),
            uses: true,
        };
        assert!(matches!(desk.door.look(&ask), Err(DoorError::Unread(_))));
        let knock = Knock {
            device: label("100.64.0.7"),
            browser: label("Safari"),
        };
        assert!(matches!(desk.door.knock(knock), Err(DoorError::Unread(_))));
        assert_eq!(fs::read_to_string(desk.file()).expect("the file"), text);
    }
}

/// Break: take any text, and a browser's claim writes a line of its own into a manager's terminal.
#[test]
fn a_claim_of_a_browser_is_short_and_plain() {
    for text in [
        "",
        " Safari",
        "Safari\n",
        "Safari\u{202e}",
        "\u{1b}[2J",
        &"a".repeat(61),
    ] {
        assert!(text.parse::<BrowserLabel>().is_err(), "{text:?}");
    }
    for text in ["K7P4Q2M", "K7P4-Q2M1", "K7P4--Q2MX", "K7-P4Q2MX", "K7P4 Q2MX"] {
        assert!(text.parse::<EntryCode>().is_err(), "{text:?}");
    }
    let code: EntryCode = "k7p4q2mx".parse().expect("a code");
    assert_eq!(code.to_string(), "K7P4-Q2MX");
}
