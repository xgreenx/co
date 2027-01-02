//! What a conversation has in view behind its last compaction.

use std::fs;

use co_session::{
    in_view::ToolAnswer,
    transcript::Transcript,
};

const BOUNDARY: &str = r#"{"type":"system","subtype":"compact_boundary"}"#;
const CLEARED: &str = r#"{"type":"system","subtype":"microcompact_boundary"}"#;

/// The line of the answer `text` to the call `id`.
fn answer(id: &str, text: &str) -> String {
    format!(
        r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"{id}","content":{text}}}]}}}}"#
    )
}

/// The line of a model's answer that read `tokens`.
fn read(tokens: u64) -> String {
    format!(
        r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"ok"}}],"usage":{{"input_tokens":2,"cache_read_input_tokens":{tokens}}}}}}}"#
    )
}

/// Breaks: read what stands before the compaction, or what was cleared; take a line that no model answered, whose usage is zero, for
/// the first answer, or the last answer for it; count a subagent's; take a text that quotes a boundary for one; or lose an answer
/// that comes in parts. Or take what a later answer's calls brought for the first one's, or lose one whose call has a line of its own.
#[test]
fn a_conversation_has_in_view_what_stands_behind_its_last_compaction() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("one.jsonl");
    let quoted = serde_json::to_string(&format!("a {BOUNDARY} b")).unwrap();
    let laid = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"kept","name":"Bash","input":{}}],"usage":{"input_tokens":0}}}"#;
    let aside =
        answer("aside", r#""of a subagent""#).replacen("{", r#"{"isSidechain":true,"#, 1);
    let parts = r#"[{"type":"text","text":"in "},{"type":"text","text":"parts"}]"#;
    let view = |lines: &[&str]| {
        fs::write(&path, lines.join("\n") + "\n").unwrap();
        let view = Transcript::at(path.clone()).in_view().unwrap();
        let ids = |all: &[ToolAnswer]| -> Vec<String> {
            all.iter().map(|one| one.call.clone()).collect()
        };
        (ids(&view.answers), ids(view.opening()), view)
    };
    let old = answer("old", r#""gone""#);
    let kept = answer("kept", &quoted);
    let (first, last) = (read(100), read(900));
    let later = answer("later", parts);
    let lines = [&old, BOUNDARY, laid, &kept, &aside, &first, &later, &last];
    let (all, opening, view_of_all) = view(&lines);
    assert_eq!(all, ["kept", "later"]);
    assert_eq!(opening, ["kept"]);
    assert_eq!(view_of_all.begins, Some(102));
    assert_eq!(view_of_all.answers[0].text, format!("a {BOUNDARY} b"));
    assert_eq!(view_of_all.answers[1].text, "in parts");

    let (all, opening, unread) = view(&[&first, &old, BOUNDARY, laid, &kept]);
    assert_eq!((all, opening), (vec!["kept".to_owned()], Vec::new()));
    assert_eq!(unread.begins, None, "nobody read it yet");

    let (all, opening, cleared) = view(&[&kept, &first, CLEARED, &later, &last]);
    assert_eq!((all, opening), (vec!["later".to_owned()], Vec::new()));
    assert_eq!(cleared.begins, None);

    let (all, _, none) = view(&[&kept, &first]);
    assert_eq!(all, ["kept"]);
    assert_eq!(none.first(), []);

    let named = |line: &str, id: &str| {
        line.replacen(r#""message":{"#, &format!(r#""message":{{"id":"{id}","#), 1)
    };
    let (one, two) = (named(&first, "m-1"), named(&last, "m-2"));
    let (beside, next) = (answer("beside", r#""b""#), answer("next", r#""c""#));
    let (_, opening, three) = view(&[&kept, &one, &later, &one, &beside, &two, &next]);
    assert_eq!(opening, ["kept"]);
    assert_eq!(three.first(), &three.answers[1..3]);
}

/// Claude Code leaves the last messages as they are, before the line of its compaction. Breaks: take them for lost; take others
/// there for kept; or count them as what the conversation begins with now.
#[test]
fn what_a_compaction_keeps_before_its_line_is_in_view() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("one.jsonl");
    let named = |id: &str| {
        answer(id, r#""text""#).replacen('{', &format!(r#"{{"uuid":"u-{id}","#), 1)
    };
    let boundary = r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"preservedMessages":{"uuids":["u-far","u-tail","u-end"]}}}"#;
    let (far, gone, tail, end) =
        (named("far"), named("gone"), named("tail"), named("end"));
    let (before, first) = (read(700), read(100));
    let laid = answer("laid", r#""again""#);
    let lines = [
        &*far, BOUNDARY, &gone, &tail, &before, &end, boundary, &laid, &first,
    ];
    fs::write(&path, lines.join("\n") + "\n").unwrap();
    let view = Transcript::at(path).in_view().unwrap();
    let all: Vec<&str> = view.answers.iter().map(|one| one.call.as_str()).collect();
    assert_eq!(all, ["laid", "tail", "end"]);
    assert_eq!(view.opening(), &view.answers[..1]);
    assert_eq!(view.begins, Some(102));
}
