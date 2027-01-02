use std::fs;

use co_session::{
    ContextSize,
    session::SessionId,
    transcript::Transcript,
    turns::By,
};

use crate::fixture::{
    Line,
    Transcripts,
};

#[test]
fn a_session_is_found_in_any_project_folder_and_a_missing_root_holds_none() {
    let written = Transcripts::new();
    let id: SessionId = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2".parse().unwrap();
    assert!(
        Transcript::of_session(written.projects(), &id)
            .unwrap()
            .is_none()
    );
    written.session("other-project", &id, &[Line::answer("a-1")]);
    let found = Transcript::of_session(written.projects(), &id)
        .unwrap()
        .unwrap();
    assert_eq!(
        found.path(),
        written
            .projects()
            .join("other-project")
            .join(id.file_name())
    );
    assert!(
        Transcript::of_session(&written.projects().join("absent"), &id)
            .unwrap()
            .is_none()
    );
}

/// Breaks: leave out the tokens of the cache, read the first call, read a subagent's, or take an answer that read nothing for a call.
#[test]
fn a_conversation_holds_what_its_last_call_read() {
    let written = Transcripts::new();
    let id: SessionId = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc3".parse().unwrap();
    written.session("project", &id, &[Line::answer("a-1")]);
    let context = || {
        Transcript::of_session(written.projects(), &id)
            .unwrap()
            .unwrap()
            .context()
    };
    assert_eq!(context().unwrap(), None, "no call says what it read");
    let calls = [
        Line::read("a-1", [1, 2, 3], false),
        Line::read("a-2", [10, 200, 3000], false),
        Line::read("a-3", [7, 7, 7], true),
        Line::read("a-4", [0, 0, 0], false),
        Line::answer("a-5"),
    ];
    written.session("project", &id, &calls);
    assert_eq!(context().unwrap(), Some(3210));
    let last = Transcript::of_session(written.projects(), &id)
        .unwrap()
        .unwrap()
        .last_call()
        .unwrap()
        .unwrap();
    assert_eq!(last.at, Some(Line::AT.parse().unwrap()));
    assert!(!last.is_compacted);
}

/// The answer that Claude Code writes where the model takes no conversation of that length.
const REFUSED: &str = "{\"type\":\"assistant\",\"apiError\":\"prompt_too_long\",\"message\":{\"usage\":{\"input_tokens\":0}}}\n";

/// Breaks: leave out what came behind the last call, and a review that was laid whole counts as nothing; count what stood before a
/// compaction; end at a subagent's call, or at an answer that read nothing, as that of a failed call; or take any failed call, or one
/// before the last that read something, for a refusal of the conversation's length.
#[test]
fn a_conversation_s_size_tells_what_came_since_its_last_call() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.jsonl");
    let size = |lines: &[&str]| {
        fs::write(&path, lines.concat()).unwrap();
        let size = Transcript::at(path.clone()).size().unwrap();
        let ContextSize {
            read,
            since,
            is_too_long,
        } = size;
        assert_eq!(is_too_long, lines.last() == Some(&REFUSED));
        (read, usize::try_from(since).unwrap())
    };
    let call = "{\"type\":\"assistant\",\"message\":{\"usage\":{\"input_tokens\":7}}}\n";
    let other = "{\"isSidechain\":true,\"message\":{\"usage\":{\"input_tokens\":9}}}\n";
    let failed =
        "{\"type\":\"assistant\",\"message\":{\"usage\":{\"input_tokens\":0}}}\n";
    let boundary = "{\"type\":\"system\",\"subtype\":\"compact_boundary\"}\n";
    let text =
        "{\"type\":\"user\",\"message\":{\"content\":\"the \\\"usage\\\" of it\"}}\n";
    assert_eq!(size(&[]), (None, 0));
    assert_eq!(size(&[text, text]), (None, 2 * text.len()));
    assert_eq!(
        size(&[text, call, text, failed, other]),
        (
            Some(7),
            call.len() + text.len() + failed.len() + other.len()
        )
    );
    assert_eq!(
        size(&[text, call, boundary, text]),
        (None, boundary.len() + text.len())
    );
    assert_eq!(
        size(&[call, REFUSED]),
        (Some(7), call.len() + REFUSED.len())
    );
    assert_eq!(size(&[REFUSED, call]), (Some(7), call.len()));
    assert_eq!(size(&[REFUSED, boundary]), (None, boundary.len()));
    assert_eq!(size(&[text, REFUSED]), (None, text.len() + REFUSED.len()));
}

/// Breaks: tell the size from before a compaction; or take a text that names one for it.
#[test]
fn a_compacted_conversation_holds_what_the_next_call_reads() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("c.jsonl");
    let read = |tokens: u64| {
        format!(
            r#"{{"type":"assistant","message":{{"usage":{{"input_tokens":{tokens}}}}}}}"#
        )
    };
    let boundary = r#"{"type":"system","subtype":"compact_boundary"}"#.to_owned();
    let quoted = r#"{"type":"user","message":{"content":"a \"compact_boundary\" line"}}"#;
    let context = |lines: &[String]| {
        fs::write(&path, lines.join("\n") + "\n").unwrap();
        Transcript::at(path.clone()).context().unwrap()
    };
    assert_eq!(context(&[read(9), quoted.to_owned()]), Some(9));
    assert_eq!(context(&[read(9), boundary.clone()]), None);
    assert_eq!(context(&[read(9), boundary, read(4)]), Some(4));
}

/// A line of a transcript, `fields` after its time.
fn said(kind: &str, uuid: &str, at: &str, fields: &str) -> String {
    format!(r#"{{"type":"{kind}","uuid":"{uuid}","timestamp":"{at}",{fields}}}"#)
}

/// Breaks: fold a text's lines, and a key broken over two of them stands in one with a space; take the app's prompts, a
/// subagent's answer or what a tool gave for something said; count a line twice; or drop the first line.
#[test]
fn the_turns_of_some_hours_are_what_a_person_and_the_model_said_as_written() {
    let written = Transcripts::new();
    let transcript = written.empty();
    let human = r#""origin":{"kind":"human"},"message":{"content":"Merge\n  it."}"#;
    let queued = r#""attachment":{"type":"queued_command","prompt":"And this.","origin":{"kind":"human"}}"#;
    let answer = |text: &str| {
        format!(r#""message":{{"content":[{{"type":"text","text":"{text}"}}]}}"#)
    };
    let lines = [
        said("user", "u-1", "2026-12-25T05:00:00Z", human),
        said(
            "user",
            "u-2",
            "2026-12-25T05:01:00Z",
            r#""origin":{"kind":"plugin"},"message":{"content":"Mail."}"#,
        ),
        said(
            "user",
            "u-3",
            "2026-12-25T05:02:00Z",
            r#""message":{"content":[{"type":"tool_result","content":"ls"}]}"#,
        ),
        said(
            "assistant",
            "a-1",
            "2026-12-25T06:00:00Z",
            &answer("Merged."),
        ),
        said(
            "assistant",
            "a-1",
            "2026-12-25T06:00:00Z",
            &answer("Merged."),
        ),
        said(
            "assistant",
            "a-2",
            "2026-12-25T06:01:00Z",
            &format!(r#""isSidechain":true,{}"#, answer("Aside.")),
        ),
        said("attachment", "u-4", "2026-12-25T07:00:00Z", queued),
        said("user", "u-5", "2026-12-26T05:00:00Z", human),
    ];
    fs::write(transcript.path(), lines.join("\n") + "\n").unwrap();
    let turns = |from: &str, to: &str| {
        let turns = transcript
            .turns(from.parse().unwrap(), to.parse().unwrap())
            .unwrap();
        let shown = turns.into_iter().map(|turn| (turn.by, turn.text));
        shown.collect::<Vec<_>>()
    };
    let day = [
        (By::Person, "Merge\n  it.".to_owned()),
        (By::Model, "Merged.".to_owned()),
        (By::Person, "And this.".to_owned()),
    ];
    assert_eq!(turns("2026-12-25T05:00:00Z", "2026-12-26T05:00:00Z"), day);
    assert_eq!(
        turns("2026-12-25T05:00:01Z", "2026-12-25T07:00:00Z"),
        day[1..2]
    );
    fs::remove_file(transcript.path()).unwrap();
    assert_eq!(turns("2026-12-25T05:00:00Z", "2026-12-26T05:00:00Z"), []);
}

/// Breaks: read what stood before a compaction, a line that only quotes one, or an older prompt than the last; or lose the files that a
/// line of changes does not name, take an older text of one, or keep one that is gone.
#[test]
fn a_conversation_has_what_it_was_started_with_last() {
    let written = Transcripts::new();
    let transcript = written.empty();
    let prompt = |text: &str| {
        format!(
            r#"{{"type":"attachment","attachment":{{"type":"prompt_snapshot","systemPrompt":["Bake.","{text}"]}}}}"#
        )
    };
    let told = |files: &[(&str, &str)], more: &str| {
        let files = files.iter().map(|(path, content)| {
            format!(r#"{{"path":"{path}","type":"User","content":"{content}"}}"#)
        });
        let files = files.collect::<Vec<_>>().join(",");
        format!(
            r#"{{"type":"attachment","attachment":{{"type":"instructions","files":[{files}]{more}}}}}"#
        )
    };
    let files = told(&[("/a.md", "Sweep."), ("/b.md", "Mop.")], "");
    let newer = told(&[("/b.md", "Mop twice.")], r#","changed":true"#);
    let gone = told(&[], r#","changed":true,"removed":["/a.md"]"#);
    let cut = r#"{"type":"system","subtype":"compact_boundary"}"#;
    let quotes = r#"{"type":"user","message":{"content":"{\"type\":\"prompt_snapshot\",\"systemPrompt\":[\"Burn.\"]}"}}"#;
    let (old, card) = (prompt("An old card."), prompt("The card."));
    for (lines, has) in [
        (
            vec![&*files, &old, &card, quotes],
            vec!["Bake.", "The card.", "Sweep.", "Mop."],
        ),
        (vec![&files, &old, cut, &card], vec!["Bake.", "The card."]),
        (
            vec![&files, &card, &newer],
            vec!["Bake.", "The card.", "Sweep.", "Mop twice."],
        ),
        (vec![&files, &newer, &gone], vec!["Mop twice."]),
        (vec![&newer, &files], vec!["Sweep.", "Mop."]),
        (vec![quotes], vec![]),
    ] {
        fs::write(transcript.path(), lines.join("\n") + "\n").unwrap();
        assert_eq!(transcript.started_with().unwrap(), has, "{lines:?}");
    }
}
