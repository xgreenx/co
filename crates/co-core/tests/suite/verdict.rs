//! `VerdictText`: a verdict's parts and its unpaired fence.
//!
//! `fixtures/verdict/cut.jsonl` holds sample verdicts, one `Case` a line: the text, its parts and its unpaired fence.

use co_core::{VerdictText, json_lines};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Case {
    body: String,
    parts: Vec<String>,
    unpaired: Option<String>,
}

fn cases() -> Vec<Case> {
    json_lines(include_str!("../fixtures/verdict/cut.jsonl"))
        .into_iter()
        .map(|line| serde_json::from_str(line).expect("a case"))
        .collect()
}

/// A verdict is cut at numbered findings and section headings outside fenced blocks, with tabs, CRLF, list-item fences
/// and inline code read as CommonMark reads them.
#[test]
fn a_verdict_is_cut_at_its_findings_and_sections() {
    let cases = cases();
    assert_eq!(cases.len(), 19);
    for case in &cases {
        assert_eq!(VerdictText::new(&case.body).parts(), case.parts, "{:?}", case.body);
    }
}

/// Only a line end starts a line: a number after a Unicode line separator is its line's text.
#[test]
fn a_line_separator_starts_no_finding() {
    let body = "1. One\u{2028}2. still one\n3. Two\n";
    assert_eq!(
        VerdictText::new(body).parts(),
        ["1. One\u{2028}2. still one\n", "3. Two\n"]
    );
}

/// The first fence no fence of its own closes is unpaired; a verdict with none has no such fence.
#[test]
fn the_first_fence_none_of_its_own_closes_is_unpaired() {
    let cases = cases();
    assert!(cases.iter().any(|case| case.unpaired.is_some()));
    for case in &cases {
        assert_eq!(
            VerdictText::new(&case.body).unpaired(),
            case.unpaired.as_deref(),
            "{:?}",
            case.body
        );
    }
}
