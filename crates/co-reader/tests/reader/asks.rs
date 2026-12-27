//! What a message wants, against a `claude` that answers what a test wrote.

use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    System,
};
use co_reader::{
    Answerer,
    ApiKey,
    Ask,
    AskError,
    NoApiKey,
};

use crate::caught::Caught;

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
    let answerer = Answerer {
        runner: Arc::<Claude>::clone(&claude),
        program: PathBuf::from("claude"),
        model: "a-model".to_owned(),
        key: KEY.parse().expect("a key"),
        home: PathBuf::from("/answers"),
        env: Env::default(),
    };
    let sorted = answerer.sort(message);
    drop(answerer);
    let claude = Arc::into_inner(claude).expect("the only claude");
    (
        sorted,
        claude.seen.into_inner().expect("an unpoisoned list"),
    )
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
        assert_eq!(
            (sorted.expect("a kind"), seen.len()),
            (Ask::Task, 0),
            "{message}"
        );
    }
    for message in ["My task: fix it", "Tasks", "", "за"] {
        assert_eq!(
            sort(message, r#"{"kind":"question"}"#).1.len(),
            1,
            "{message}"
        );
    }
}

/// Break: take a missing answer for `question`.
#[test]
fn an_answer_of_no_kind_is_an_error_that_quotes_nothing() {
    for answer in ["null", r#"{"kind":"run this"}"#, "{}"] {
        let error = sort("The login fails", answer).0.expect_err("no kind");
        assert!(
            matches!(error, AskError::Unanswered(Some(0))),
            "{answer}: {error}"
        );
        assert!(!error.to_string().contains("run this"), "{error}");
    }
}

/// Breaks: leave out `--tools` or `--bare`; put the message or the key among the arguments; print an environment's
/// values.
#[test]
fn the_session_has_no_tool_and_its_command_shows_no_key() {
    let (_, seen) = sort("The login fails", r#"{"kind":"question"}"#);
    let [Seen { argv, command }] = &seen[..] else {
        panic!("one session, not {}", seen.len());
    };
    assert!(
        argv.windows(2).any(|pair| pair == ["--tools", ""]),
        "{argv:?}"
    );
    assert!(argv.iter().any(|word| word == "--bare"), "{argv:?}");
    assert!(command.contains("ANTHROPIC_API_KEY"), "{command}");
    for kept_out in [KEY, "The login fails"] {
        assert!(!command.contains(kept_out), "{command}");
    }
}

/// Break: keep the caller's HOME, and the session finds the user's sign-in there.
#[test]
fn the_key_is_the_session_s_only_sign_in_and_its_home_the_folder_given() -> io::Result<()>
{
    let claude = Caught::printing(
        r#"{"total_cost_usd":0,"structured_output":{"kind":"question"}}"#,
    )?;
    let home = tempfile::tempdir()?;
    let mut env = claude.env();
    env.0.insert("HOME".into(), "/home/the-user".into());
    env.0
        .insert("CLAUDE_CODE_OAUTH_TOKEN".into(), "a-sign-in".into());
    let answerer = Answerer {
        runner: Arc::new(System::default()),
        program: claude.program(),
        model: "a-model".to_owned(),
        key: KEY.parse().expect("a key"),
        home: home.path().to_owned(),
        env,
    };

    assert_eq!(
        answerer.sort("The login fails").expect("a kind"),
        Ask::Question
    );

    let given = claude.environment()?;
    let folder = home.path().display();
    for line in [
        format!("ANTHROPIC_API_KEY={KEY}"),
        format!("HOME={folder}"),
        format!("CLAUDE_CONFIG_DIR={folder}"),
        format!("TMPDIR={folder}"),
        format!("CLAUDE_CODE_TMPDIR={folder}"),
    ] {
        assert!(given.contains(&line), "{line} is not in {given:?}");
    }
    for foreign in [
        "the-user",
        "a-sign-in",
        "secret",
        "HTTPS_PROXY",
        "NODE_EXTRA_CA_CERTS",
    ] {
        assert!(
            !given.iter().any(|line| line.contains(foreign)),
            "{foreign}: {given:?}"
        );
    }
    Ok(())
}

#[test]
fn a_key_is_one_word_and_never_shown() {
    let key: ApiKey = format!("{KEY}\n").parse().expect("a key");
    assert_eq!(format!("{key:?}"), "ApiKey(..)");
    for text in ["", " \n", "two words", "two\nlines"] {
        assert_eq!(text.parse::<ApiKey>(), Err(NoApiKey), "{text:?}");
    }
}
