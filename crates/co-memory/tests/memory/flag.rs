//! The queue of flagged memories: a flag appends one line, a second flag on the same memory joins its item, and a
//! memory flagged by its words keeps them; a closing line, as the flag runner writes it, takes its flag out of the
//! queue.

use std::cell::Cell;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use co_memory::{FactId, Flag, FlagQueue, Flagged, Item, Raised, Reason};
use jiff::Timestamp;
use tempfile::TempDir;

/// 2026-12-19T00:00:00Z, the day the flags are raised.
const DAY: i64 = 1_797_638_400;

/// A queue in a folder of its own, which the first flag makes, and the second of the day its next flag is raised at.
struct Queue {
    queue: FlagQueue,
    home: TempDir,
    second: Cell<i64>,
}

impl Queue {
    fn open() -> Queue {
        let home = tempfile::tempdir().expect("a home");
        Queue {
            queue: FlagQueue::of(&home.path().join("memory")),
            home,
            second: Cell::new(0),
        }
    }

    /// `memory` flagged by `by` for `reason`, a minute after the flag before.
    fn flag(&self, memory: Flagged, by: &str, reason: &str) -> Raised {
        let second = self.second.replace(self.second.get() + 60);
        let raised = Raised {
            by: by.to_owned(),
            at: Timestamp::from_second(DAY + second).expect("a time"),
            reason: reason.parse().expect("a one-line reason"),
        };
        self.queue
            .flag(&Flag {
                memory,
                raised: raised.clone(),
            })
            .expect("the flag is written");
        raised
    }

    /// The queue's items.
    fn items(&self) -> Vec<Item> {
        self.queue.items().expect("the queue reads")
    }

    /// The folder the queue keeps its file in.
    fn folder(&self) -> PathBuf {
        self.home.path().join("memory")
    }

    /// Appends the flag runner's closing line for the flag on `fact` raised at `raised`, done as `outcome`.
    fn close(&self, fact: u32, raised: &Raised, outcome: &str) {
        let line = format!(
            r#"{{"kind":"closed","memory":{{"fact":{fact}}},"flag_at":"{}","by":"flag-runner","at":"2026-12-22T04:00:00Z","outcome":"{outcome}","reason":"fixed under the same id","commit":"5ef4442a"}}"#,
            raised.at
        );
        OpenOptions::new()
            .append(true)
            .open(self.folder().join("flags.jsonl"))
            .and_then(|mut file| writeln!(file, "{line}"))
            .expect("the closing line");
    }
}

/// Break: `FlagQueue::flag` that writes nothing, or writes the flag twice.
#[test]
fn a_flag_appends_one_line() {
    let queue = Queue::open();
    assert_eq!(queue.items(), []);

    let raised = queue.flag(Flagged::Fact(FactId(148)), "dev-8", "D-116 says Bo authors commits");

    assert_eq!(
        queue.items(),
        [Item {
            memory: Flagged::Fact(FactId(148)),
            raised: vec![raised]
        }]
    );
    let text = fs::read_to_string(queue.folder().join("flags.jsonl")).expect("the queue's file");
    assert_eq!(text.lines().count(), 1);
}

/// Break: a line written as a bare `Flag`, which the `settled` lines could not sit beside.
#[test]
fn a_line_names_its_kind() {
    let queue = Queue::open();
    queue.flag(Flagged::Fact(FactId(148)), "dev-8", "D-116 says Bo authors commits");

    let text = fs::read_to_string(queue.folder().join("flags.jsonl")).expect("the queue's file");
    assert_eq!(
        text,
        concat!(
            r#"{"kind":"flagged","memory":{"fact":148},"by":"dev-8","at":"2026-12-19T00:00:00Z","#,
            r#""reason":"D-116 says Bo authors commits"}"#,
            "\n"
        )
    );
}

/// Break: a folder or file the queue makes with the process's default mode, which others may read.
#[test]
fn only_its_owner_reads_the_queue() {
    let queue = Queue::open();
    queue.flag(Flagged::Fact(FactId(148)), "dev-8", "D-116 says Bo authors commits");

    let mode = |path: &Path| fs::metadata(path).expect("the path is there").permissions().mode() & 0o777;
    assert_eq!(mode(&queue.folder()), 0o700);
    assert_eq!(mode(&queue.folder().join("flags.jsonl")), 0o600);
}

/// Break: `FlagQueue::items` that makes an item per line, so a second flag on F148 opens a second item.
#[test]
fn a_second_flag_on_the_same_fact_joins_its_item() {
    let queue = Queue::open();
    let first = queue.flag(Flagged::Fact(FactId(148)), "dev-8", "the bot authors no commits");
    let other = queue.flag(Flagged::Fact(FactId(7)), "lead-1", "P-0055 replaced it");
    let second = queue.flag(Flagged::Fact(FactId(148)), "dev-5", "D-116 names Bo");

    assert_eq!(
        queue.items(),
        [
            Item {
                memory: Flagged::Fact(FactId(148)),
                raised: vec![first, second]
            },
            Item {
                memory: Flagged::Fact(FactId(7)),
                raised: vec![other]
            },
        ]
    );
}

/// Break: a text flag stored as a fact id, or with its words cut or changed.
#[test]
fn a_text_flag_keeps_its_words() {
    let queue = Queue::open();
    let words = "The bot authors acme.example commits, as `co commit` sets it.\tIts \"name\" is acme-bot.";
    let raised = queue.flag(Flagged::Text(words.to_owned()), "dev-8", "D-116: commits are Bo's");

    assert_eq!(
        queue.items(),
        [Item {
            memory: Flagged::Text(words.to_owned()),
            raised: vec![raised]
        }]
    );
}

/// Break: a reason over two lines, or an empty one, accepted.
#[test]
fn a_reason_is_one_line() {
    assert!("one line".parse::<Reason>().is_ok());
    assert!("".parse::<Reason>().is_err());
    assert!("  ".parse::<Reason>().is_err());
    assert!("two\nlines".parse::<Reason>().is_err());
}

/// A flag the runner closed leaves its item, and an item with no open flag leaves the queue, whatever was done.
/// Break: `FlagQueue::items` that keeps closed flags, or refuses the closing line.
#[test]
fn a_closed_flag_leaves_the_queue() {
    let queue = Queue::open();
    let first = queue.flag(Flagged::Fact(FactId(148)), "dev-8", "the bot authors no commits");
    let second = queue.flag(Flagged::Fact(FactId(148)), "dev-5", "D-116 names Bo");
    let other = queue.flag(Flagged::Fact(FactId(7)), "lead-1", "P-0055 replaced it");

    queue.close(148, &first, "rewrite");
    assert_eq!(
        queue.items(),
        [
            Item {
                memory: Flagged::Fact(FactId(148)),
                raised: vec![second.clone()]
            },
            Item {
                memory: Flagged::Fact(FactId(7)),
                raised: vec![other.clone()]
            },
        ],
        "the closed flag leaves its item"
    );

    queue.close(148, &second, "keep");
    queue.close(7, &other, "retire");
    assert_eq!(queue.items(), [], "no open flag is left");
}
