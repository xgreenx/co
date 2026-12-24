//! `VerdictText`: a verdict's unpaired fence.
//!
//! `fixtures/verdict/fences.jsonl` holds sample verdicts, one `Case` a line: the text and its unpaired fence.

use co_core::{VerdictText, json_lines};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Case {
    body: String,
    unpaired: Option<String>,
}

fn cases() -> Vec<Case> {
    json_lines(include_str!("../fixtures/verdict/fences.jsonl"))
        .into_iter()
        .map(|line| serde_json::from_str(line).expect("a case"))
        .collect()
}

/// The first fence no fence of its own closes is unpaired; a verdict with none has no such fence.
#[test]
fn the_first_fence_none_of_its_own_closes_is_unpaired() {
    let cases = cases();
    assert_eq!(cases.len(), 19);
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
