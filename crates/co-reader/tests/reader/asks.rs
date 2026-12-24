//! What a message wants, against a `claude` that answers what a test wrote.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use co_core::{Command, CommandRunner, Done, Env, RunError};
use co_reader::{Answerer, ApiKey, Ask, AskError, NoApiKey};

const KEY: &str = "made-up-key";

/// What one session was started with.
struct Seen {
    argv: Vec<String>,
    command: String,
}

/// A `claude` whose answer is `answer`, keeping what it was started with.
struct Claude {
    answer: &'static str,
    seen: Mutex<Vec<Seen>>,
}

impl CommandRunner for Claude {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        self.seen.lock().expect("an unpoisoned list").push(Seen {
            argv: command.argv().to_vec(),
            command: format!("{command:?}"),
        });
        Ok(Done {
            program: "claude".to_owned(),
            code: Some(0),
            signal: None,
            stdout: format!(
                r#"{{"type":"result","result":"","total_cost_usd":0.001,"structured_output":{}}}"#,
                self.answer
            )
            .into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// What `message` wants once claude answered `answer`, and the sessions that were started.
fn sort(message: &str, answer: &'static str) -> (Result<Ask, AskError>, Vec<Seen>) {
    let claude = Arc::new(Claude {
        answer,
        seen: Mutex::default(),
    });
    let env = [
        ("PATH", "/bin"),
        ("HOME", "/home/somebody"),
        ("USER", "somebody"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "the-user-s-sign-in"),
        ("HTTPS_PROXY", "http://other:1"),
    ];
    let answerer = Answerer {
        runner: Arc::<Claude>::clone(&claude),
        program: PathBuf::from("claude"),
        model: "a-model".to_owned(),
        key: KEY.parse().expect("a key"),
        home: PathBuf::from("/answers"),
        env: Env(env.map(|(name, value)| (name.into(), OsString::from(value))).into()),
    };
    let sorted = answerer.sort(message);
    drop(answerer);
    let claude = Arc::into_inner(claude).expect("the only claude");
    (sorted, claude.seen.into_inner().expect("an unpoisoned list"))
}

#[test]
fn a_message_is_what_the_session_says() {
    for (answer, ask) in [
        (r#"{"kind":"task"}"#, Ask::Task),
        (r#"{"kind":"question"}"#, Ask::Question),
        (r#"{"kind":"cancel"}"#, Ask::Cancel),
        (r#"{"kind":"unclear"}"#, Ask::Unclear),
    ] {
        assert_eq!(sort("The login fails", answer).0.expect("a kind"), ask);
    }
}

/// Break: start a session for each message, and "Task:" can come out as something else.
#[test]
fn a_message_that_begins_with_task_needs_no_session() {
    for message in ["Task: fix the login", " TASK:fix it"] {
        let (sorted, seen) = sort(message, r#"{"kind":"question"}"#);
        assert_eq!((sorted.expect("a kind"), seen.len()), (Ask::Task, 0), "{message}");
    }
    for message in ["My task: fix it", "Tasks", "", "за"] {
        assert_eq!(sort(message, r#"{"kind":"question"}"#).1.len(), 1, "{message}");
    }
}

/// Break: take a missing answer for `question`.
#[test]
fn an_answer_of_no_kind_is_an_error_that_quotes_nothing() {
    for answer in ["null", r#"{"kind":"run this"}"#, "{}"] {
        let error = sort("The login fails", answer).0.expect_err("no kind");
        assert!(matches!(error, AskError::Unanswered(Some(0))), "{answer}: {error}");
        assert!(!error.to_string().contains("run this"), "{error}");
    }
}

/// Breaks: leave out `--tools` or `--bare`; keep the caller's HOME; put the message or the key among the arguments.
#[test]
fn the_session_has_no_tool_and_the_key_is_its_only_sign_in() {
    let (_, seen) = sort("The login fails", r#"{"kind":"question"}"#);
    let [Seen { argv, command }] = &seen[..] else {
        panic!("one session, not {}", seen.len());
    };
    assert!(argv.windows(2).any(|pair| pair == ["--tools", ""]), "{argv:?}");
    assert!(argv.iter().any(|word| word == "--bare"), "{argv:?}");
    for kept_out in [KEY, "The login fails"] {
        assert!(!argv.iter().any(|word| word.contains(kept_out)), "{argv:?}");
    }
    assert!(command.contains("ANTHROPIC_API_KEY"), "{command}");
    for foreign in ["somebody", "the-user-s-sign-in", "other:1"] {
        assert!(!command.contains(foreign), "{foreign}: {command}");
    }
}

#[test]
fn a_key_is_one_word_and_never_shown() {
    let key: ApiKey = format!("{KEY}\n").parse().expect("a key");
    assert_eq!(format!("{key:?}"), "ApiKey(..)");
    for text in ["", " \n", "two words", "two\nlines"] {
        assert_eq!(text.parse::<ApiKey>(), Err(NoApiKey), "{text:?}");
    }
}
