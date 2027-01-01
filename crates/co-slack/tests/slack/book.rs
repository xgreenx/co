//! The record: what a restart finds, what is kept, and what a death in the middle of a line leaves.

use std::{
    fs::{
        self,
        File,
    },
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
};

use co_core::At;
use co_slack::{
    Book,
    BookError,
    ChatStep,
    Heard,
};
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

/// A folder that holds the record.
trait Holds {
    /// The record as a start at `now` finds it.
    fn book(&self, now: &str) -> Book;
}

impl Holds for TempDir {
    fn book(&self, now: &str) -> Book {
        Book::open(self.path(), at(now)).expect("the record")
    }
}

#[test]
fn a_restart_goes_on_with_what_is_not_done_and_hears_nothing_twice() {
    let folder = TempDir::new().expect("a folder");
    let (first, second) = (heard("1760000000.000100"), heard("1760000001.000100"));
    let mut book = folder.book(MAY);
    for message in [&first, &second] {
        assert!(book.take(message, at(MAY)).expect("written").is_fresh());
    }
    book.step(&first.message(), ChatStep::Done { answer: None }, at(MAY))
        .expect("written");
    drop(book);

    let mut book = folder.book(MAY);
    assert!(!book.take(&first, at(MAY)).expect("read").is_fresh());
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
    folder.book(MAY).take(&message, at(MAY)).expect("written");
    let mut file = File::options().append(true).open(&path).expect("the file");
    // The first of the two bytes of a letter.
    file.write_all(b"{\"v\":1,\"words\":\"\xd0")
        .expect("written");

    let mut book = folder.book(MAY);
    book.step(&message.message(), ChatStep::Done { answer: None }, at(MAY))
        .expect("written");
    drop(book);
    assert_eq!(folder.book(MAY).unfinished().count(), 0);
}

#[test]
fn a_line_that_is_no_record_is_told_and_nothing_is_lost_over_it() {
    let folder = TempDir::new().expect("a folder");
    let path = folder.path().join("record.jsonl");
    fs::write(&path, "{\"v\":2}\n").expect("written");
    let refused = Book::open(folder.path(), at(MAY));
    assert!(
        matches!(refused, Err(BookError::Line { line: 1, .. })),
        "{refused:?}"
    );
    assert_eq!(fs::read_to_string(&path).expect("the file"), "{\"v\":2}\n");
}

#[test]
fn a_message_goes_after_thirty_days() {
    let folder = TempDir::new().expect("a folder");
    let (old, new) = (heard("1760000000.000100"), heard("1760000001.000100"));
    let mut book = folder.book(MAY);
    book.take(&old, at(MAY)).expect("written");
    book.take(&new, at("2026-05-20T08:15:00+00:00"))
        .expect("written");
    drop(book);
    let written =
        || fs::read_to_string(folder.path().join("record.jsonl")).expect("the file");

    drop(folder.book("2026-06-03T08:14:59+00:00"));
    assert_eq!(written().lines().count(), 2);
    let mut book = folder.book("2026-06-03T08:15:00+00:00");
    assert_eq!(written().lines().count(), 1);
    assert!(matches!(
        book.step(&old.message(), ChatStep::Handed, at(MAY)),
        Err(BookError::Unheard)
    ));

    // What is written after a deletion stands in the same file.
    book.step(&new.message(), ChatStep::Handed, at(MAY))
        .expect("written");
    assert_eq!(written().lines().count(), 2);
}

/// Break: take the message's name out with it, and the next reading of the channel brings it back.
#[test]
fn a_forgotten_message_leaves_no_word_and_is_not_heard_anew() {
    let folder = TempDir::new().expect("a folder");
    let message = heard("1760000000.000100");
    let mut book = folder.book(MAY);
    book.take(&message, at(MAY)).expect("written");
    assert!(book.forget(&message.message(), at(MAY)).expect("written"));
    drop(book);

    let mut book = folder.book("2026-05-20T08:15:00+00:00");
    assert!(!book.take(&message, at(MAY)).expect("read").is_fresh());
    assert_eq!(book.unfinished().count(), 0);
    let answered =
        book.step(&message.message(), ChatStep::Done { answer: None }, at(MAY));
    assert!(matches!(answered, Err(BookError::Unheard)), "{answered:?}");
    assert!(
        !book
            .forget(&message.message(), at(MAY))
            .expect("nothing to write")
    );
    let written =
        || fs::read_to_string(folder.path().join("record.jsonl")).expect("the file");
    for gone in ["U0ADA", "Why", "thread"] {
        assert!(!written().contains(gone), "{gone}: {}", written());
    }
    // It goes with the thirty days of the message itself.
    drop(book);
    drop(folder.book("2026-06-03T08:15:00+00:00"));
    assert_eq!(written(), "");
}

/// Break: write nothing of a message that was not heard yet, and it is read and kept once it comes.
#[test]
fn a_message_forgotten_before_it_is_heard_is_never_heard() {
    let folder = TempDir::new().expect("a folder");
    let message = heard("1760000000.000100");
    let forgotten = folder.book(MAY).forget(&message.message(), at(MAY));
    assert!(!forgotten.expect("written"));
    let mut book = folder.book("2026-05-20T08:15:00+00:00");
    assert!(!book.take(&message, at(MAY)).expect("read").is_fresh());
    assert_eq!(book.unfinished().count(), 0);
}

/// Break: change what is held before the file stands, and the second asking says that nothing was there.
#[test]
fn a_deletion_the_disk_refuses_is_refused_each_time() {
    let folder = TempDir::new().expect("a folder");
    let message = heard("1760000000.000100");
    let mut book = folder.book(MAY);
    book.take(&message, at(MAY)).expect("written");
    // A folder with something in it stands where the new file goes.
    let taken = folder.path().join("record.new");
    fs::create_dir_all(taken.join("in-it")).expect("a folder");
    for _ in 0..2 {
        let refused = book.forget(&message.message(), at(MAY));
        assert!(
            matches!(refused, Err(BookError::Disk { .. })),
            "{refused:?}"
        );
    }
    fs::remove_dir_all(&taken).expect("gone");
    assert!(book.forget(&message.message(), at(MAY)).expect("written"));
}

#[test]
fn a_clock_set_back_parts_no_message() {
    let folder = TempDir::new().expect("a folder");
    let (old, message) = (heard("1760000000.000100"), heard("1760000001.000100"));
    let mut book = folder.book(MAY);
    book.take(&old, at(MAY)).expect("written");
    book.take(&message, at("2026-05-20T08:15:00+00:00"))
        .expect("written");
    let before = at("2026-05-20T08:14:00+00:00");
    book.step(&message.message(), ChatStep::Done { answer: None }, before)
        .expect("written");
    drop(book);
    // The first opening writes the file anew, the second reads that.
    drop(folder.book("2026-06-03T08:15:00+00:00"));
    assert_eq!(
        folder
            .book("2026-06-03T08:15:00+00:00")
            .unfinished()
            .count(),
        0
    );
}

#[test]
fn one_program_at_a_time_holds_the_record() {
    let folder = TempDir::new().expect("a folder");
    let first = folder.book(MAY);
    assert!(matches!(
        Book::open(folder.path(), at(MAY)),
        Err(BookError::Held(_))
    ));
    drop(first);
    folder.book(MAY);
}
