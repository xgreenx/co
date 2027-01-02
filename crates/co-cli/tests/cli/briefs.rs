//! How the requests stand that a message or a prompt names, as `co hook post` tells it beside them.

use std::{
    error::Error,
    fs,
    io::Write as _,
    path::Path,
    process::{
        Command,
        Stdio,
    },
};

use co_core::{
    Home,
    HookRoom,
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
        Received,
        Sender,
        Sort,
    },
    msg::shown::Shown,
};
use co_review::{
    kept::mark,
    state::{
        Brief,
        BriefsRoute,
    },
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

const CONVERSATION: &str = "7d0c1f9e-5b2a-4c3d-8e4f-000000000001";
const HEAD: &str = "1111111111111111111111111111111111111111";

/// The link of a request.
fn link(number: u64) -> String {
    format!("https://github.com/acme/shop/pull/{number}")
}

/// What `co hook prompt` adds beside `prompt` where a message of `words` waits and the daemon tells of each request but 9 that it stands
/// as `stands` says.
fn added(
    words: &str,
    prompt: &str,
    stands: fn(u64) -> String,
) -> Result<String, Box<dyn Error>> {
    let message = received("M-74001", Sort::Notice, words);
    added_in(short_home().path(), message, prompt, stands)
}

/// The same of `message` in the home at `home`.
fn added_in(
    home: &Path,
    message: Received,
    prompt: &str,
    stands: fn(u64) -> String,
) -> Result<String, Box<dyn Error>> {
    let tasks = tempfile::tempdir()?;
    fs::create_dir_all(tasks.path().join("T-0001"))?;
    let log = tasks.path().join("messages.jsonl");
    fs::write(&log, "")?;
    let posted = Posted {
        shown: Shown {
            whole: vec![message],
            ..Shown::default()
        },
        pending: true,
        log,
        end: 0,
        decisions: None,
        staff: None,
    };
    let stand_in = StandIn {
        home,
        tasks: tasks.path(),
    };
    stand_in.serve(move |request: Request<Asked>| {
        match (request.route.as_str(), request.ask) {
            (PostRoute::NAME, _) => Answer::of(&posted),
            (BriefsRoute::NAME, Asked::Briefs(asked)) => {
                let kept = asked.into_iter().filter(|pr| pr.number != 9);
                let briefs = kept.map(|pr| Brief {
                    stands: stands(pr.number),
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
        r#"{{"session_id":"{CONVERSATION}","hook_event_name":"UserPromptSubmit","prompt":"{prompt}"}}"#
    );
    let mut hook = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["hook", "prompt"])
        .env("HOME", home)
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
    Ok(said.hook_specific_output.additional_context)
}

/// The lines of `added` that tell how a request stands.
fn lines(added: &str) -> Vec<&str> {
    let lines = added.lines();
    lines
        .filter(|line| line.starts_with("  https://"))
        .collect()
}

/// A message names request 7, the prompt beside it names 8, and the daemon keeps nothing of 9. Breaks, each in turn: tell only what
/// the message names, or only what the prompt does; tell one twice; or say something of the one that is not kept.
#[test]
fn a_request_that_a_message_or_its_prompt_names_comes_with_how_it_stands()
-> Result<(), Box<dyn Error>> {
    let words = format!("{} waits for you, and {} merged.", link(7), link(9));
    let prompt = format!("Go on with {} and {}.", link(8), link(7));
    let stands = |number| format!("request {number} at {HEAD}");
    let added = added(&words, &prompt, stands)?;
    let line = |number| format!("  {}: {}", link(number), stands(number));
    assert_eq!(lines(&added), [line(8), line(7)], "{added}");
    assert!(
        added.find(&words) < added.find("as they stand now"),
        "{added}"
    );
    Ok(())
}

/// Breaks: print at a review's hand-in once more what a message brought; or take a member's words for what `co` told of a request.
#[test]
fn what_people_wrote_counts_as_told_once_a_message_brings_it()
-> Result<(), Box<dyn Error>> {
    let home = short_home();
    let kept = Home::at(home.path());
    let project = kept.claude_projects().join("work");
    fs::create_dir_all(&project)?;
    fs::write(project.join(format!("{CONVERSATION}.jsonl")), "{}\n")?;
    let heading = |id: u64| {
        let page = format!("{}#issuecomment-{id}", link(7));
        format!("- bo at 2026-12-17T10:01:00+00:00, {page}")
    };
    let brought = |id: u64, sender: Sender| {
        let words = format!("the latest updates:\n{}\n  > Why twice?", heading(id));
        let mut message = received("M-74001", Sort::Notice, &words);
        message.message.envelope.sender = sender;
        message
    };
    let member = brought(1, Sender::Member("local_arch".parse()?));
    for message in [member, brought(2, Sender::Watcher)] {
        added_in(home.path(), message, "Go on.", |_| String::new())?;
    }
    let seen = fs::read_to_string(kept.cache("co/seen").join(CONVERSATION))?;
    assert!(seen.contains(&mark(&heading(2))), "{seen}");
    assert_eq!(seen.lines().count(), 1, "{seen}");
    Ok(())
}

/// A message fills most of the hook's room, so that not each line fits. Break: leave all of them out then.
#[test]
fn of_more_requests_than_fit_the_first_are_told() -> Result<(), Box<dyn Error>> {
    let words = "word ".repeat(1_500);
    let links: Vec<String> = (1..=5).map(link).collect();
    let added = added(&words, &links.join(" "), |_| "x ".repeat(280))?;
    let told = lines(&added);
    assert!((1..5).contains(&told.len()), "{}: {added}", told.len());
    for (line, link) in told.iter().zip(&links) {
        assert!(line.contains(link.as_str()), "{line}");
    }
    Ok(())
}

/// Break: take a line that is shorter than its heading where the heading does not fit, and the session reads a file's name in place
/// of the message.
#[test]
fn a_line_whose_heading_does_not_fit_is_left_out() -> Result<(), Box<dyn Error>> {
    let mut told = Vec::new();
    // Each message fits by itself. The first leaves room for the heading and its line, the last for the line alone.
    let heading = Shown::default().to_string().encode_utf16().count();
    let first = HookRoom::KEPT - heading - 374;
    for length in (first..first + 260).step_by(40) {
        let added = added(&"w".repeat(length), &link(1), |_| "open".to_owned())?;
        let whole = added.encode_utf16().count();
        assert!(whole <= HookRoom::KEPT, "{whole} beside {length}");
        told.push(lines(&added).len());
    }
    assert_eq!(
        (told.first(), told.last()),
        (Some(&1), Some(&0)),
        "{told:?}"
    );
    Ok(())
}
