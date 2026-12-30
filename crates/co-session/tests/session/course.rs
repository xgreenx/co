//! What a conversation runs on against what is assigned to it, by lines of the shape Claude Code writes.

use co_core::Effort;
use co_session::{
    course::{
        Assigned,
        Astray,
        Before,
        RanOn,
    },
    transcript::Transcript,
};

use jiff::Timestamp;

use crate::fixture::Transcripts;

const RIGHT: &str = "claude-opus-5-6";
const OTHER: &str = "claude-opus-4-8";

/// A line of the answer `id` that `model` gave at `effort`, `minute` minutes past ten.
fn answer(id: &str, model: &str, effort: &str, minute: u8) -> String {
    format!(
        r#"{{"parentUuid":"p","isSidechain":false,"message":{{"model":"{model}","id":"{id}","type":"message","role":"assistant","content":[]}},"type":"assistant","uuid":"u","timestamp":"2026-12-29T10:{minute:02}:00.000Z","effort":"{effort}"}}"#
    )
}

/// The line of a hook that ran as the session started, `how`.
fn start(how: &str) -> String {
    format!(
        r#"{{"parentUuid":null,"isSidechain":false,"attachment":{{"type":"hook_success","hookName":"SessionStart:{how}","hookEvent":"SessionStart","content":""}},"type":"attachment","timestamp":"2026-12-29T10:00:00.000Z"}}"#
    )
}

/// The line Claude Code writes as it goes on with another model after a refusal.
fn fallback() -> String {
    r#"{"parentUuid":"p","isSidechain":false,"type":"system","subtype":"model_refusal_fallback","trigger":"refusal","scope":"session","originalModel":"claude-opus-5-6","fallbackModel":"claude-opus-4-8","timestamp":"2026-12-29T10:01:00.000Z"}"#.to_owned()
}

/// How a conversation runs against [`RIGHT`] at medium effort.
trait Judged {
    fn judged(&self) -> Option<Astray>;
}

impl Judged for Transcript {
    fn judged(&self) -> Option<Astray> {
        let assigned = Assigned {
            model: RIGHT.to_owned(),
            effort: Effort::Medium,
        };
        let astray = self.astray(&assigned, Timestamp::UNIX_EPOCH);
        let astray = astray.expect("a read");
        let last = self.last_on().expect("a read");
        assert_eq!(last.is_some_and(|on| !assigned.is(&on)), astray.is_some());
        astray
    }
}

/// How a conversation of `lines` runs.
fn of(lines: &[String]) -> Option<Astray> {
    Transcripts::new().recorded(lines).judged()
}

/// `calls` calls on `model` at `effort` between the minutes `since` and `last`, after `before`.
fn astray(
    [model, effort]: [&str; 2],
    [since, last]: [u8; 2],
    calls: usize,
    before: Before,
) -> Option<Astray> {
    let at = |minute: u8| {
        format!("2026-12-29T10:{minute:02}:00Z")
            .parse()
            .expect("a time")
    };
    Some(Astray {
        on: RanOn {
            model: model.to_owned(),
            effort: Some(effort.to_owned()),
        },
        since: at(since),
        last: at(last),
        calls,
        before,
        after_right: false,
    })
}

/// `astray`, in a conversation that ran as assigned before.
fn after_right(astray: Option<Astray>) -> Option<Astray> {
    astray.map(|astray| Astray {
        after_right: true,
        ..astray
    })
}

#[test]
fn a_chat_that_a_refusal_moved_is_astray_since_its_next_call() {
    let lines = [
        start("clear"),
        answer("a", RIGHT, "medium", 1),
        fallback(),
        answer("b", OTHER, "medium", 2),
        answer("b", OTHER, "medium", 2),
        answer("c", OTHER, "medium", 5),
    ];
    assert_eq!(
        of(&lines),
        after_right(astray([OTHER, "medium"], [2, 5], 2, Before::Refusal))
    );
}

#[test]
fn a_chat_that_started_anew_on_another_model_names_the_start() {
    let lines = [
        answer("a", RIGHT, "medium", 1),
        start("resume"),
        answer("b", OTHER, "medium", 2),
    ];
    let before = Before::Start("resume".to_owned());
    assert_eq!(
        of(&lines),
        after_right(astray([OTHER, "medium"], [2, 2], 1, before))
    );
}

#[test]
fn a_conversation_that_never_ran_right_counts_from_its_first_call() {
    let lines = [
        start("clear"),
        answer("a", OTHER, "medium", 1),
        start("resume"),
        answer("b", OTHER, "medium", 3),
    ];
    let before = Before::Start("clear".to_owned());
    assert_eq!(of(&lines), astray([OTHER, "medium"], [1, 3], 2, before));
}

#[test]
fn another_effort_alone_is_astray() {
    let lines = [
        answer("a", RIGHT, "medium", 1),
        answer("b", RIGHT, "high", 2),
    ];
    assert_eq!(
        of(&lines),
        after_right(astray([RIGHT, "high"], [2, 2], 1, Before::Nothing))
    );
}

#[test]
fn a_chat_that_was_set_back_is_kept() {
    let lines = [
        fallback(),
        answer("a", OTHER, "medium", 1),
        answer("b", RIGHT, "medium", 2),
    ];
    assert_eq!(of(&lines), None);
}

/// Break: count a subagent's call, or a line that Claude Code wrote itself.
#[test]
fn a_subagent_and_claude_code_itself_are_no_call_of_the_chat() {
    let aside = answer("b", OTHER, "medium", 2)
        .replace(r#""isSidechain":false"#, r#""isSidechain":true"#);
    let lines = [
        answer("a", RIGHT, "medium", 1),
        aside,
        answer("c", "<synthetic>", "medium", 3),
    ];
    assert_eq!(of(&lines), None);
}

#[test]
fn a_chat_without_a_call_yet_runs_on_nothing() {
    assert_eq!(of(&[start("startup")]), None);
    let gone = Transcript::at(Transcripts::new().projects().join("gone.jsonl"));
    assert_eq!(gone.judged(), None);
}

/// Break: compare the setting's mark of the larger context with an answer's model.
#[test]
fn the_mark_of_a_larger_context_is_no_other_model() {
    let transcripts = Transcripts::new();
    let transcript = transcripts.recorded(&[answer("a", RIGHT, "medium", 1)]);
    let assigned = Assigned {
        model: format!("{RIGHT}[1m]"),
        effort: Effort::Medium,
    };
    let on = transcript.last_on().expect("a read").expect("a call");
    assert!(assigned.is(&on));
}

/// Break: read past the time asked for.
#[test]
fn calls_before_the_time_asked_for_do_not_count() {
    let lines = [
        answer("a", OTHER, "medium", 1),
        answer("b", OTHER, "medium", 5),
        answer("c", OTHER, "medium", 6),
    ];
    let transcripts = Transcripts::new();
    let transcript = transcripts.recorded(&lines);
    let assigned = Assigned {
        model: RIGHT.to_owned(),
        effort: Effort::Medium,
    };
    let from = "2026-12-29T10:05:00Z".parse().expect("a time");
    assert_eq!(
        transcript.astray(&assigned, from).expect("a read"),
        astray([OTHER, "medium"], [5, 6], 2, Before::Earlier)
    );
}
