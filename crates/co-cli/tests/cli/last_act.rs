//! The end of a turn with its last act, as `co hook post` tells Claude Code of it.

use std::{
    error::Error,
    fs,
    io::Write as _,
    path::PathBuf,
    process::{
        Command,
        Stdio,
    },
};

use co_cli::cmd::hook::{
    last::LastAct,
    post::Conversation,
};
use co_core::{
    Home,
    TaskId,
    daemon::{
        Request,
        Route as _,
    },
};
use co_messages::{
    envelope::StandsRoute,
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
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The conversation whose calls these are.
const CONVERSATION: &str = "5f1c-a7";
/// A call that is the turn's last act.
const LAST: &str = "cd /work && co pr hand https://github.com/acme/shop/pull/7 --last";

/// What Claude Code reads of the hook.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    #[serde(rename = "continue")]
    goes_on: Option<bool>,
    hook_specific_output: Option<Added>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Added {
    additional_context: Option<String>,
}

/// A member's home and the company's store.
struct Desk {
    home: TempDir,
    tasks: TempDir,
}

impl Desk {
    /// The desk whose daemon names `open` as the member's queue; without a daemon where it is none.
    fn open(open: Option<Vec<Item>>) -> Outcome<Desk> {
        let desk = Desk {
            home: short_home(),
            tasks: tempfile::tempdir()?,
        };
        fs::create_dir_all(desk.tasks.path().join("T-0001"))?;
        if let Some(open) = open {
            let stand_in = StandIn {
                home: desk.home.path(),
                tasks: desk.tasks.path(),
            };
            stand_in.serve(move |request: Request<IgnoredAny>| {
                match request.route.as_ref() {
                    OpenRoute::NAME => Answer::of(&open),
                    StandsRoute::NAME => Answer::of(&None::<String>),
                    _ => Answer::refused("no such route"),
                }
            });
        }
        Ok(desk)
    }

    /// The note of the conversation's last act.
    fn note(&self) -> Outcome<PathBuf> {
        Ok(Home::at(self.home.path())
            .cache("co/last")
            .join(CONVERSATION))
    }

    /// Notes that the last act went through.
    fn went_through(&self) -> Outcome {
        let note = self.note()?;
        fs::create_dir_all(note.parent().ok_or("no folder")?)?;
        Ok(fs::write(note, "")?)
    }

    /// What the hook says after `command`, called by the subagent `agent` or on the main thread.
    fn after(&self, command: &str, agent: Option<&str>) -> Outcome<Said> {
        let agent = agent.map_or_else(String::new, |id| format!(r#""agent_id":"{id}","#));
        let input = format!(
            r#"{{"session_id":"{CONVERSATION}",{agent}"hook_event_name":"PostToolUse","tool_name":"Bash","tool_use_id":"toolu_1","tool_input":{{"command":"{command}"}},"tool_response":{{"stdout":"done"}}}}"#
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["hook", "post"])
            .env("HOME", self.home.path())
            .env("CO_STORE", self.tasks.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_developer")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin.write_all(input.as_bytes())?;
        drop(stdin);
        let said = child.wait_with_output()?.stdout;
        match said.is_empty() {
            true => Ok(Said::default()),
            false => Ok(serde_json::from_slice(&said)?),
        }
    }
}

/// Breaks, each in turn: end the turn after a call that did not go through, one that runs beside the last act, or a subagent's; or
/// keep the note, so that the next last act ends the turn though it was refused.
#[test]
fn a_turn_ends_with_its_last_act_once_that_went_through() -> Outcome {
    let desk = Desk::open(Some(Vec::new()))?;
    assert_eq!(desk.after(LAST, None)?.goes_on, None, "it was refused");

    desk.went_through()?;
    assert_eq!(desk.after("ls", None)?.goes_on, None, "beside it");
    assert_eq!(desk.after(LAST, Some("a91"))?.goes_on, None, "a subagent's");
    assert_eq!(desk.after(LAST, None)?.goes_on, Some(false));
    assert!(!desk.note()?.exists());
    assert_eq!(desk.after(LAST, None)?.goes_on, None, "the next one");
    Ok(())
}

/// Claude Code runs no Stop hook behind such an end. Breaks: end the turn over what the Stop hook would hold it for, without a
/// word of it; or end it where nobody can say what that is.
#[test]
fn a_last_act_ends_no_turn_that_the_stop_hook_would_hold() -> Outcome {
    let task: TaskId = "T-0001".parse()?;
    let desk = Desk::open(Some(vec![Item::Learned { task }]))?;
    desk.went_through()?;
    let said = desk.after(LAST, None)?;
    assert_eq!(said.goes_on, None);
    let added = said
        .hook_specific_output
        .and_then(|said| said.additional_context);
    let added = added.ok_or("it says nothing of what is open")?;
    assert!(added.contains("T-0001"), "{added}");

    let down = Desk::open(None)?;
    down.went_through()?;
    assert_eq!(down.after(LAST, None)?.goes_on, None);
    Ok(())
}

/// Break: take the note of another conversation.
#[test]
fn a_last_act_is_noted_for_its_own_conversation() -> Outcome {
    let desk = Desk::open(None)?;
    desk.went_through()?;
    let home = Home::at(desk.home.path());
    let noted = |id: &str| -> Outcome<bool> {
        let conversation: Conversation = id.parse()?;
        Ok(LastAct::of(&home, &conversation).take())
    };
    assert!(!noted("9e2d-b4")?);
    assert!(noted(CONVERSATION)?);
    assert!(!noted(CONVERSATION)?);
    Ok(())
}
