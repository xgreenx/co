//! `co queue` as `co` takes it on its command line, on a plain folder of tasks: each seat type with its waiting PRs as
//! text, or the same queue as JSON.

use std::process::Command;

use co_core::{
    Decision,
    Verdict,
};
use co_fixtures::tasks::{
    AT,
    TaskFolder,
    URL,
    pull,
    session,
    verdict_of,
};
use co_store::queue::{
    Line,
    Queue,
    Wait,
};
use tempfile::TempDir;

use crate::ran::Ran;

/// The tasks that a queue is made of.
trait Queued {
    /// `co queue <args>` on them, with a home of its own.
    fn queue(&self, args: &[&str]) -> Ran;
}

impl Queued for TaskFolder {
    fn queue(&self, args: &[&str]) -> Ran {
        let home = TempDir::new().expect("a home");
        Ran::of(
            Command::new(env!("CARGO_BIN_EXE_co"))
                .arg("queue")
                .args(args)
                .env_clear()
                .env("HOME", home.path())
                .env("CO_STORE", self.root()),
        )
    }
}

/// co-fixtures' staffed task, its PR 9 waiting on the task's security auditor since its author's self-review.
fn waiting() -> TaskFolder {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let review = Verdict {
        required: vec![vec!["security-auditor".to_owned()]].into(),
        ..verdict_of("developer", Decision::Approve)
    };
    folder
        .append(&task.id, &session("local_developer"), review.into(), None)
        .expect("the self-review");
    folder
}

/// The text names each seat type with its count, oldest wait and unheld count, then each waiting PR.
///
/// Break: print the queue's JSON by default, and the line differs.
#[test]
fn co_queue_prints_each_seat_type_and_its_waiting_prs() {
    let ran = waiting().queue(&[]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let printed = format!(
        "security-auditor: 1 waiting, the oldest since {AT} ({URL}), 0 with no holder\n  {URL}  since {AT}\n"
    );
    assert_eq!(ran.out, printed);
}

/// `--json` prints the same queue as one JSON line, which reads back as the queue.
///
/// Break: drop `--json`'s branch, and the text does not parse.
#[test]
fn co_queue_json_reads_back_as_the_queue() {
    let ran = waiting().queue(&["--json"]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let read: Queue = serde_json::from_str(&ran.out).expect("the queue as JSON");
    let line = Line {
        roles: vec!["security-auditor".to_owned()],
        waiting: vec![Wait {
            url: pull(URL),
            since: AT.parse().expect("a moment"),
        }],
        unheld: 0,
    };
    let queue = Queue {
        lines: vec![line],
        unread: Vec::new(),
    };
    assert_eq!(read, queue);
    assert!(ran.out.ends_with("}\n"), "{}", ran.out);
}

/// With no PR waiting on a seat, the text says so.
#[test]
fn co_queue_says_when_no_pr_waits() {
    let folder = TaskFolder::open();
    folder.staffed();
    let ran = folder.queue(&[]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!(ran.out, "no PR waits on a review seat\n");
}
