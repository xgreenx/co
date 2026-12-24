//! The record: what a restart finds, what is kept, and what a death in the middle of a line leaves.

use std::fs::{self, File};
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;

use co_core::{At, ChatStep};
use co_slack::{Book, BookError, Heard};
use tempfile::TempDir;

const MAY: &str = "2026-05-04T08:15:00+00:00";

fn at(moment: &str) -> At {
    moment.parse().expect("a moment")
}

/// A message to the application, written at `time`.
fn heard(time: &str) -> Heard {
    Heard {
        conversation: "T0EXAMPLE/C0SHOP".parse().expect("a channel"),
        time: time.parse().expect("a time"),
        thread: time.parse().expect("a time"),
        from: "T0EXAMPLE/U0ADA".parse().expect("a person"),
        words: "Why is it shut?".to_owned(),
        files: false,
    }
}

fn open(folder: &TempDir, now: &str) -> Book {
    Book::open(folder.path(), at(now)).expect("the record")
}

#[test]
fn a_restart_goes_on_with_what_is_not_done_and_hears_nothing_twice() {
    let folder = TempDir::new().expect("a folder");
    let (first, second) = (heard("1760000000.000100"), heard("1760000001.000100"));
    let mut book = open(&folder, MAY);
    for message in [&first, &second] {
        assert!(book.take(message, at(MAY)).expect("written").is_fresh());
    }
    book.step(&first.message(), ChatStep::Done { answer: None }, at(MAY))
        .expect("written");
    drop(book);

    let mut book = open(&folder, MAY);
    assert!(!book.take(&first, at(MAY)).expect("read").is_fresh());
    assert_eq!(book.last_heard(&first.conversation), Some(second.time));
    let unfinished: Vec<_> = book.unfinished().map(|steps| &steps[0].message).collect();
    assert_eq!(unfinished, [&second.message()]);
    let mode = fs::metadata(folder.path().join("record.jsonl"))
        .expect("a file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_line_that_a_death_cut_short_goes_and_the_next_one_stands_alone() {
    let folder = TempDir::new().expect("a folder");
    let path = folder.path().join("record.jsonl");
    let message = heard("1760000000.000100");
    open(&folder, MAY).take(&message, at(MAY)).expect("written");
    let mut file = File::options().append(true).open(&path).expect("the file");
    file.write_all(br#"{"v":1,"at":"2026-05-0"#).expect("written");

    let mut book = open(&folder, MAY);
    book.step(&message.message(), ChatStep::Done { answer: None }, at(MAY))
        .expect("written");
    drop(book);
    assert_eq!(open(&folder, MAY).unfinished().count(), 0);
}

#[test]
fn a_line_that_is_no_record_is_told_and_nothing_is_lost_over_it() {
    let folder = TempDir::new().expect("a folder");
    let path = folder.path().join("record.jsonl");
    fs::write(&path, "{\"v\":2}\n").expect("written");
    let refused = Book::open(folder.path(), at(MAY));
    assert!(matches!(refused, Err(BookError::Line { line: 1, .. })), "{refused:?}");
    assert_eq!(fs::read_to_string(&path).expect("the file"), "{\"v\":2}\n");
}

#[test]
fn a_message_goes_after_thirty_days() {
    let folder = TempDir::new().expect("a folder");
    let (old, new) = (heard("1760000000.000100"), heard("1760000001.000100"));
    let mut book = open(&folder, MAY);
    book.take(&old, at(MAY)).expect("written");
    book.take(&new, at("2026-05-20T08:15:00+00:00")).expect("written");
    drop(book);
    let written = || fs::read_to_string(folder.path().join("record.jsonl")).expect("the file");

    drop(open(&folder, "2026-06-03T08:14:59+00:00"));
    assert_eq!(written().lines().count(), 2);
    let mut book = open(&folder, "2026-06-03T08:15:00+00:00");
    assert_eq!(written().lines().count(), 1);
    assert!(matches!(
        book.step(&old.message(), ChatStep::Handed, at(MAY)),
        Err(BookError::Unheard)
    ));

    // What is written after a deletion stands in the same file.
    book.step(&new.message(), ChatStep::Handed, at(MAY)).expect("written");
    assert_eq!(written().lines().count(), 2);
}

/// Break: take the message's name out with it, and the next reading of the channel brings it back.
#[test]
fn a_forgotten_message_leaves_no_word_and_is_not_heard_anew() {
    let folder = TempDir::new().expect("a folder");
    let message = heard("1760000000.000100");
    let mut book = open(&folder, MAY);
    book.take(&message, at(MAY)).expect("written");
    assert!(book.forget(&message.message()).expect("written"));
    drop(book);

    let mut book = open(&folder, "2026-05-20T08:15:00+00:00");
    assert!(!book.take(&message, at(MAY)).expect("read").is_fresh());
    assert_eq!(book.unfinished().count(), 0);
    assert_eq!(book.last_heard(&message.conversation), Some(message.time));
    let answered = book.step(&message.message(), ChatStep::Done { answer: None }, at(MAY));
    assert!(matches!(answered, Err(BookError::Unheard)), "{answered:?}");
    assert!(!book.forget(&message.message()).expect("nothing to write"));
    let written = || fs::read_to_string(folder.path().join("record.jsonl")).expect("the file");
    for gone in ["U0ADA", "Why", "thread"] {
        assert!(!written().contains(gone), "{gone}: {}", written());
    }
    // It goes with the thirty days of the message itself.
    drop(book);
    drop(open(&folder, "2026-06-03T08:15:00+00:00"));
    assert_eq!(written(), "");
}

#[test]
fn one_program_at_a_time_holds_the_record() {
    let folder = TempDir::new().expect("a folder");
    let first = open(&folder, MAY);
    assert!(matches!(Book::open(folder.path(), at(MAY)), Err(BookError::Held(_))));
    drop(first);
    open(&folder, MAY);
}
