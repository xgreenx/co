//! The answers the safeguards refused, and how each turn went on, read pass by pass.

use co_session::{
    refusal::{
        After,
        Refusals,
        Stop,
    },
    transcript::Transcript,
};

use crate::fixture::{
    Line,
    Transcripts,
};

const OPUS_6: &str = "claude-opus-5-6";
const OPUS_5: &str = "claude-opus-5-5";

/// The stops told: each refused message's id and how its turn went on.
trait Told {
    fn told(&self) -> Vec<(String, After)>;
}

impl Told for Transcript {
    /// The stops a whole read of the transcript tells.
    fn told(&self) -> Vec<(String, After)> {
        self.refused(Refusals::default())
            .expect("a read")
            .stops
            .told()
    }
}

impl Told for [Stop] {
    fn told(&self) -> Vec<(String, After)> {
        self.iter()
            .map(|stop| (stop.refusal.id.clone(), stop.after.clone()))
            .collect()
    }
}

#[test]
fn a_refusal_another_model_answers_is_a_switch() {
    let transcripts = Transcripts::new();
    let transcript = transcripts.transcript(&[
        Line::answered("a1", "msg_1", OPUS_6, "refusal"),
        Line::answered("a2", "msg_2", OPUS_5, "tool_use"),
    ]);
    assert_eq!(
        transcript.told(),
        [("msg_1".to_owned(), After::Switched(OPUS_5.to_owned()))]
    );
}

#[test]
fn a_refusal_whose_retry_is_refused_ends_unanswered() {
    let transcripts = Transcripts::new();
    let transcript = transcripts.transcript(&[
        Line::answered("a1", "msg_1", OPUS_6, "refusal"),
        Line::answered("a1b", "msg_1", OPUS_6, "refusal"),
        Line::prompt("u1", "continuing once with that noted"),
        Line::refused_again("a2", OPUS_6),
    ]);
    assert_eq!(transcript.told(), [("msg_1".to_owned(), After::Unanswered)]);
}

#[test]
fn a_stop_no_model_line_showed_is_told_by_claude_codes_own_line() {
    let transcripts = Transcripts::new();
    let transcript = transcripts.transcript(&[Line::refused_again("a1", OPUS_6)]);
    let read = transcript.refused(Refusals::default()).expect("a read");
    let told: Vec<(String, String, After)> = read
        .stops
        .into_iter()
        .map(|stop| (stop.refusal.id, stop.refusal.model, stop.after))
        .collect();
    assert_eq!(
        told,
        [("a1".to_owned(), OPUS_6.to_owned(), After::Unanswered)]
    );
}

#[test]
fn an_ordinary_end_and_a_retry_the_same_model_answers_tell_no_stop() {
    let transcripts = Transcripts::new();
    let transcript = transcripts.transcript(&[
        Line::answered("a1", "msg_1", OPUS_6, "end_turn"),
        Line::answered("a2", "msg_2", OPUS_6, "refusal"),
        Line::answered("a3", "msg_3", OPUS_6, "end_turn"),
    ]);
    assert_eq!(transcript.told(), []);
}

#[test]
fn a_refusal_waits_across_passes_for_the_line_that_tells_its_outcome() {
    let transcripts = Transcripts::new();
    let transcript =
        transcripts.transcript(&[Line::answered("a1", "msg_1", OPUS_6, "refusal")]);
    let first = transcript.refused(Refusals::default()).expect("a pass");
    let open = first.kept.open.as_ref().map(|open| open.id.clone());
    assert_eq!(
        (first.stops.told(), open),
        (vec![], Some("msg_1".to_owned()))
    );
    transcripts.append(&[Line::refused_again("a2", OPUS_6)]);
    let next = transcript.refused(first.kept).expect("a pass");
    assert_eq!(
        (next.stops.told(), next.kept.open),
        (vec![("msg_1".to_owned(), After::Unanswered)], None)
    );
}

#[test]
fn words_in_a_message_make_no_refusal() {
    let transcripts = Transcripts::new();
    // A refusal line's own words, as anyone can type them into a message.
    let words = r#"{"type":"assistant","message":{"id":"msg_9","model":"claude-opus-5-6","stop_reason":"refusal"},"isApiErrorMessage":true}"#;
    let transcript = transcripts.transcript(&[
        Line::prompt("u1", words),
        Line::answered("a1", "msg_1", OPUS_6, "end_turn").saying(words),
        Line::answered("a2", "msg_2", OPUS_5, "end_turn").saying(words),
    ]);
    assert_eq!(transcript.told(), []);
}
