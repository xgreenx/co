//! `page.mail` and the marks beneath it: what counts as unread, and what a mark takes away.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::sync::Arc;

use co_core::attached::{Attached, FileKind, FileName, Sum};
use co_core::daemon::Serves as _;
use co_core::{TaskId, Told};
use co_fixtures::clock::Hands;
use co_messages::messages::record::{AwaitedLater, Record};
use co_messages::messages::room::Part;
use co_messages::msg::press::routes::KeepsSeen as _;
use co_messages::word::Word;
use co_page::mail::{Mail, TaskMail, Unread};
use co_page::seen::Seen;
use co_page::talk::{Entry, TaskTalk, What};
use co_shown::Passage;

use crate::day::HIDDEN;
use crate::talk::{Said, question, task};

/// What the owner said and got, and how far they read, by a clock of its own.
struct Desk {
    said: Said,
    clock: Hands,
    seen: Arc<Seen>,
}

impl Desk {
    /// The file of the marks begins at `began`, and it is past every entry then.
    fn open(began: &str) -> Desk {
        let said = Said::open();
        let clock = Hands::at(began.parse().expect("a moment"));
        let seen = Arc::new(Desk::marks(&said, &clock));
        clock.set("2027-02-01T00:00:00Z".parse().expect("a moment"));
        Desk { said, clock, seen }
    }

    fn marks(said: &Said, clock: &Hands) -> Seen {
        let folder = said.page.home.path().join("words");
        Seen::open(&folder, Arc::clone(&said.mail.room), Arc::new(clock.clone()))
    }

    /// The daemon starts anew.
    fn again(&mut self) {
        self.seen = Arc::new(Desk::marks(&self.said, &self.clock));
    }

    fn mail(&self) -> Vec<TaskMail> {
        let route = Unread {
            talk: Arc::new(TaskTalk {
                clock: Arc::new(self.clock.clone()),
                ..self.said.route()
            }),
            seen: Arc::clone(&self.seen),
        };
        let Mail { tasks } = route.serve(()).expect("the mail");
        tasks
    }

    /// The owner asks about T-0001 as the word `n`, and dev-1 answers `text`.
    fn answered(&self, n: u32, text: &str) {
        let word = Word::About {
            task: task("T-0001"),
            text: "Is it dry?".into(),
        };
        let id = self.said.say(n, word);
        self.said.answer(id, "M-0001".parse().expect("an id"), text);
    }

    /// The newest entry of T-0001's talk.
    fn newest(&self) -> Entry {
        self.said.of("T-0001").entries.remove(0)
    }

    fn reads(&self, entry: &Entry) {
        let marked = self.seen.seen(&task("T-0001"), &entry.place.to_string());
        marked.expect("a mark");
    }
}

fn unread(unread: usize, asks: bool) -> Vec<TaskMail> {
    let task: TaskId = task("T-0001");
    vec![TaskMail { task, unread, asks }]
}

/// Breaks: count the owner's own word, or forget a mark when the daemon starts anew.
#[test]
fn an_answer_is_unread_until_the_owner_was_shown_it() {
    let mut desk = Desk::open("2026-01-01T00:00:00Z");
    desk.answered(1, "It is.");
    assert_eq!(desk.mail(), unread(1, false));

    let first = desk.newest();
    desk.reads(&first);
    assert_eq!(desk.mail(), []);
    assert_eq!(
        desk.said.mail.room.moves(Part::Answers),
        1,
        "every open page hears of it"
    );
    desk.again();
    assert_eq!(desk.mail(), []);

    desk.answered(2, "Still.");
    assert_eq!(desk.mail(), unread(1, false));
    let last = desk.newest();
    desk.reads(&last);
    desk.reads(&first);
    assert_eq!(desk.mail(), [], "a mark never goes back");
    assert_eq!(desk.said.mail.room.moves(Part::Answers), 2, "nothing moved");
}

/// Break: begin the file without a moment, and all that was ever said is unread on the first day.
#[test]
fn what_was_said_before_the_file_began_is_read() {
    let mut desk = Desk::open("2027-01-15T00:00:00Z");
    desk.answered(1, "It is.");
    assert_eq!(desk.mail(), []);
    desk.again();
    assert_eq!(desk.mail(), []);
}

/// Breaks: let a question go once it is read, leave it out of the talk, or say that it waits while it is put off.
#[test]
fn a_question_waits_until_it_ends_read_or_not() {
    let desk = Desk::open("2026-01-01T00:00:00Z");
    desk.said.asks(question());
    assert_eq!(desk.mail(), unread(1, true));
    let entry = desk.newest();
    assert!(matches!(&entry.what, What::Question { n: 1, .. }), "{entry:?}");
    desk.reads(&entry);
    assert_eq!(desk.mail(), unread(0, true));
    let later = AwaitedLater {
        n: 1,
        at: "2027-02-01T00:00:00+00:00".parse().expect("a moment"),
        until: Some("2027-02-02T00:00:00+00:00".parse().expect("a moment")),
        word: "W-0001".parse().expect("a word's number"),
    };
    let put_off = desk.said.mail.room.add(vec![Record::AwaitedLater(later)]);
    put_off.expect("put off");
    assert_eq!(desk.mail(), []);
    desk.clock.set("2027-02-02T00:00:00Z".parse().expect("a moment"));
    assert_eq!(desk.mail(), unread(0, true));
}

/// Breaks: leave a note out of the talk or the count, name its writer by the session, or lose its file.
#[test]
fn a_members_note_stands_in_the_talk_and_is_unread() {
    let desk = Desk::open("2026-01-01T00:00:00Z");
    let picture = Attached {
        sum: Sum::from([7; 32]),
        name: FileName::from("oven.png".to_owned()),
        kind: FileKind::Png,
        size: 2_048,
    };
    let told = Told {
        text: "The oven is in.".into(),
        files: vec![picture.clone()],
    };
    desk.said.page.log("T-0001", 60, "local_dev", told.into());
    assert_eq!(desk.mail(), unread(1, false));
    let entry = desk.newest();
    let What::Note { by, text, files } = &entry.what else {
        panic!("{entry:?}")
    };
    assert_eq!(by.as_ref().map(ToString::to_string).as_deref(), Some("dev-1"));
    assert_eq!(text.as_ref().map(Passage::as_str), Some("The oven is in."));
    assert_eq!(files, &[picture]);
    desk.reads(&entry);
    assert_eq!(desk.mail(), []);
}

/// Breaks: count each merge of a day, or let one that the page never names count or give the day its place.
#[test]
fn what_merged_on_one_day_is_one_line() {
    let desk = Desk::open("2026-01-01T00:00:00Z");
    let pull = |number: u32| format!("https://github.com/acme/shop/pull/{number}");
    desk.said.page.merges("T-0001", 60, HIDDEN);
    assert_eq!(desk.mail(), []);
    desk.said.page.merges("T-0001", 120, &pull(1));
    desk.said.page.merges("T-0001", 180, &pull(2));
    assert_eq!(desk.mail(), unread(1, false));
    let entry = desk.newest();
    let What::Merged { prs } = &entry.what else {
        panic!("{entry:?}")
    };
    let named: Vec<String> = prs.iter().map(ToString::to_string).collect();
    assert_eq!(named, [pull(1), pull(2)]);
    assert!(!entry.place.to_string().contains(HIDDEN), "{}", entry.place);
    desk.reads(&entry);
    desk.said.page.merges("T-0001", 240, &pull(3));
    assert_eq!(desk.mail(), [], "a day is unread once");
}

/// Breaks: take a place that is still to come, or one that is none.
#[test]
fn a_mark_stands_at_a_moment_that_has_passed() {
    let desk = Desk::open("2026-01-01T00:00:00Z");
    desk.answered(1, "It is.");
    for place in ["2027-03-01T00:00:00/M-0001", "9999-12-31T23:59:59/M-0001", "tomorrow"] {
        desk.seen.seen(&task("T-0001"), place).expect_err("no mark");
    }
    assert_eq!(desk.mail(), unread(1, false));
}

/// Break: refuse the whole file for a line that was cut short as the daemon stopped, or for one of a kind that a later
/// `co` wrote.
#[test]
fn a_mark_cut_short_goes_and_the_others_stand() {
    let mut desk = Desk::open("2026-01-01T00:00:00Z");
    desk.answered(1, "It is.");
    desk.reads(&desk.newest());
    let file = desk.said.page.home.path().join("words/seen.jsonl");
    let whole = fs::read_to_string(&file).expect("the marks");
    let mut log = OpenOptions::new().append(true).open(&file).expect("the file");
    log.write_all(b"{\"seen\":{\"ta").expect("half a line");
    desk.again();
    assert_eq!(desk.mail(), []);
    assert_eq!(fs::read_to_string(&file).expect("the marks"), whole);
    let mut log = OpenOptions::new().append(true).open(&file).expect("the file");
    writeln!(log, r#"{{"starred":{{"task":"T-0001"}}}}"#).expect("a later kind");
    desk.again();
    assert_eq!(desk.mail(), []);
}
