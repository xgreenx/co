//! The call a turn waits on, in lines as Claude Code writes them.

use co_session::call::Call;

use crate::fixture::Transcripts;

/// An earlier message whose call was cut off with no result.
const CUT_OFF: &str = r#"{"type":"assistant","message":{"id":"msg_0","content":[{"type":"tool_use","id":"t-0","name":"Write","input":{}}]}}"#;
/// Three calls of one message, each on a line of its own.
const FIRST: &str = r#"{"type":"assistant","message":{"id":"msg_1","content":[{"type":"tool_use","id":"t-1","name":"Read","input":{"file_path":"notes"}}]}}"#;
const SECOND: &str = r#"{"type":"assistant","message":{"id":"msg_1","content":[{"type":"tool_use","id":"t-2","name":"Bash","input":{"command":"git push"}}]}}"#;
const THIRD: &str = r#"{"type":"assistant","message":{"id":"msg_1","content":[{"type":"tool_use","id":"t-3","name":"Edit","input":{"command":7}}]}}"#;
/// What Claude Code writes after a call that waits.
const QUEUED: &str = r#"{"type":"queue-operation","operation":"enqueue"}"#;
/// A subagent's call.
const SUBAGENT: &str = r#"{"type":"assistant","isSidechain":true,"message":{"id":"msg_9","content":[{"type":"tool_use","id":"s-1","name":"Grep","input":{}}]}}"#;

/// The line of the result of the call `id`.
fn result(id: &str) -> String {
    format!(
        r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{id}","content":"ok"}}]}}}}"#
    )
}

fn call(tool: &str, command: Option<&str>) -> Call {
    Call {
        tool: tool.to_owned(),
        command: command.map(str::to_owned),
    }
}

/// Break: take the last call for the open one, count a call that has its result, or read on into the message before.
#[test]
fn the_open_call_is_the_first_of_the_last_message_without_a_result() {
    let [first, second, third] = ["t-1", "t-2", "t-3"].map(result);
    let calls = [CUT_OFF, FIRST, SECOND, THIRD, SUBAGENT, QUEUED];
    for (results, open) in [
        (vec![], Some(call("Read", None))),
        (vec![first.as_str()], Some(call("Bash", Some("git push")))),
        (vec![&first, &second], Some(call("Edit", None))),
        (vec![&third, &first, &second], None),
    ] {
        let lines: Vec<&str> = calls.into_iter().chain(results).collect();
        let transcript = Transcripts::new();
        let transcript = transcript.recorded(&lines);
        assert_eq!(transcript.open_call().expect("it reads"), open);
    }
}
