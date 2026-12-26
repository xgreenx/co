//! Files read in a process of their own, which some of them end.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    time::Duration,
};

use co_core::{
    Done,
    RunError,
};
use co_lints::{
    Answers,
    Edited,
    Handed,
    LintName,
    ReadError,
    Reader,
    Sides,
};

/// A text at which the scripted process ends by a signal.
const DEEP: &str = "deep";
/// One at which it never ends.
const LONG: &str = "long";
/// One at which it stops as if it were done.
const SHORT: &str = "short";

/// Stands in for the process: it reads as that does, and ends at the texts above.
#[derive(Default)]
pub(crate) struct Scripted {
    started: AtomicUsize,
}

impl Scripted {
    pub(crate) fn reader() -> Reader {
        Scripted::default().starts().0
    }

    /// The reader over it, and itself for its count.
    fn starts(self) -> (Reader, Arc<Scripted>) {
        let runner = Arc::new(self);
        let reader = Reader(Arc::clone(&runner) as Arc<dyn Answers>);
        (reader, runner)
    }
}

impl Answers for Scripted {
    fn answer(&self, given: Vec<u8>) -> Result<Done, RunError> {
        self.started.fetch_add(1, Ordering::Relaxed);
        let Handed {
            lints, mut files, ..
        } = serde_json::from_slice(&given).expect("the files");
        let ends = |file: &(String, Option<String>, Option<String>)| {
            let after = file.2.as_deref();
            [DEEP, LONG, SHORT]
                .into_iter()
                .find(|end| after == Some(end))
        };
        let at = files.iter().position(|file| ends(file).is_some());
        let end = at.and_then(|at| ends(&files[at]));
        files.truncate(at.unwrap_or(files.len()));
        let read = Handed {
            lints,
            files,
            tree: None,
            entries: None,
        };
        if end == Some(LONG) {
            return Err(RunError::Timeout {
                program: "scripted".to_owned(),
                deadline: Duration::ZERO,
            });
        }
        let mut stdout = Vec::new();
        Sides::answer(
            serde_json::to_vec(&read).expect("the files").as_slice(),
            &mut stdout,
        )
        .expect("they are read");
        let signal = (end == Some(DEEP)).then_some(6);
        if signal.is_some() {
            stdout.extend(b"{\"before\":");
        }
        Ok(Done {
            program: "scripted".to_owned(),
            code: signal.is_none().then_some(0),
            signal,
            stdout,
            stderr: Vec::new(),
        })
    }
}

/// A new file at `path` with the text `after`.
fn new<'t>(path: &'t str, after: &'t str) -> Edited<'t> {
    Edited {
        path,
        before: None,
        after: Some(after),
    }
}

/// The lint for free functions alone.
pub(crate) fn functions() -> BTreeSet<LintName> {
    ["free-function".parse().expect("a lint's name")].into()
}

const ADDS: &str = "fn next(row: &Row) {}";

/// Breaks: end with the process; name another file than the one that ended it; or leave those after it unread.
#[test]
fn a_file_that_ends_the_process_does_not_read_and_the_others_do() {
    let files = [
        new("a.rs", ADDS),
        new("b.rs", DEEP),
        new("c.rs", DEEP),
        new("d.rs", ADDS),
    ];
    let (reader, process) = Scripted::default().starts();
    let added = reader
        .added(&files, functions())
        .expect("the change is read");
    let new: Vec<&str> = added.new.iter().map(|(path, _)| path.as_str()).collect();
    let unread: Vec<&str> = added.unread.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!((new, unread), (vec!["a.rs", "d.rs"], vec!["b.rs", "c.rs"]));
    assert_eq!(
        process.started.load(Ordering::Relaxed),
        3,
        "one, and one after each end"
    );
    let told = added.linted().unread().unwrap_or_default();
    assert!(
        told.contains("- b.rs does not read, so a lint says nothing of it: "),
        "{told}"
    );
}

/// Break: wait again for each file once the time is over, or fail, which has the change read again and again.
#[test]
fn files_that_take_too_long_do_not_read() {
    let (reader, process) = Scripted::default().starts();
    let added = reader
        .added(&[new("a.rs", LONG), new("b.rs", ADDS)], functions())
        .expect("it ends");
    assert_eq!((added.new.len(), added.unread.len()), (0, 2));
    assert_eq!(process.started.load(Ordering::Relaxed), 1);
}

/// Break: take the files that a process left out for files that add nothing.
#[test]
fn a_process_that_leaves_files_out_has_read_nothing() {
    let read =
        Scripted::reader().added(&[new("a.rs", ADDS), new("b.rs", SHORT)], functions());
    assert!(
        matches!(read, Err(ReadError::Short { told: 1, given: 2 })),
        "{read:?}"
    );
}

/// Break: start the process for a change without Rust.
#[test]
fn no_file_starts_no_process() {
    let (reader, process) = Scripted::default().starts();
    assert!(
        reader
            .added(&[], functions())
            .expect("nothing to read")
            .new
            .is_empty()
    );
    assert_eq!(process.started.load(Ordering::Relaxed), 0);
}

/// A process that tells of one file, where a lint gave up and a free function stands.
struct GaveUp;

impl Answers for GaveUp {
    fn answer(&self, _: Vec<u8>) -> Result<Done, RunError> {
        let line = r#"{"before":[],"after":{"Ok":[{"line":1,"name":"next","on":"Row"}]},"unread":"too long"}"#;
        Ok(Done {
            program: "scripted".to_owned(),
            code: Some(0),
            signal: None,
            stdout: format!("{line}\n").into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// Break: put the word of the lint that gave up in the place of the file's free functions.
#[test]
fn a_lint_that_gives_up_on_a_file_silences_no_other() {
    let reader = Reader(Arc::new(GaveUp));
    let added = reader
        .added(&[new("a.rs", ADDS)], functions())
        .expect("it is read");
    let said = added.linted();
    assert_eq!(said.finds.len(), 1, "{said}");
    assert_eq!(
        said.unread,
        ["a.rs does not read, so a lint says nothing of it: too long"]
    );
}
