//! `page.mail` and the marks beneath it: what counts as unread, and what a mark takes away.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    sync::Arc,
};

use co_core::{
    TaskId,
    Told,
    attached::{
        Attached,
        FileKind,
        FileName,
        Sum,
    },
    daemon::Serves as _,
};
use co_fixtures::clock::Hands;
use co_messages::{
    messages::room::Part,
    msg::press::routes::KeepsSeen as _,
    word::Word,
};
use co_page::{
    mail::{
        Mail,
        TaskMail,
        Unread,
    },
    seen::Seen,
    talk::{
        Entry,
        What,
    },
};
use co_shown::Passage;

use crate::{
    day::HIDDEN,
    talk::{
        Said,
        finished,
        question,
        task,
    },
};

/// What the owner said and got, and how far they read, by a clock of its own.
pub(crate) struct Desk {
    pub(crate) said: Said,
    clock: Hands,
    pub(crate) seen: Arc<Seen>,
}

impl Desk {
    /// The file of the marks begins at `began`, and it is past every entry then.
    pub(crate) fn open(began: &str) -> Desk {
        let said = Said::open();
        let clock = Hands::at(began.parse().expect("a moment"));
        let seen = Arc::new(Desk::marks(&said, &clock));
        clock.set("2027-02-01T00:00:00Z".parse().expect("a moment"));
        Desk { said, clock, seen }
    }

    fn marks(said: &Said, clock: &Hands) -> Seen {
        let folder = said.page.home.path().join("words");
        Seen::open(
            &folder,
            Arc::clone(&said.mail.room),
            Arc::new(clock.clone()),
        )
    }

    /// The daemon starts anew.
    fn again(&mut self) {
        self.seen = Arc::new(Desk::marks(&self.said, &self.clock));
    }

    fn mail(&self) -> Vec<TaskMail> {
        let route = Unread {
            talk: Arc::new(self.said.route()),
            seen: Arc::clone(&self.seen),
        };
        let Mail { mut tasks } = route.serve(()).expect("the mail");
        for task in &mut tasks {
            task.rows.clear();
        }
        tasks
    }

    /// The rows of T-0001 with something unread.
    fn rows(&self) -> Vec<(String, usize)> {
        let route = Unread {
            talk: Arc::new(self.said.route()),
            seen: Arc::clone(&self.seen),
        };
        let Mail { tasks } = route.serve(()).expect("the mail");
        let rows = tasks.into_iter().flat_map(|task| task.rows);
        rows.map(|at| (at.row.to_string(), at.unread)).collect()
    }

    /// The owner asks about T-0001 as the word `n`, and dev-1 answers `text`.
    fn answered(&self, n: u32, text: &str) {
        self.answered_at(None, n, text);
    }

    /// The same at the row `row`.
    pub(crate) fn answered_at(&self, row: Option<&str>, n: u32, text: &str) {
        let word = Word::About {
            task: task("T-0001"),
            row: row.map(|row| row.parse().expect("a row")),
            text: "Is it dry?".into(),
        };
        let id = self.said.say(n, word);
        self.said.answer(id, "M-0001".parse().expect("an id"), text);
    }

    /// The newest entry of T-0001's talk.
    pub(crate) fn newest(&self) -> Entry {
        self.said.of("T-0001").entries.remove(0)
    }

    fn reads(&self, entry: &Entry) {
        let marked = self
            .seen
            .seen(&task("T-0001"), None, &entry.place.to_string());
        marked.expect("a mark");
    }
}

fn unread(unread: usize) -> Vec<TaskMail> {
    let task: TaskId = task("T-0001");
    vec![TaskMail {
        task,
        unread,
        rows: Vec::new(),
    }]
}

/// Breaks: count the owner's own word, or forget a mark when the daemon starts anew.
#[test]
fn an_answer_is_unread_until_the_owner_was_shown_it() {
    let mut desk = Desk::open("2026-01-01T00:00:00Z");
    desk.answered(1, "It is.");
    assert_eq!(desk.mail(), unread(1));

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
    assert_eq!(desk.mail(), unread(1));
    let last = desk.newest();
    desk.reads(&last);
    desk.reads(&first);
    assert_eq!(desk.mail(), [], "a mark never goes back");
    assert_eq!(desk.said.mail.room.moves(Part::Answers), 2, "nothing moved");
}

/// Breaks: let a mark at a row take the whole talk's; forget it when the daemon starts anew; or count what was read in the
/// whole talk as unread at its row.
#[test]
fn an_answer_at_a_row_is_read_there_or_in_the_whole_talk() {
    let mut desk = Desk::open("2026-01-01T00:00:00Z");
    desk.answered(1, "It is.");
    desk.answered_at(Some("Oven"), 2, "It is off.");
    desk.answered_at(Some("Door"), 3, "It is shut.");
    assert_eq!(desk.mail(), unread(3));
    let last = desk.newest();
    let oven = "Oven".parse().expect("a row");
    let marked = desk
        .seen
        .seen(&task("T-0001"), Some(&oven), &last.place.to_string());
    marked.expect("a mark");
    assert_eq!(
        desk.mail(),
        unread(2),
        "those of the other row and of none stay unread"
    );
    desk.again();
    assert_eq!(desk.mail(), unread(2));
    desk.answered_at(Some("Oven"), 4, "Still.");
    assert_eq!(desk.mail(), unread(3));
    assert_eq!(
        desk.rows(),
        [("Door".to_owned(), 1), ("Oven".to_owned(), 1)],
        "what was read at its row counts there no more"
    );
    desk.reads(&desk.newest());
    assert_eq!(desk.mail(), []);
}

/// A row's count has each entry of its talk, also once the row is done and no table has it. Breaks: count the answers alone;
/// count at one row what stands at another or at none; leave out a row that ended; or keep unread at a row what was read in
/// the whole talk.
#[test]
fn what_is_unread_at_a_row_is_all_that_its_talk_has() {
    let desk = Desk::open("2026-01-01T00:00:00Z");
    let page = &desk.said.page;
    let url = "https://github.com/acme/shop/pull/2";
    page.merged_for(60, url, ["Oven", "Door"]);
    for (second, row) in [(70, Some("Oven")), (71, None)] {
        let told = Told {
            text: "It is in.".into(),
            files: Vec::new(),
            row: row.map(str::to_owned),
            late: None,
        };
        page.log("T-0001", second, "local_dev", told.into());
    }
    page.log("T-0001", 80, "local_dev", finished("Oven", None));
    desk.said.asks_at(Some("Door"), question());
    desk.answered_at(Some("Oven"), 1, "It is off.");
    assert_eq!(desk.mail(), unread(6));
    assert_eq!(
        desk.rows(),
        [("Door".to_owned(), 2), ("Oven".to_owned(), 4)]
    );
    desk.reads(&desk.newest());
    assert_eq!(desk.rows(), []);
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

/// Breaks: let a question go once it is read, or leave it out of the talk.
#[test]
fn a_question_is_unread_once_and_stays_in_the_talk() {
    let desk = Desk::open("2026-01-01T00:00:00Z");
    desk.said.asks(question());
    assert_eq!(desk.mail(), unread(1));
    let entry = desk.newest();
    assert!(
        matches!(&entry.what, What::Question { n: 1, .. }),
        "{entry:?}"
    );
    desk.reads(&entry);
    assert_eq!(desk.mail(), []);
    assert_eq!(desk.newest(), entry, "it stays until it ends");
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
        row: None,
        late: None,
    };
    desk.said.page.log("T-0001", 60, "local_dev", told.into());
    assert_eq!(desk.mail(), unread(1));
    let entry = desk.newest();
    let What::Note {
        by, text, files, ..
    } = &entry.what
    else {
        panic!("{entry:?}")
    };
    assert_eq!(
        by.as_ref().map(ToString::to_string).as_deref(),
        Some("dev-1")
    );
    assert_eq!(text.as_ref().map(Passage::as_str), Some("The oven is in."));
    assert_eq!(files, &[picture]);
    desk.reads(&entry);
    assert_eq!(desk.mail(), []);
}

/// Breaks: count each merge of a day; let one that the page never names count or give the day its place; or leave a merge
/// unseen that came once the day was read, or unread for good since the day stands below it.
#[test]
fn what_merged_on_one_day_is_one_line() {
    let desk = Desk::open("2026-01-01T00:00:00Z");
    let pull = |number: u32| format!("https://github.com/acme/shop/pull/{number}");
    desk.said.page.merges("T-0001", 60, HIDDEN);
    assert_eq!(desk.mail(), []);
    desk.said.page.merges("T-0001", 120, &pull(1));
    desk.said.page.merges("T-0001", 180, &pull(2));
    assert_eq!(desk.mail(), unread(1));
    let entry = desk.newest();
    let What::Merged { prs } = &entry.what else {
        panic!("{entry:?}")
    };
    let named: Vec<String> = prs.iter().map(ToString::to_string).collect();
    assert_eq!(named, [pull(1), pull(2)]);
    assert!(!entry.place.to_string().contains(HIDDEN), "{}", entry.place);
    desk.reads(&entry);
    desk.said.page.merges("T-0001", 240, &pull(3));
    assert_eq!(desk.mail(), unread(1), "it was not there");
    desk.reads(&desk.newest());
    assert_eq!(desk.mail(), []);
}

/// Break: keep a request for two rows unread at the one, or in the whole talk, once it was read at the other.
#[test]
fn a_merge_for_two_rows_is_read_at_either() {
    let desk = Desk::open("2026-01-01T00:00:00Z");
    let url = "https://github.com/acme/shop/pull/2";
    desk.said.page.merged_for(60, url, ["Oven", "Door"]);
    assert_eq!(
        desk.rows(),
        [("Door".to_owned(), 1), ("Oven".to_owned(), 1)]
    );
    let oven = "Oven".parse().expect("a row");
    let place = desk.newest().place.to_string();
    let marked = desk.seen.seen(&task("T-0001"), Some(&oven), &place);
    marked.expect("a mark");
    assert_eq!((desk.mail(), desk.rows()), (vec![], vec![]));
}

/// Breaks: count a day of a row whose merges were all read; or one day of a row twice.
#[test]
fn a_row_counts_the_days_of_its_merges_that_nobody_read() {
    const DAY: u32 = 24 * 3600;
    let desk = Desk::open("2026-01-01T00:00:00Z");
    let pull = |number: u32| format!("https://github.com/acme/shop/pull/{number}");
    desk.said.page.merged_for(60, &pull(1), ["Oven", "Door"]);
    desk.reads(&desk.newest());
    for (second, number) in [(DAY + 60, 2), (DAY + 120, 3), (2 * DAY + 60, 4)] {
        desk.said
            .page
            .merged_for(second, &pull(number), ["Oven", "Lamp"]);
    }
    assert_eq!(desk.mail(), unread(2));
    assert_eq!(
        desk.rows(),
        [("Lamp".to_owned(), 2), ("Oven".to_owned(), 2)]
    );
}

/// Breaks: take a place that is still to come, or one that is none.
#[test]
fn a_mark_stands_at_a_moment_that_has_passed() {
    let desk = Desk::open("2026-01-01T00:00:00Z");
    desk.answered(1, "It is.");
    for place in [
        "2027-03-01T00:00:00/M-0001",
        "9999-12-31T23:59:59/M-0001",
        "tomorrow",
    ] {
        desk.seen
            .seen(&task("T-0001"), None, place)
            .expect_err("no mark");
    }
    assert_eq!(desk.mail(), unread(1));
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
    let mut log = OpenOptions::new()
        .append(true)
        .open(&file)
        .expect("the file");
    log.write_all(b"{\"seen\":{\"ta").expect("half a line");
    desk.again();
    assert_eq!(desk.mail(), []);
    assert_eq!(fs::read_to_string(&file).expect("the marks"), whole);
    let mut log = OpenOptions::new()
        .append(true)
        .open(&file)
        .expect("the file");
    writeln!(log, r#"{{"starred":{{"task":"T-0001"}}}}"#).expect("a later kind");
    desk.again();
    assert_eq!(desk.mail(), []);
}
