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
/// that comes in parts.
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
    assert!(view_of_all.is_compacted);
    assert_eq!(view_of_all.answers[0].text, format!("a {BOUNDARY} b"));
    assert_eq!(view_of_all.answers[1].text, "in parts");

    let (all, opening, unread) = view(&[&first, &old, BOUNDARY, laid, &kept]);
    assert_eq!((all, opening), (vec!["kept".to_owned()], Vec::new()));
    assert_eq!(unread.begins, None, "nobody read it yet");

    let (all, opening, cleared) = view(&[&kept, &first, CLEARED, &later, &last]);
    assert_eq!((all, opening), (vec!["later".to_owned()], Vec::new()));
    assert_eq!(cleared.begins, None);
    assert!(cleared.is_compacted);

    let (all, _, whole) = view(&[&kept, &first]);
    assert_eq!(all, ["kept"]);
    assert!(!whole.is_compacted);
}
