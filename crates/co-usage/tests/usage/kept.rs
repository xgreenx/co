//! What a log is read to is kept under one name, so a daemon that reads the same takes over the reads of the last.

use std::path::Path;

use co_usage::READS;
use co_usage::lines::Reader;
use co_usage::log::{Cursor, Entry, Kind, PIECE};
use co_usage::tokens::PriceList;
use serde::Serialize;

/// What one log is kept as.
#[derive(Serialize)]
struct Reads {
    cursor: Cursor,
    entries: Vec<Entry>,
}

impl Reads {
    /// The reads of the data file `log`, as one line of JSON.
    fn of(kind: Kind, log: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/usage/data").join(log);
        let grown = Cursor::of(kind).grow(&path, u64::MAX, PIECE, &mut Reader::default());
        let reads = Reads {
            cursor: grown.cursor,
            entries: grown.entries,
        };
        serde_json::to_string(&reads).unwrap_or_else(|e| panic!("{log}: {e}"))
    }
}

/// `data/kept-reads.txt` holds the name, what logs of each kind are read to, and the prices their tokens are kept at.
/// A price's page or day alone keeps the name. Break: count one token more of a line.
#[test]
fn a_log_is_read_to_what_its_name_says() {
    let logs = [
        (Kind::Session, "kept-session.jsonl"),
        (Kind::Agent, "kept-agent.jsonl"),
        (Kind::Wire, "kimi-turn.jsonl"),
        (Kind::Wire, "kimi-compaction.jsonl"),
        (Kind::Spends, "kept-spends.jsonl"),
        (Kind::Jobs, "kept-jobs.jsonl"),
    ]
    .map(|(kind, log)| Reads::of(kind, log))
    .join("\n");
    let read = format!("{READS}\n{logs}\n{PriceList}");

    assert_eq!(
        read,
        include_str!("data/kept-reads.txt"),
        "daemons hold reads this build would not make: first give READS a new name, then data/kept-reads.txt is\n{read}"
    );
}
