//! What a member writes and does, one step for each, in lines as Claude Code writes them.

use std::{
    fs,
    fs::OpenOptions,
    io::Write as _,
};

use co_session::{
    steps::{
        Did,
        Step,
        Steps,
        Tool,
    },
    transcript::Transcript,
};
use jiff::Timestamp;

use crate::fixture::Transcripts;

/// What no step may hold.
const SECRET: &str = "hunter2";

fn at(minute: u8) -> Timestamp {
    format!("2026-12-28T10:{minute:02}:00Z")
        .parse()
        .expect("a time")
}

/// The model's line with one block, written at that minute.
fn block(minute: u8, block: &str) -> String {
    let at = at(minute);
    format!(
        r#"{{"type":"assistant","timestamp":"{at}","isSidechain":false,"message":{{"model":"claude-opus-5-6","content":[{block}]}}}}"#
    )
}

fn text(minute: u8, text: &str) -> String {
    block(minute, &format!(r#"{{"type":"text","text":"{text}"}}"#))
}

fn call(minute: u8, tool: &str, input: &str) -> String {
    block(
        minute,
        &format!(r#"{{"type":"tool_use","id":"t","name":"{tool}","input":{input}}}"#),
    )
}

fn said(minute: u8, text: &str) -> Step {
    Step {
        at: at(minute),
        did: Did::Said(text.to_owned()),
    }
}

/// What these tests do with a transcript.
trait Told {
    /// Writes `text` at its end.
    fn grow(&self, text: &str);

    /// Its steps from that minute on.
    fn told(&self, since: u8) -> Steps;
}

impl Told for Transcript {
    fn grow(&self, text: &str) {
        let mut file = OpenOptions::new()
            .append(true)
            .open(self.path())
            .expect("the transcript");
        file.write_all(text.as_bytes()).expect("it grows");
    }

    fn told(&self, since: u8) -> Steps {
        self.steps(at(since), 99)
            .expect("it reads")
            .expect("it is there")
    }
}

/// Breaks: give a command, a path or a thought a field; count a subagent's line, one the app wrote or a line that only
/// holds an answer's; take a call without a file's name for a read.
#[test]
fn a_step_tells_what_was_done_and_nothing_it_was_done_with() {
    let transcripts = Transcripts::new();
    let bash = format!(r#"{{"command":"echo {SECRET}","description":"Greet"}}"#);
    let bare = format!(r#"{{"command":"echo {SECRET}"}}"#);
    let edit = format!(
        r#"{{"file_path":"/{SECRET}/lib.rs","old_string":"{SECRET}","new_string":"{SECRET}"}}"#
    );
    let own = text(9, SECRET);
    let lines = [
        block(
            1,
            &format!(r#"{{"type":"thinking","thinking":"{SECRET}"}}"#),
        ),
        text(1, "I look."),
        text(1, "  "),
        call(2, "Bash", &bash),
        call(2, "Bash", &bare),
        call(3, "Read", &format!(r#"{{"file_path":"/{SECRET}/a.md"}}"#)),
        call(3, "Read", &format!(r#"{{"file_path":["{SECRET}"]}}"#)),
        call(3, "Edit", &edit),
        call(3, "NotebookEdit", r#"{"notebook_path":"/n.ipynb"}"#),
        call(4, "Grep", &format!(r#"{{"pattern":"{SECRET}"}}"#)),
        call(4, "WebFetch", &format!(r#"{{"url":"{SECRET}"}}"#)),
        call(4, "Agent", &format!(r#"{{"description":"{SECRET}"}}"#)),
        call(4, SECRET, &format!(r#""{SECRET}""#)),
        own.replace(r#""isSidechain":false"#, r#""isSidechain":true"#),
        own.replace("claude-opus-5-6", "<synthetic>"),
        own.replace(
            r#""isSidechain""#,
            r#""isApiErrorMessage":true,"isSidechain""#,
        ),
        format!(
            r#"{{"type":"user","timestamp":"{}","toolUseResult":{own}}}"#,
            at(9)
        ),
    ];
    let steps = transcripts.recorded(&lines).told(0);
    let told: Vec<Did> = steps.steps.into_iter().map(|step| step.did).collect();
    assert_eq!(
        told,
        [
            Did::Said("I look.".into()),
            Did::Ran(Some("Greet".into())),
            Did::Ran(None),
            Did::Read("a.md".into()),
            Did::Used(Tool::Other),
            Did::Changed("lib.rs".into()),
            Did::Changed("n.ipynb".into()),
            Did::Used(Tool::Search),
            Did::Used(Tool::Web),
            Did::Used(Tool::Helper),
            Did::Used(Tool::Other),
        ]
    );
    assert_eq!(steps.broken, 0);
}

/// Breaks: read the piece of a line that is still being written, or count it as broken.
#[test]
fn an_unfinished_line_waits_for_the_next_read() {
    let transcripts = Transcripts::new();
    let transcript = transcripts.recorded(&[text(1, "one")]);
    let two = text(2, "two");
    let (begun, rest) = two.split_at(two.len() - 1);
    transcript.grow(begun);
    let one = Steps {
        steps: vec![said(1, "one")],
        broken: 0,
    };
    assert_eq!(transcript.told(0), one);
    transcript.grow(rest);
    assert_eq!(transcript.told(0), one);
    transcript.grow("\n");
    assert_eq!(transcript.told(0).steps, [said(1, "one"), said(2, "two")]);
}

/// Breaks: end the read at the first line before `since`; or tell a step from before it.
#[test]
fn a_line_written_late_does_not_hide_those_before_it() {
    let transcripts = Transcripts::new();
    let lines = [text(5, "one"), text(4, "late"), text(6, "two")];
    let steps = transcripts.recorded(&lines).told(5);
    assert_eq!(steps.steps, [said(5, "one"), said(6, "two")]);
}

/// Breaks: tell the oldest steps in place of the newest; end at one without a text; or read on past the first with one.
#[test]
fn only_the_newest_steps_are_told() {
    let transcripts = Transcripts::new();
    let two = r#"{"type":"text","text":"two"},{"type":"text","text":"three"}"#;
    let lines = [text(1, "one"), block(2, two), text(3, "four")];
    let transcript = transcripts.recorded(&lines);
    let newest = |most| {
        let read = transcript.steps(at(0), most).expect("it reads");
        read.expect("it is there").steps
    };
    assert_eq!(
        newest(1),
        [said(2, "three"), said(3, "four")],
        "one more, with a text"
    );
    assert_eq!(newest(4).len(), 4);
    let search = r#"{"type":"tool_use","name":"Grep","input":{}}"#;
    let lines = [
        text(1, "one"),
        text(2, "two"),
        block(3, search),
        text(4, "four"),
    ];
    let transcript = transcripts.recorded(&lines);
    let read = transcript.steps(at(0), 1).expect("it reads");
    let read = read.expect("it is there").steps;
    assert_eq!(read.first(), Some(&said(2, "two")));
    assert_eq!(read.len(), 3);
}

/// Break: pass a broken line over without a word, or keep its text.
#[test]
fn a_broken_line_is_counted_and_not_told() {
    let transcripts = Transcripts::new();
    let untimed = text(2, SECRET).replace(&at(2).to_string(), SECRET);
    let shapeless = format!(
        r#"{{"type":"assistant","timestamp":"{}","message":"{SECRET}"}}"#,
        at(3)
    );
    let cut = format!(r#"{{"type":"assistant","message":"{SECRET}"#);
    let lines = [text(1, "one"), untimed, shapeless, cut, text(4, "two")];
    assert_eq!(
        transcripts.recorded(&lines).told(0),
        Steps {
            steps: vec![said(1, "one"), said(4, "two")],
            broken: 3,
        }
    );
}

#[test]
fn a_transcript_that_is_gone_has_no_steps() {
    let transcripts = Transcripts::new();
    let transcript = transcripts.empty();
    assert_eq!(transcript.told(0), Steps::default());
    fs::remove_file(transcript.path()).expect("it goes");
    assert_eq!(transcript.steps(at(0), 9).expect("it reads"), None);
}

/// Breaks: count a tool's result, the app's own context or an answer as a prompt; leave out one that no person typed, or a call
/// of a tool; or stop at the first line that is older.
#[test]
fn what_a_conversation_began_after_a_moment_is_told() {
    let transcripts = Transcripts::new();
    let transcript = Transcript::at(transcripts.projects().join("s.jsonl"));
    let prompt = |id: u8, minute: u8, more: &str, content: &str| {
        format!(
            r#"{{"type":"user","uuid":"u{id}","timestamp":"{}"{more},"message":{{"content":{content}}}}}"#,
            at(minute)
        )
    };
    let with_id =
        |id: u8, line: &str| line.replacen('{', &format!(r#"{{"uuid":"a{id}","#), 1);
    let lines = [
        prompt(1, 1, "", r#""Begin.""#),
        prompt(2, 5, r#","origin":{"kind":"plugin"}"#, r#""A message.""#),
        prompt(3, 6, "", r#"[{"type":"tool_result","content":"done"}]"#),
        prompt(4, 7, r#","isMeta":true"#, r#""Context.""#),
        with_id(7, &text(8, "Done.")),
        with_id(8, &call(8, "Bash", "{}")),
        prompt(5, 9, r#","origin":{"kind":"human"}"#, r#""And now?""#),
        prompt(6, 3, r#","origin":{"kind":"human"}"#, r#""Late.""#),
    ];
    fs::write(transcript.path(), lines.join("\n") + "\n").expect("a transcript");
    for (since, prompts, calls) in [(0, 4, 1), (2, 3, 1), (5, 1, 1), (8, 1, 0), (9, 0, 0)]
    {
        let begun = transcript.begun_after(at(since)).expect("it reads");
        let begun = (begun.prompts.len(), begun.calls.len());
        assert_eq!(begun, (prompts, calls), "{since}");
    }
}
