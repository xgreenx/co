//! What a member called from a moment on, in lines as Claude Code writes them.

use co_session::calls::Called;
use jiff::Timestamp;
use serde::Deserialize;

use crate::fixture::Transcripts;

#[derive(Debug, Default, PartialEq, Deserialize)]
struct Input {
    command: Option<String>,
}

/// The model's line with one call of `tool`, a part of the answer `id`, written at that minute.
fn call(minute: u8, id: &str, tool: &str, input: &str) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"2026-12-28T10:{minute:02}:00Z","message":{{"id":"{id}","model":"m","content":[{{"type":"tool_use","id":"t","name":"{tool}","input":{input}}}]}}}}"#
    )
}

/// Breaks: count each line of an answer as one; count a call from before the moment, or a subagent's; or lose a call whose input
/// reads as nothing known.
#[test]
fn the_calls_since_a_moment_are_told_with_the_answers_that_hold_them() {
    let transcripts = Transcripts::new();
    let own = call(3, "c", "Bash", r#"{"command":"ls"}"#);
    let transcript = transcripts.recorded(&[
        call(1, "a", "Bash", r#"{"command":"before"}"#),
        call(2, "b", "Bash", r#"{"command":"one"}"#),
        call(2, "b", "Bash", r#"{"command":"two"}"#),
        own.replace(
            "{\"type\":\"assistant\"",
            "{\"type\":\"assistant\",\"isSidechain\":true",
        ),
        call(4, "d", "Grep", r#"{"command":7}"#),
    ]);
    let since: Timestamp = "2026-12-28T10:02:00Z".parse().expect("a time");
    let told = transcript.calls::<Input>(since).expect("it reads");
    let told = told.expect("it is there");
    let called = |tool: &str, command: Option<&str>| Called {
        tool: tool.to_owned(),
        input: Input {
            command: command.map(str::to_owned),
        },
    };
    assert_eq!(told.answers, 2);
    assert_eq!(
        told.calls,
        [
            called("Grep", None),
            called("Bash", Some("two")),
            called("Bash", Some("one")),
        ]
    );
}
