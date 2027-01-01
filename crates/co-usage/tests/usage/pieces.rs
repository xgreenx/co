//! The first pass reads every log a piece at a time, and a piece ends at a whole line.

use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
};

use co_core::Live;
use co_usage::{
    Document,
    Tally,
    log::{
        Cursor,
        Kind,
        Log as Read,
    },
};
use jiff::Timestamp;

use crate::fixture::{
    Company,
    Counts,
    Line,
    Log,
    Meta,
    Reading,
    Spent,
    SpentTokens,
    Tool,
    co,
};

/// The piece the tests read in.
const PIECE: u64 = 2048;

impl Company {
    /// The developer's forty turns over two tasks, a subagent launched in each tenth, and one turn of the manager's:
    /// read in 2 KB pieces, the developer's transcript takes many.
    fn forty_turns(&self) {
        self.running("cd", "local_d", Some("idle"));
        let mut lines = Vec::new();
        for i in 0..40u64 {
            let tools = if i % 10 == 0 {
                vec![Tool::agent(&format!("tu{i}"), "follow-up")]
            } else {
                Vec::new()
            };
            lines.push(Line::user(
                &format!("Work on T-000{}", 1 + i % 2),
                &format!("12:{i:02}"),
            ));
            lines.push(Line::assistant(&format!("d{i}"), i + 1, tools, ""));
        }
        self.transcript("cd").write(&lines);
        for i in (0..40u64).step_by(10) {
            self.agent(
                "cd",
                &format!("agent-{i}"),
                &[
                    Line::user("Follow up", "12:00"),
                    Line::assistant(
                        &format!("s{i}"),
                        1000 + i,
                        vec![],
                        &format!("12:{i:02}"),
                    ),
                ],
                &Meta {
                    tool_use_id: format!("tu{i}"),
                    description: None,
                    spawn_depth: 1,
                    finished: None,
                },
            );
        }
        self.transcript("m").write(&[
            Line::user("How is T-0002?", "12:00"),
            Line::assistant("m1", 5000, vec![], ""),
        ]);
    }
}

/// When the tests answer: 2026-11-02, after every turn.
const NOW: Timestamp = Timestamp::constant(1_793_577_600, 0);

/// The document of a tally reading whole logs.
fn whole() -> Document {
    let company = Company::new();
    company.forty_turns();
    let tally = company.tally();
    tally.first_pass();
    tally.answer(&co(), NOW)
}

#[test]
fn a_first_pass_in_pieces_ends_at_the_totals_of_one_read_whole() {
    let company = Company::new();
    company.forty_turns();
    let tally =
        Tally::reading(company.places(), company.verdicts(), Live::default(), PIECE);
    // Before the first pass ends, every log is pending: two transcripts and four subagents.
    assert_eq!(tally.answer(&co(), NOW).pending, 6);

    tally.first_pass();
    let document = tally.answer(&co(), NOW);
    assert_eq!(document.pending, 0);
    assert!(tally.opened() > 6, "{} reads", tally.opened());
    assert_eq!(document.spend(), whole().spend());
}

#[test]
fn a_member_whose_log_the_first_pass_has_not_read_shows_no_focus() {
    // A read that stops inside a transcript has read only its earlier turns.
    let warm = whole();
    let live = &warm.live["local_d"];
    assert_eq!(
        (&live.focus, live.since.as_deref()),
        (&vec!["T-0002".to_owned()], Some("2026-11-01T12:39:00Z"))
    );

    let company = Company::new();
    company.forty_turns();
    let cold = company.tally().answer(&co(), NOW);
    let live = &cold.live["local_d"];
    assert!(cold.pending > 0);
    assert_eq!((live.focus.is_empty(), live.since.as_deref()), (true, None));
}

/// A log read straight from its file.
struct Piecewise<'a> {
    path: &'a Path,
    kind: Kind,
}

impl Piecewise<'_> {
    /// One read of a piece from its start.
    fn first(&self) -> Read {
        let mut log = Read::new(self.kind);
        log.read_piece(self.path, PIECE);
        log
    }

    /// Read a piece at a time to its end: what was read, and in how many reads. No read takes more than a piece and
    /// the line that ends it.
    fn pieces(&self) -> (Read, usize) {
        let mut log = Read::new(self.kind);
        let ends = log.read_on(self.path, PIECE);
        let mut before = 0;
        for end in &ends {
            assert!(*end > before, "a read moved nothing at {before}");
            assert!(end - before < 2 * PIECE);
            before = *end;
        }
        (log, ends.len())
    }

    /// Read whole.
    fn whole(&self) -> Read {
        let mut log = Read::new(self.kind);
        log.read_on(self.path, u64::MAX / 2);
        log
    }
}

#[test]
fn a_line_longer_than_a_piece_is_read_whole_and_nothing_past_the_next_piece() {
    let company = Company::new();
    let transcript = company.transcript("long");
    let long = [
        Line::user(&"x".repeat(3000), "12:00"),
        Line::assistant("long", 7, vec![], ""),
    ];
    let mut lines = long.to_vec();
    for i in 0..200 {
        lines.push(Line::user(&format!("T-0001 {i}"), "12:00"));
        lines.push(Line::assistant(&format!("r{i}"), 1, vec![], ""));
    }
    transcript.write(&lines);
    let lengths: Vec<u64> = long
        .iter()
        .map(|line| serde_json::to_string(line).map_or(0, |text| text.len() as u64 + 1))
        .collect();
    let long_end: u64 = lengths.iter().sum();

    let log = Piecewise {
        path: &transcript.0,
        kind: Kind::Session,
    }
    .first();
    let offset = log.cursor.offset();
    assert!(offset > long_end - lengths[1], "the long line was skipped");
    assert!(offset <= long_end + PIECE);
    assert!(offset < fs::metadata(&transcript.0).map_or(0, |meta| meta.len()));
    assert_eq!(
        log.every_turn().next().map(|turn| turn.tokens().input),
        Some(7)
    );
}

#[test]
fn a_full_piece_of_lines_that_count_nothing_reads_no_further() {
    let company = Company::new();
    let transcript = company.transcript("junk");
    let junk = format!("{}\n", "-".repeat(255)).repeat(8);
    assert_eq!(junk.len() as u64, PIECE);
    fs::create_dir_all(company.project()).unwrap_or_else(|e| panic!("{e}"));
    fs::write(&transcript.0, junk).unwrap_or_else(|e| panic!("{e}"));
    let lines: Vec<Line> = (0..200)
        .flat_map(|i| {
            [
                Line::user(&format!("T-0001 {i}"), "12:00"),
                Line::assistant(&format!("r{i}"), 1, vec![], ""),
            ]
        })
        .collect();
    transcript.append(&lines);

    assert_eq!(
        Piecewise {
            path: &transcript.0,
            kind: Kind::Session
        }
        .first()
        .cursor
        .offset(),
        PIECE
    );
}

#[test]
fn a_long_line_still_being_written_waits() {
    let company = Company::new();
    let transcript = company.transcript("writing");
    let line = serde_json::to_string(&Line::user(&"x".repeat(5000), "12:00"))
        .unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(company.project()).unwrap_or_else(|e| panic!("{e}"));
    fs::write(&transcript.0, line).unwrap_or_else(|e| panic!("{e}"));

    let log = Piecewise {
        path: &transcript.0,
        kind: Kind::Session,
    }
    .first();
    assert_eq!((log.cursor.offset(), log.every_turn().count()), (0, 0));
}

#[test]
fn a_transcripts_message_ties_are_read_a_piece_at_a_time() {
    let company = Company::new();
    let transcript = company.transcript("ties");
    let mut lines = Vec::new();
    for i in 0..60 {
        lines.push(Line::user(&format!("Work on T-0001 {i}"), "12:00"));
        lines.push(Line::assistant(&format!("t{i}"), 1, vec![], ""));
        if i % 10 == 0 {
            lines.extend(Line::send(
                &format!("tu{i}"),
                "co msg send lead-1 --body-file b.md",
                &format!("sent M-{} to lead-1: lead-1\n", 100 + i),
                "2026-11-01T12:00:00Z",
            ));
            lines.push(Line::assistant(
                &format!("r{i}"),
                0,
                vec![Tool::bash(
                    &format!("rd{i}"),
                    &format!("co msg read M-{}", 200 + i),
                )],
                "",
            ));
        }
    }
    transcript.write(&lines);
    let whole = Piecewise {
        path: &transcript.0,
        kind: Kind::Session,
    }
    .whole();
    assert_eq!((whole.sent.len(), whole.read.len()), (6, 6));

    let (pieces, reads) = Piecewise {
        path: &transcript.0,
        kind: Kind::Session,
    }
    .pieces();
    assert!(reads > 3, "{reads} reads");
    assert_eq!(
        (&pieces.sent, &pieces.read, &pieces.cursor),
        (&whole.sent, &whole.read, &whole.cursor)
    );
}

#[test]
fn a_subagent_is_read_a_piece_at_a_time_to_the_same_totals() {
    let company = Company::new();
    let mut lines = vec![Line::user("Review T-0002", "12:01")];
    for i in 0..80u64 {
        lines.push(Line::assistant(
            &format!("l{i}"),
            10 + i,
            vec![],
            &format!("12:{:02}", 2 + i % 50),
        ));
    }
    let agent = company.agent(
        "cd",
        "agent-long",
        &lines,
        &Meta {
            tool_use_id: "tl".to_owned(),
            description: Some("review".to_owned()),
            spawn_depth: 1,
            finished: None,
        },
    );
    let whole = Piecewise {
        path: &agent.0,
        kind: Kind::Agent,
    }
    .whole();
    let Cursor::Agent { read, .. } = &whole.cursor else {
        panic!("a subagent's cursor reads {:?}", whole.cursor.kind());
    };
    assert_eq!(
        read.turn.total().input,
        (0..80).map(|i| 10 + i).sum::<u64>()
    );

    let (pieces, reads) = Piecewise {
        path: &agent.0,
        kind: Kind::Agent,
    }
    .pieces();
    assert!(reads > 3, "{reads} reads");
    assert_eq!(pieces.cursor, whole.cursor);
}

#[test]
fn a_dangling_link_under_subagents_counts_nothing() {
    // A subagent's size taken through its link would stop the run.
    let company = Company::new();
    company.forty_turns();
    symlink(
        company.root().join("nowhere.jsonl"),
        company.project().join("cd/subagents/agent-gone.jsonl"),
    )
    .unwrap_or_else(|e| panic!("{e}"));

    let tally = company.tally();
    tally.first_pass();
    let document = tally.answer(&co(), NOW);
    assert_eq!((document.pending, document.spend()), (0, whole().spend()));
}

#[test]
fn a_launchers_record_is_read_a_piece_at_a_time() {
    let company = Company::new();
    let record = Log(company.launcher("moss-1").join("usage.jsonl"));
    let spent: Vec<Spent> = (0..80u64)
        .map(|i| {
            Spent::of(
                &format!("2026-11-01T12:{:02}:00Z", i % 60),
                "gemini-4-neon-high",
                &[&format!("M-{i}")],
                SpentTokens {
                    input: 100 + i,
                    output: 1,
                    ..SpentTokens::default()
                },
            )
        })
        .collect();
    record.write(&spent);
    let whole = Piecewise {
        path: &record.0,
        kind: Kind::Spends,
    }
    .whole();
    assert_eq!(whole.spends.len(), 80);

    let (pieces, reads) = Piecewise {
        path: &record.0,
        kind: Kind::Spends,
    }
    .pieces();
    assert!(reads > 3, "{reads} reads");
    assert_eq!(pieces.spends, whole.spends);
}
