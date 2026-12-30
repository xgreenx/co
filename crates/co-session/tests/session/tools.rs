//! Whether a session has a tool, by the entries of its transcript that list some.

use crate::fixture::Transcripts;

const PLAIN: &str =
    r#"{"type":"user","message":{"role":"user","content":"deferred_tools_delta"}}"#;
const QUOTED: &str = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"\"deferred_tools_delta\" mcp__till__open"}]}}"#;
const OTHERS: &str = r#"{"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":["mcp__tillage__plough"]}}"#;
const CAME: &str = r#"{"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":["LSP","mcp__till__open"]}}"#;
const WENT: &str = r#"{"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":[],"removedNames":["mcp__till__open"]}}"#;
const BACK: &str = r#"{"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":[],"readdedNames":["mcp__till__open"]}}"#;
const WHOLE: &str = r#"{"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":["LSP"],"loadedBeforeSummaryNames":[]}}"#;
const LOADED: &str = r#"{"type":"attachment","attachment":{"type":"deferred_tools_delta","addedNames":["LSP"],"loadedBeforeSummaryNames":["mcp__till__open"]}}"#;

/// Breaks: read the first entry that names the tool, or stop at the last entry of any tools; read on past the list a
/// compaction writes; take a text that names the kind for an entry of it.
#[test]
fn the_last_entry_that_names_a_tool_says_whether_the_session_has_it() {
    for (lines, has) in [
        (&[][..], None),
        (&[PLAIN, QUOTED], None),
        (&[OTHERS], Some(false)),
        (&[CAME, OTHERS, QUOTED], Some(true)),
        (&[CAME, WENT, OTHERS], Some(false)),
        (&[CAME, WENT, BACK], Some(true)),
        (&[CAME, WHOLE], Some(false)),
        (&[CAME, WHOLE, LOADED, OTHERS], Some(true)),
    ] {
        let transcripts = Transcripts::new();
        let transcript = transcripts.recorded(lines);
        assert_eq!(
            transcript.has_tool("mcp__till__").expect("it reads"),
            has,
            "{lines:?}"
        );
    }
}

/// Breaks: take the answer of another server, or the first that a server gave; pass over a failure that has a code
/// alone; take one from before the tools came.
#[test]
fn the_last_answer_of_a_server_that_a_session_did_not_reach_is_read() {
    let refused = |server: &str, error: &str| {
        format!(
            r#"{{"type":"attachment","attachment":{{"type":"deferred_tools_delta","failedMcpServers":[{{"name":"{server}","errorCode":"503","error":"{error}"}}]}}}}"#
        )
    };
    let (closed, full, tray) = (
        refused("till", "closed"),
        refused("till", "full"),
        refused("tray", "gone"),
    );
    let coded = r#"{"type":"attachment","attachment":{"type":"deferred_tools_delta","failedMcpServers":[{"name":"till","errorCode":"TOOLS_LIST_FAILED"}]}}"#;
    for (lines, answer) in [
        (&[closed.as_str(), &full, &tray][..], Some("full")),
        (&[tray.as_str()], None),
        (&[closed.as_str(), coded], Some("TOOLS_LIST_FAILED")),
        (&[full.as_str(), CAME, WENT], None),
        (&[CAME, full.as_str()], Some("full")),
    ] {
        let transcripts = Transcripts::new();
        let transcript = transcripts.recorded(lines);
        assert_eq!(
            transcript.failure_of("till").expect("it reads").as_deref(),
            answer,
            "{lines:?}"
        );
    }
}
