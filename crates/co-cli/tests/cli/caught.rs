//! A step refused over an unread message, whose output the shell that ran it caught: the message stays unread, and the hook
//! behind the call brings its text.

use std::{
    error::Error,
    fs,
    io::Write as _,
    path::Path,
    process::{
        Command,
        Output,
        Stdio,
    },
    sync::{
        Arc,
        Mutex,
        PoisonError,
    },
};

use co_core::{
    CLAUDE_CHILD,
    daemon::{
        Request,
        Route as _,
    },
};
use co_messages::{
    envelope::{
        MessageId,
        PostRoute,
        Posted,
        ReadRoute,
        Received,
        ShowRoute,
        Sort,
    },
    messages::record::Wake,
    msg::shown::Shown,
    queue::{
        Item,
        OpenRoute,
    },
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use tempfile::TempDir;

use crate::{
    msg::received,
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// The words of the message that waits.
const WORDS: &str = "Merge nothing: the oven is cold.";
/// The conversation of the member's chat.
const CONVERSATION: &str = "5f1c-a7";

/// What Claude Code reads of the hook.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    hook_specific_output: Added,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Added {
    hook_event_name: String,
    additional_context: String,
}

/// A member's chat that one message waits for, and a daemon that keeps which were marked read.
struct Chat {
    home: TempDir,
    tasks: TempDir,
    marked: Arc<Mutex<Vec<MessageId>>>,
}

impl Chat {
    /// The chat, its daemon answering until the test ends.
    fn open() -> Result<Chat, Box<dyn Error>> {
        let (home, tasks) = (short_home(), tempfile::tempdir()?);
        fs::create_dir_all(tasks.path().join("T-0001"))?;
        let log = tasks.path().join("messages.jsonl");
        fs::write(&log, "")?;
        let marked = Arc::new(Mutex::new(Vec::new()));
        let message = received("M-74001", Sort::Ask, WORDS);
        let posted = Posted {
            shown: Shown {
                whole: vec![message.clone()],
                named: Vec::new(),
            },
            pending: true,
            log,
            end: 0,
            decisions: None,
            staff: None,
        };
        let stand_in = StandIn {
            home: home.path(),
            tasks: tasks.path(),
        };
        let reads = Arc::clone(&marked);
        stand_in.serve(move |request: Request<IgnoredAny>| {
            let mut read = reads.lock().unwrap_or_else(PoisonError::into_inner);
            match request.route.as_str() {
                OpenRoute::NAME => {
                    let open: Vec<Item> = read
                        .is_empty()
                        .then(|| Chat::item(&message))
                        .into_iter()
                        .collect();
                    Answer::of(&open)
                }
                ShowRoute::NAME => Answer::of(&message),
                ReadRoute::NAME => {
                    read.push(message.message.envelope.id);
                    Answer::of(&*read)
                }
                PostRoute::NAME => Answer::of(&posted),
                _ => Answer::refused("no such route"),
            }
        });
        Ok(Chat {
            home,
            tasks,
            marked,
        })
    }

    /// `message` as an item of the chat's queue.
    fn item(message: &Received) -> Item {
        Item::Unread {
            id: message.message.envelope.id,
            from: message.message.envelope.name.clone(),
            at: message.at,
            wake: Wake::Now,
            quiet: false,
            landed: None,
        }
    }

    /// `program` in the chat's environment.
    fn command(&self, program: impl AsRef<Path>) -> Command {
        let mut command = Command::new(program.as_ref());
        command
            .env("HOME", self.home.path())
            .env("CO_STORE", self.tasks.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_dev")
            .env(CLAUDE_CHILD, "1");
        command
    }

    /// What a shell that ran `script` printed; `$CO` is the program, `$CAUGHT` a file of its own.
    fn shell(&self, script: &str) -> Result<Output, Box<dyn Error>> {
        let mut shell = self.command("/bin/sh");
        shell.args(["-c", script]);
        shell
            .env("CO", env!("CARGO_BIN_EXE_co"))
            .env("CAUGHT", self.home.path().join("caught.txt"));
        Ok(shell.output()?)
    }

    /// What the hook behind a call that failed adds for the input `more` beside its conversation.
    fn failed(&self, more: &str) -> Result<String, Box<dyn Error>> {
        let mut hook = self
            .command(env!("CARGO_BIN_EXE_co"))
            .args(["hook", "failed"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = format!(
            r#"{{"session_id":"{CONVERSATION}","hook_event_name":"PostToolUseFailure","tool_name":"Bash","tool_input":{{"command":"./land.sh"}},"error":"Exit code 1"{more}}}"#
        );
        let mut stdin = hook.stdin.take().ok_or("no standard input")?;
        stdin.write_all(input.as_bytes())?;
        drop(stdin);
        Ok(String::from_utf8(hook.wait_with_output()?.stdout)?)
    }

    /// The messages that were marked read.
    fn marked(&self) -> Vec<MessageId> {
        let marked = self.marked.lock().unwrap_or_else(PoisonError::into_inner);
        marked.clone()
    }
}

/// Breaks: mark a message read once it is printed to a file, as Claude Code's own is one; or bring no message behind a call
/// that failed, and the refused member has none of its text.
#[test]
fn a_refusal_that_a_script_catches_leaves_the_message_to_the_hook()
-> Result<(), Box<dyn Error>> {
    for script in [
        r#""$CO" remind done R-9999 > "$CAUGHT" 2>&1"#,
        r#""$CO" remind done R-9999 > "$CAUGHT""#,
        r#"said=$("$CO" remind done R-9999 2>&1); code=$?; said=; exit $code"#,
    ] {
        let chat = Chat::open()?;
        let ran = chat.shell(script)?;
        assert_eq!(ran.status.code(), Some(1), "{script}");
        assert_eq!(chat.marked(), [], "{script}");
        let printed = chat.failed("")?;
        let said: Said = serde_json::from_str(&printed)
            .map_err(|error| format!("{script}: {error}: {printed}"))?;
        let said = said.hook_specific_output;
        assert_eq!(said.hook_event_name, "PostToolUseFailure");
        assert!(
            said.additional_context.ends_with(&format!("\n> {WORDS}")),
            "{script}: {}",
            said.additional_context
        );
    }
    Ok(())
}

/// The refusal names the message, its sender and what prints it by hand, and holds none of its text, which the hook brings.
/// Break: print the text too, and the conversation has it twice.
#[test]
fn a_refusal_in_a_chat_names_the_message_alone() -> Result<(), Box<dyn Error>> {
    let chat = Chat::open()?;
    let ran = chat.shell(r#""$CO" remind done R-9999"#)?;
    assert_eq!(String::from_utf8(ran.stdout)?, "");
    assert_eq!(
        String::from_utf8(ran.stderr)?,
        "co: you have 1 unread message(s), and this step waits for them. Their text comes with the result of this call or of \
         your next one: act on them, then run this again\n\
         - M-74001 from arch-1 at 2026-12-17T16:26:38+00:00: where it does not come, co msg show M-74001 prints it\n"
    );
    Ok(())
}

/// A helper's conversation ends with its task, so a message it was brought would reach nobody. Break: bring it all the same.
#[test]
fn a_helpers_failed_call_brings_no_message() -> Result<(), Box<dyn Error>> {
    let chat = Chat::open()?;
    assert_eq!(chat.failed(r#","agent_id":"a91""#)?, "");
    Ok(())
}
