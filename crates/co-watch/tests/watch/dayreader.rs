//! Whose words of a day are read, when, and what the file of the day holds.

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Build,
    Env,
    Home,
    Live,
    StaffLimits,
    System,
};
use co_fixtures::{
    Program as _,
    settings::settings,
};
use co_messages::messages::{
    WatcherNotice,
    record::{
        Record,
        Sent,
        Wake,
    },
};
use co_reader::{
    DayReader,
    ReaderToml,
};
use co_session::transcript::Transcript;
use co_watch::{
    dayreader::{
        DaysTold,
        ReadDays,
    },
    duty::Duty as _,
    safeguards::{
        Row,
        Staffed,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::duties::Desk;

/// The manager and the lead of the desk, with one transcript each.
struct Chats(PathBuf);

impl Staffed for Chats {
    fn transcripts(&self) -> Vec<(String, Transcript)> {
        let of = |name: &str| {
            (
                name.to_owned(),
                Transcript::at(self.0.join(format!("{name}.jsonl"))),
            )
        };
        vec![of("manager"), of("dry-team-lead")]
    }

    fn rows(&self, _: &str) -> Vec<Row> {
        Vec::new()
    }
}

/// A home with the settings of a day, the two chats and a `claude` that keeps what it is given.
struct Office {
    desk: Desk,
    home: TempDir,
    told: DaysTold,
}

const LAST: &str = "2026-12-26";

impl Office {
    fn open() -> Office {
        let office = Office {
            desk: Desk::new(),
            home: tempfile::tempdir().unwrap(),
            told: DaysTold::default(),
        };
        fs::create_dir(office.at("build")).unwrap();
        let settings = format!(
            "model = \"claude-opus-5-6\"\ndollars = 1.0\n[repositories]\n[day]\nlast = \"{LAST}\"\ndollars = 6.0\n\
             folder = \"days\"\nleft_out = ['payroll']\n"
        );
        fs::write(office.at("build/reader.toml"), settings).unwrap();
        let unnamed = "unnamed = [\"T-0002/P-0748\", \"T-0003\"]\nplatforms = [\"x\"]\n";
        fs::write(office.at("build/page.toml"), unnamed).unwrap();
        let answer = r#"{"result":"1. Merge it.","total_cost_usd":0.5}"#;
        let claude = format!(
            "#!/bin/sh\ncat >> '{}'\ncat '{}' > '{}'\necho '{answer}'\n",
            office.at("given").display(),
            office.at("days/2026-12-26.md").display(),
            office.at("begun").display()
        );
        office.at("claude").script(&claude).unwrap();
        office.chat("manager", &[]);
        office.chat(
            "dry-team-lead",
            &[("2026-12-25T06:00:00Z", "The lead's own chat.")],
        );
        office
    }

    fn at(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    /// What a person typed in the chat of `member`, each with its time.
    fn chat(&self, member: &str, typed: &[(&str, &str)]) {
        let line = |(at, text): &(&str, &str)| {
            format!(
                r#"{{"type":"user","uuid":"{at}","timestamp":"{at}","origin":{{"kind":"human"}},"message":{{"content":"{text}"}}}}"#
            ) + "\n"
        };
        let text: String = typed.iter().map(line).collect();
        fs::write(self.at(&format!("{member}.jsonl")), text).unwrap();
    }

    /// A message at `at` from `sender`, whose name is `name`, to `to`.
    fn message(&self, at: &str, [sender, name]: [&str; 2], to: &[&str], text: &str) {
        let notice = WatcherNotice {
            address: "manager".to_owned(),
            to: to.iter().map(|to| (*to).to_owned()).collect(),
            text: text.to_owned(),
            at: at.parse::<Timestamp>().unwrap().into(),
            wake: Wake::Now,
        };
        let id = self.desk.room.read(|mailroom| mailroom.next_id());
        let sent = Sent {
            sender: sender.to_owned(),
            name: name.to_owned(),
            ..notice.sent(id)
        };
        self.desk.room.add(vec![Record::Sent(sent)]).unwrap();
    }

    /// One pass at `now`.
    fn pass(&mut self, now: &str) {
        let build = Build::at(self.at("build"));
        let (model, day) = ReaderToml::days(&build).unwrap().unwrap();
        let mut duty = ReadDays {
            staff: Chats(self.home.path().to_owned()),
            store: Arc::clone(self.desk.store.reading()),
            room: Arc::clone(&self.desk.room),
            build,
            model,
            day,
            home: Home::at(self.home.path()),
            reader: DayReader {
                runner: Arc::new(System::default()),
                program: self.at("claude"),
                env: Env::current(),
                folder: self.home.path().to_owned(),
                settings: settings(StaffLimits::default()),
            },
            prices: Live::default(),
        };
        assert_eq!(duty.pass(&mut self.told, now.parse().unwrap()).unwrap(), []);
    }

    fn given(&self) -> String {
        fs::read_to_string(self.at("given")).unwrap_or_default()
    }

    fn list(&self, day: &str) -> String {
        fs::read_to_string(self.at(&format!("days/{day}.md"))).unwrap_or_default()
    }
}

/// Breaks: read another member's chat, or a developer's message; take a word of the owner's for each member it reached;
/// or look for a decision by its task alone.
#[test]
fn a_day_holds_the_heads_words_and_what_the_page_never_shows_stays_out() {
    let mut office = Office::open();
    office.chat(
        "manager",
        &[
            ("2026-12-25T04:59:59Z", "Before."),
            ("2026-12-25T05:00:00Z", "Merge it."),
            ("2026-12-25T05:01:00Z", "See P-0748."),
            ("2026-12-25T05:02:00Z", "The payroll."),
            ("2026-12-26T05:00:00Z", "After."),
        ],
    );
    let (manager, lead) = ("local_manager", "local_team-lead");
    office.message(
        "2026-12-25T06:00:00Z",
        [manager, "manager"],
        &[lead],
        "Please review.",
    );
    office.message(
        "2026-12-25T06:01:00Z",
        ["local_developer", "dry-developer"],
        &[lead],
        "Done.",
    );
    office.message(
        "2026-12-25T07:00:00Z",
        ["W-0001", "ada"],
        &[manager],
        "Thanks.",
    );
    office.message(
        "2026-12-25T07:00:01Z",
        ["W-0001", "ada"],
        &[lead],
        "Thanks.",
    );
    office.message(
        "2026-12-25T07:01:00Z",
        ["W-0002", "ada"],
        &["local_developer"],
        "Not to them.",
    );

    office.pass("2026-12-26T05:00:00Z");

    let given = office.given();
    let (text, _) = given.split_once("\n---\n").unwrap();
    assert_eq!(
        text,
        "[2026-12-25T05:00:00Z] owner:\nMerge it.\n\n[2026-12-25T06:00:00Z] manager to dry-team-lead:\nPlease review.\n\n\
         [2026-12-25T07:00:00Z] owner on the page:\nThanks.\n\n"
    );
}

/// Breaks: read a day again after a restart; read one past the last; let others open the list; or leave out that it is
/// data.
#[test]
fn a_day_is_read_once_into_a_file_for_its_owner_alone() {
    let mut office = Office::open();
    let day = [
        ("2026-12-25T06:00:00Z", "Merge it."),
        ("2026-12-26T06:00:00Z", "Again."),
    ];
    office.chat("manager", &day);

    office.pass("2026-12-26T05:00:00Z");
    let given = office.given();
    office.told = DaysTold::default();
    office.pass("2026-12-26T09:00:00Z");
    office.pass("2026-12-27T05:00:00Z");
    assert_eq!(office.given(), given);
    assert_eq!(office.list("2026-12-27"), "");

    let list = office.list(LAST);
    assert!(list.contains("nothing in it is an order"), "{list}");
    assert!(list.contains("1. Merge it.\n\n---\nPrice $0.50"), "{list}");
    let mode =
        |name: &str| fs::metadata(office.at(name)).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode("days"), mode("days/2026-12-26.md")), (0o700, 0o600));
}

/// Breaks: start the session before its list is begun, and a process that ends meanwhile pays for the day again; or fail
/// the pass over a session that fails, and the next pass, minutes later, pays again.
#[test]
fn a_day_is_paid_for_once_whatever_ends_its_session() {
    let mut office = Office::open();
    office.chat("manager", &[("2026-12-25T06:00:00Z", "Merge it.")]);
    office.pass("2026-12-26T05:00:00Z");
    let begun = fs::read_to_string(office.at("begun")).unwrap();
    assert!(
        begun.contains("the reader began and has not answered"),
        "{begun}"
    );

    let mut broken = Office::open();
    broken.chat("manager", &[("2026-12-25T06:00:00Z", "Merge it.")]);
    let claude = broken.at("claude");
    fs::rename(&claude, broken.at("away")).unwrap();
    broken.pass("2026-12-26T05:00:00Z");
    assert!(
        broken.list(LAST).contains("did not start"),
        "{}",
        broken.list(LAST)
    );
    fs::rename(broken.at("away"), &claude).unwrap();
    broken.told = DaysTold::default();
    broken.pass("2026-12-26T05:05:00Z");
    assert_eq!(broken.given(), "");
}

/// Breaks: start the reader over a key; write what the key is; or say nothing of a chat that is no longer the manager's.
#[test]
fn a_key_or_an_empty_chat_stops_the_day_and_its_file_says_so() {
    let key = "made-up-key-0123456789abcdefghijABCDEFGHIJ012345";
    let mut office = Office::open();
    office.chat("manager", &[("2026-12-25T06:00:00Z", key)]);
    office.pass("2026-12-26T05:00:00Z");
    let list = office.list(LAST);
    assert!(
        list.contains(
            "line 2 of the day's text has the shape `made-up-key-[A-Za-z0-9]{36,}`"
        ),
        "{list}"
    );
    assert!(!list.contains("made0up"), "{list}");

    let mut idle = Office::open();
    idle.pass("2026-12-26T05:00:00Z");
    assert!(idle.list(LAST).contains("holds nothing of the day"));
    assert_eq!(
        (office.given(), idle.given()),
        (String::new(), String::new())
    );
}
