//! The read buffer is as long as the longest read, and the tally lets it go once its first pass ended.

use std::fs;

use co_usage::{
    lines::Reader,
    log::PIECE,
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::fixture::{
    Company,
    Counts,
    Line,
    co,
};

#[test]
fn a_read_reserves_only_the_bytes_it_can_take() {
    let folder = TempDir::new().unwrap_or_else(|e| panic!("{e}"));
    let path = folder.path().join("log.jsonl");
    let line = format!("{}\n", "x".repeat(99));
    fs::write(&path, line.repeat(100)).unwrap_or_else(|e| panic!("{e}"));
    let mut reader = Reader::default();

    let end = reader.read(&path, 0, PIECE, true).end;
    assert_eq!(end, 10_000);
    assert_eq!(reader.capacity(), 10_000);
}

#[test]
fn a_log_read_a_piece_at_a_time_holds_one_piece_at_most() {
    let folder = TempDir::new().unwrap_or_else(|e| panic!("{e}"));
    let path = folder.path().join("log.jsonl");
    let line = format!("{}\n", "x".repeat(99));
    fs::write(&path, line.repeat(100)).unwrap_or_else(|e| panic!("{e}"));
    let mut reader = Reader::default();

    let mut ends = Vec::new();
    let mut held = Vec::new();
    let mut offset = 0;
    while offset < 10_000 {
        offset = reader.read(&path, offset, 4096, true).end;
        ends.push(offset);
        held.push(reader.capacity());
    }
    assert_eq!(ends, [4000, 8000, 10_000]);
    assert_eq!(held, [4096, 4096, 4096]);
}

#[test]
fn the_tally_holds_no_read_buffer_after_its_first_pass_nor_between_answers() {
    let company = Company::new();
    company.running("cd", "local_d", Some("idle"));
    company.transcript("cd").write(&[
        Line::user("Work on T-0001", "12:00"),
        Line::assistant("d1", 1, vec![], ""),
    ]);
    let tally = company.tally();
    tally.first_pass();
    assert_eq!(tally.buffered(), 0);
    let before = tally.answer(&co(), Timestamp::UNIX_EPOCH);

    company.transcript("cd").append(&[
        Line::user("Work on T-0001", "13:00"),
        Line::assistant("d2", 2, vec![], ""),
    ]);
    let after = tally.answer(&co(), Timestamp::UNIX_EPOCH);
    assert_eq!(after.input("T-0001") - before.input("T-0001"), 2);
    assert_eq!(tally.buffered(), 0);
}
