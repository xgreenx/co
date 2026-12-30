//! How the requests stand that a message or a prompt names, as `co hook post` tells it beside them.

use std::{
    error::Error,
    fs,
    io::Write as _,
    process::{
        Command,
        Stdio,
    },
};

use co_core::{
    PullRequestRef,
    daemon::{
        Request,
        Route as _,
    },
};
use co_messages::{
    envelope::{
        PostRoute,
        Posted,
        Sort,
    },
    msg::shown::Shown,
};
use co_review::state::{
    Brief,
    BriefsRoute,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};

use crate::{
    msg::received,
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// What the stand-in is asked.
#[derive(Deserialize)]
#[serde(untagged)]
enum Asked {
    /// `pr.brief`.
    Briefs(Vec<PullRequestRef>),
    /// Any other route.
    Other(IgnoredAny),
}

/// What Claude Code reads of the hook.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    hook_specific_output: Added,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Added {
    additional_context: String,
}

const HEAD: &str = "1111111111111111111111111111111111111111";

/// A message names request 7, the prompt beside it names 8, and the daemon keeps nothing of 9. Breaks, each in turn: tell only what
/// the message names, or only what the prompt does; tell one twice; or say something of the one that is not kept.
#[test]
fn a_request_that_a_message_or_its_prompt_names_comes_with_how_it_stands()
-> Result<(), Box<dyn Error>> {
    let (home, tasks) = (short_home(), tempfile::tempdir()?);
    fs::create_dir_all(tasks.path().join("T-0001"))?;
    let link = |number: u64| format!("https://github.com/acme/shop/pull/{number}");
    let words = format!("{} waits for you, and {} merged.", link(7), link(9));
    let log = tasks.path().join("messages.jsonl");
    fs::write(&log, "")?;
    let posted = Posted {
        shown: Shown {
            whole: vec![received("M-74001", Sort::Notice, &words)],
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
    stand_in.serve(move |request: Request<Asked>| {
        match (request.route.as_str(), request.ask) {
            (PostRoute::NAME, _) => Answer::of(&posted),
            (BriefsRoute::NAME, Asked::Briefs(asked)) => {
                let kept = asked.into_iter().filter(|pr| pr.number != 9);
                let briefs = kept.map(|pr| Brief {
                    stands: format!("request {} at {HEAD}", pr.number),
                    pr,
                    head: HEAD.parse().expect("a commit"),
                    draft: false,
                    next: None,
                });
                Answer::of(&briefs.collect::<Vec<_>>())
            }
            (_, Asked::Briefs(_) | Asked::Other(_)) => Answer::refused("no such route"),
        }
    });

    let input = format!(
        r#"{{"session_id":"5f1c-a7","hook_event_name":"UserPromptSubmit","prompt":"Go on with {} and {}."}}"#,
        link(8),
        link(7)
    );
    let mut hook = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["hook", "prompt"])
        .env("HOME", home.path())
        .env("CO_STORE", tasks.path())
        .env("CLAUDE_CODE_HOST_SESSION_ID", "local_developer")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = hook.stdin.take().ok_or("no standard input")?;
    stdin.write_all(input.as_bytes())?;
    drop(stdin);
    let said: Said = serde_json::from_slice(&hook.wait_with_output()?.stdout)?;
    let added = said.hook_specific_output.additional_context;
    let lines: Vec<&str> = added
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect();
    let line = |number| format!("- {}: request {number} at {HEAD}", link(number));
    assert_eq!(lines, [line(8), line(7)], "{added}");
    assert!(
        added.find(&words) < added.find("as they stand now"),
        "{added}"
    );
    Ok(())
}
