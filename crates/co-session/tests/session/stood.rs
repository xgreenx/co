//! What a transcript took since it stood, in lines as Claude Code writes them.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write,
};

use co_session::{
    Added,
    stood::{
        Fate,
        Since,
        Stood,
    },
    transcript::Transcript,
};

use crate::fixture::Transcripts;

/// The model's answer `msg_1`, under way when the transcript stood.
const ANSWER: &str = r#"{"type":"assistant","uuid":"a-1","message":{"id":"msg_1","role":"assistant","content":[{"type":"text","text":"on it"}]}}"#;
/// A later line of the same answer.
const GOES_ON: &str = r#"{"type":"assistant","uuid":"a-2","message":{"id":"msg_1","role":"assistant","content":[{"type":"tool_use","id":"t-1","name":"Bash","input":{}}]}}"#;
/// The tool's result, which a hook's text follows.
const RESULT: &str = r#"{"type":"user","uuid":"u-1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t-1","content":"> planted"}]}}"#;
/// A text a hook added.
const ADDED: &str = r#"{"type":"attachment","uuid":"h-1","attachment":{"type":"hook_additional_context","content":["M-0001 from dev-1"]}}"#;
/// What the hook printed, beside it.
const PRINTED: &str = r#"{"type":"attachment","uuid":"h-2","attachment":{"type":"hook_success","stdout":"M-0002 from dev-1","content":""}}"#;
/// The next answer.
const NEXT: &str = r#"{"type":"assistant","uuid":"a-3","message":{"id":"msg_2","role":"assistant","content":[{"type":"text","text":"done"}]}}"#;
/// A Stop hook's block.
const BLOCKED: &str = r#"{"type":"user","isMeta":true,"uuid":"u-2","message":{"role":"user","content":"Stop hook feedback:\nM-0003 from dev-1"}}"#;
/// A subagent's answer.
const SUBAGENT: &str = r#"{"type":"assistant","isSidechain":true,"uuid":"s-1","message":{"id":"msg_9","role":"assistant","content":[{"type":"text","text":"found"}]}}"#;

/// What Claude Code writes in the model's place once the API refused a request.
const REFUSED: &str = r#"{"type":"assistant","isApiErrorMessage":true,"error":"rate_limit","uuid":"e-1","message":{"id":"e-1","model":"<synthetic>","role":"assistant","content":[{"type":"text","text":"You've hit your limit"}]}}"#;

/// A transcript that Claude Code goes on writing.
trait Grows {
    /// Appends `lines`.
    fn grow(&self, lines: &[&str]);
}

impl Grows for Transcript {
    fn grow(&self, lines: &[&str]) {
        let mut file = OpenOptions::new()
            .append(true)
            .open(self.path())
            .expect("the transcript");
        for line in lines {
            writeln!(file, "{line}").expect("a line");
        }
    }
}

/// What a look at a transcript brought.
trait Brought {
    /// The text of each.
    fn texts(&self) -> Vec<&str>;

    /// What became of each.
    fn fates(&self) -> Vec<Fate>;
}

impl Brought for Since {
    fn texts(&self) -> Vec<&str> {
        self.brought
            .iter()
            .map(|brought| brought.text.as_str())
            .collect()
    }

    fn fates(&self) -> Vec<Fate> {
        self.brought.iter().map(|brought| brought.fate).collect()
    }
}

/// Break: take the refusal for an answer, and a text no model saw reads as answered.
#[test]
fn a_refused_request_answers_nothing_and_a_later_answer_covers_its_texts() {
    let folder = Transcripts::new();
    let transcript = folder.recorded(&[ANSWER]);
    let stood = transcript.stands().expect("it stands");
    transcript.grow(&[RESULT, ADDED]);
    let since = stood.since().expect("it reads");
    assert_eq!((since.fates(), since.over), (vec![Fate::Pending], false));
    transcript.grow(&[REFUSED]);
    let since = stood.since().expect("it reads");
    assert_eq!((since.fates(), since.over), (vec![Fate::Refused], true));
    transcript.grow(&[BLOCKED, NEXT]);
    let since = stood.since().expect("it reads");
    assert_eq!(since.fates(), [Fate::Answered, Fate::Answered]);
}

/// Break: let two chunks of a transcript read backwards meet without an overlap.
#[test]
fn an_answer_split_across_two_reads_is_found() {
    let kind = r#""type":"assistant""#;
    let after_kind = ANSWER.len() - ANSWER.find(kind).expect("its kind");
    // Each byte of the kind meets the 64 KiB read boundary once; then it stands pages back from the line's end.
    for distance in (64 * 1024 - kind.len() - 2..64 * 1024 + 2).chain([300_000]) {
        let folder = Transcripts::new();
        let transcript =
            folder.recorded(&[&format!("{ANSWER}{}", " ".repeat(distance - after_kind))]);
        let stood = transcript.stands().expect("it stands");
        transcript.grow(&[ADDED, GOES_ON]);
        let since = stood.since().expect("it reads");
        assert_eq!(
            since.fates(),
            [Fate::Pending],
            "{distance} bytes from the line's end"
        );
    }
}

/// A text that comes with a second tool of one answer is not answered by that answer's later lines. Break: keep only
/// the answers begun before the first text, and the second text reads as answered.
#[test]
fn an_answer_going_on_answers_no_text_that_came_during_it() {
    let folder = Transcripts::new();
    let transcript = folder.empty();
    let stood = transcript.unwritten();
    transcript.grow(&[BLOCKED, ANSWER, RESULT, ADDED, GOES_ON]);
    let since = stood.since().expect("it reads");
    assert_eq!(since.fates(), [Fate::Answered, Fate::Pending]);
}

/// Break: read `hook_success` too, and what the hook printed counts as brought though it never reached the model.
#[test]
fn a_hooks_text_counts_and_what_the_hook_printed_or_a_tool_answered_does_not() {
    let folder = Transcripts::new();
    let transcript = folder.recorded(&[ANSWER]);
    let stood = transcript.stands().expect("it stands");
    assert_eq!(stood.since().expect("nothing yet"), Since::default());
    transcript.grow(&[GOES_ON, RESULT, ADDED, PRINTED, SUBAGENT]);
    let since = stood.since().expect("it reads");
    assert_eq!(since.texts(), ["M-0001 from dev-1"]);
    assert!(
        !since.over,
        "the same answer going on, and a subagent's, answer no new request"
    );
}

/// Break: count no user line, and a Stop hook's block is never seen to land.
#[test]
fn a_stop_block_counts_and_the_next_answer_says_so() {
    let folder = Transcripts::new();
    let transcript = folder.recorded(&[ANSWER]);
    let stood = transcript.stands().expect("it stands");
    transcript.grow(&[BLOCKED, NEXT]);
    let since = stood.since().expect("it reads");
    assert_eq!(since.texts(), ["Stop hook feedback:\nM-0003 from dev-1"]);
    assert!(since.over);
    assert_eq!(since.fates(), [Fate::Answered]);
}

/// A line half written is read once it is whole. Break: read it as it is, and its text is lost.
#[test]
fn a_line_half_written_waits_for_its_end() {
    let folder = Transcripts::new();
    let transcript = folder.recorded(&[ANSWER]);
    let stood = transcript.stands().expect("it stands");
    let (head, tail) = ADDED.split_at(90);
    let mut file = OpenOptions::new()
        .append(true)
        .open(transcript.path())
        .expect("the transcript");
    write!(file, "{head}").expect("half a line");
    assert_eq!(stood.since().expect("it reads"), Since::default());
    writeln!(file, "{tail}").expect("the rest");
    assert_eq!(
        stood.since().expect("it reads").texts(),
        ["M-0001 from dev-1"]
    );
}

/// It saves and reads back, and a transcript that is gone takes no text any more. Break: refuse a missing file, and
/// its deliveries stay on their way for good.
#[test]
fn a_transcript_that_is_gone_reads_as_over() {
    let folder = Transcripts::new();
    let transcript = folder.recorded(&[ANSWER]);
    let stood = transcript.stands().expect("it stands");
    let saved = serde_json::to_string(&stood).expect("it saves");
    let stood: Stood = serde_json::from_str(&saved).expect("it reads back");
    fs::remove_file(transcript.path()).expect("removed");
    let since = stood.since().expect("a missing file is no failure");
    assert!(since.over && since.brought.is_empty(), "{since:?}");
}

/// Of a result only what `co` added behind the output counts, also where the output was empty and Claude Code took the blank
/// lines before it away. Breaks: read the output too, and a message that a command printed counts as brought; or miss what was
/// added, and it comes again without end.
#[test]
fn what_was_added_behind_an_output_counts_and_the_output_does_not() {
    let added = "M-0001 from dev-1\n> [co's lines end here]\n> go";
    let behind = Added::around(added);
    let reset = "\nShell cwd was reset to /work";
    for output in [
        format!("> planted{behind}"),
        behind.trim_start().to_owned(),
        format!("> planted{behind}{reset}"),
    ] {
        assert_eq!(Added::of(&output), Some(added), "{output}");
        let rest = output.replace(&behind, "").replace(behind.trim_start(), "");
        assert_eq!(Added::without(output.clone(), |line| line), rest);

        let folder = Transcripts::new();
        let transcript = folder.recorded(&[ANSWER]);
        let stood = transcript.stands().expect("it stands");
        let output = serde_json::to_string(&output).expect("a text");
        transcript.grow(&[&RESULT.replace("\"> planted\"", &output), NEXT]);
        let since = stood.since().expect("it reads");
        assert_eq!(since.texts(), [added]);
        assert_eq!(since.fates(), [Fate::Answered]);
    }
    for output in [
        "> planted",
        &format!("a row of a log: {}", behind.trim_start()),
    ] {
        assert_eq!(Added::of(output), None, "{output}");
        assert_eq!(Added::without(output.to_owned(), |line| line), output);
    }
}
