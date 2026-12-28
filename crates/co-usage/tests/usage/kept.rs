//! What a log is read to is kept under one name, so a daemon that reads the same takes over the reads of the last.

use std::path::Path;

use co_usage::{
    Prices,
    READS,
    lines::Reader,
    log::{
        Cursor,
        Entry,
        Kind,
        LogReader,
        PIECE,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

/// What one log is kept as.
#[derive(Serialize, Deserialize)]
struct Reads {
    cursor: Cursor,
    entries: Vec<Entry>,
}

impl Reads {
    /// The reads of the data file `log`, as one line of JSON.
    fn of(kind: Kind, log: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/usage/data")
            .join(log);
        let grown = Cursor::of(kind).grow(
            &path,
            u64::MAX,
            LogReader {
                reader: &mut Reader::default(),
                piece: PIECE,
                prices: &Prices::default(),
            },
        );
        let reads = Reads {
            cursor: grown.cursor,
            entries: grown.entries,
        };
        reads.written()
    }

    /// The line `kept`, as this build writes it once it has read it back.
    fn again(kept: &str) -> String {
        let reads: Reads =
            serde_json::from_str(kept).unwrap_or_else(|e| panic!("{e}: {kept}"));
        reads.written()
    }

    fn written(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|e| panic!("{e}"))
    }
}

/// `data/kept-reads.txt` holds the name, what logs of each kind are read to, and the prices their tokens are kept at, as
/// the build that gave the name kept them. This build has to hold the same once it has read them back, so a field that
/// only went keeps the name. So does a price's page or day alone. Break: count one token more of a line.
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
    .map(|(kind, log)| Reads::of(kind, log));
    let kept = include_str!("data/kept-reads.txt");
    let (name, rest) = kept.split_once('\n').expect("a name");
    let mut rest = rest.splitn(logs.len() + 1, '\n');
    let read_back: Vec<String> =
        rest.by_ref().take(logs.len()).map(Reads::again).collect();

    assert_eq!(
        (name, read_back.as_slice(), rest.next()),
        (
            READS,
            logs.as_slice(),
            Some(Prices::default().to_string().as_str())
        ),
        "daemons hold reads this build would not make: first give READS a new name, then data/kept-reads.txt is\n\
         {READS}\n{}\n{}",
        logs.join("\n"),
        Prices::default()
    );
}

/// Break: refuse a field that this build does not know.
#[test]
fn what_an_older_build_kept_more_of_a_turn_reads_as_this_build_keeps_it() {
    let kept = Reads::of(Kind::Session, "kept-session.jsonl");
    let older = kept.replace(r#""acted":true"#, r#""acted":true,"judged":["T-0001"]"#);

    assert_ne!(older, kept);
    assert_eq!(Reads::again(&older), kept);
}
