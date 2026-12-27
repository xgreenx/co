//! `PrState` as GitHub answers it, as a task's log keeps it and as a person reads it.

use co_core::PrState;

/// Break: write GitHub's capitals, and a log's line changes its spelling; read one case alone, and GitHub's answer or
/// the log no longer reads.
#[test]
fn a_state_reads_in_either_case_and_is_written_in_lowercase() {
    for (state, word) in [
        (PrState::Open, "open"),
        (PrState::Merged, "merged"),
        (PrState::Closed, "closed"),
    ] {
        let written = serde_json::to_string(&state).expect("a state writes");
        assert_eq!(written, format!("\"{word}\""));
        assert_eq!(state.to_string(), word);
        for text in [written.clone(), written.to_uppercase()] {
            assert_eq!(
                serde_json::from_str::<PrState>(&text).expect("a state reads"),
                state
            );
        }
    }
    assert!(serde_json::from_str::<PrState>("\"draft\"").is_err());
}
