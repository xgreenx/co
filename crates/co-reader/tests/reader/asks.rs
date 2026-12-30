//! What a message wants, against a `claude` that answers what a test wrote.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    System,
    attached::FileKind,
};
use co_reader::{
    Answerer,
    ApiKey,
    Ask,
    AskError,
    NoApiKey,
    Payer,
    Written,
};
use co_usage::{
    Prices,
    prices::FILE,
};

use serde::Deserialize;

use crate::caught::Caught;

/// The model of the sample company.
const MODEL: &str = "claude-haiku-5-5";

const KEY: &str = "made-up-key";

/// What one session was started with.
struct Seen {
    argv: Vec<String>,
    command: String,
    /// What it was given to read.
    input: String,
}

/// A `claude` whose answer is `answer`, keeping what it was started with.
struct Claude {
    answer: &'static str,
    seen: Mutex<Vec<Seen>>,
}

impl CommandRunner for Claude {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        let cat = command
            .clone()
            .with_argv(["/bin/cat".to_owned()])
            .cwd(Path::new("/"));
        let shown = System::default().run(&cat)?;
        self.seen.lock().expect("an unpoisoned list").push(Seen {
            input: String::from_utf8(shown.stdout).expect("a text"),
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

/// `message` in a thread of its own.
fn alone(message: &str) -> Written<'_> {
    Written {
        message,
        in_task: false,
        files: &[],
    }
}

/// What `message` wants once claude answered `answer`, and the sessions that were started.
fn sort(message: &str, answer: &'static str) -> (Result<Ask, AskError>, Vec<Seen>) {
    sort_at(alone(message), answer, (MODEL, Prices::default()))
}

/// The same on `model`, where tokens cost `prices`.
fn sort_at(
    written: Written<'_>,
    answer: &'static str,
    (model, prices): (&str, Prices),
) -> (Result<Ask, AskError>, Vec<Seen>) {
    let claude = Arc::new(Claude {
        answer,
        seen: Mutex::default(),
    });
    let answerer = Answerer {
        runner: Arc::<Claude>::clone(&claude),
        program: PathBuf::from("claude"),
        model: model.to_owned(),
        payer: Payer::Key {
            key: KEY.parse().expect("a key"),
            home: PathBuf::from("/answers"),
            curl: PathBuf::from("curl"),
        },
        folder: PathBuf::from("/answers"),
        env: Env::default(),
    };
    let sorted = answerer.sort(written, &prices);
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

/// What a session is given to read.
#[derive(Deserialize)]
struct Given {
    message: String,
    in_task: bool,
    files: Vec<String>,
}

/// Break: sort a wish in a task's thread as one about an answer.
#[test]
fn the_session_reads_what_stands_around_a_message() {
    for in_task in [true, false] {
        let written = Written {
            in_task,
            files: &[FileKind::Pdf],
            ..alone("Shorter, please")
        };
        let at = (MODEL, Prices::default());
        let (_, seen) = sort_at(written, r#"{"kind":"task"}"#, at);
        let given: Given = serde_json::from_str(&seen[0].input).expect("an input");
        assert_eq!(
            (given.message.as_str(), given.in_task),
            ("Shorter, please", in_task)
        );
        assert_eq!(given.files, ["a PDF"]);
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
    let [Seen { argv, command, .. }] = &seen[..] else {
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

/// What `text` in a company's file of prices makes of them.
fn prices(text: &str) -> Prices {
    let build = tempfile::tempdir().expect("a folder");
    fs::write(build.path().join(FILE), text).expect("the file");
    Prices::of(&Build::at(build.path())).expect("prices")
}

/// Breaks: give a session the dollars of another model, or those of a company's own price where claude counts at the list's;
/// end each session of a model that costs nothing; or start one of
/// a model whose price nobody knows.
#[test]
fn the_sorting_costs_what_its_tokens_cost_on_its_model() {
    let kind = r#"{"kind":"task"}"#;
    let own = |model: &str, input: f64| {
        prices(&format!(
            "[page.own]\nurl = \"https://example.com\"\nread = \"2026-01-31\"\n[model.\"{model}\"]\npage = \"own\"\n\
             card = {{ input = {input:?}, write_5m = 0.0, write_1h = 0.0, read = 0.0, output = 0.0 }}\n"
        ))
    };
    for (model, prices, dollars) in [
        (MODEL, Prices::default(), Some("0.02")),
        (MODEL, own(MODEL, 3.0), Some("0.02")),
        ("acme", own("acme", 3.0), Some("0.3")),
        ("acme", own("acme", 0.0), None),
    ] {
        let (sorted, seen) = sort_at(alone("The login fails"), kind, (model, prices));
        assert_eq!(sorted.expect("a kind"), Ask::Task);
        let argv = &seen[0].argv;
        let given = argv
            .iter()
            .skip_while(|word| *word != "--max-budget-usd")
            .nth(1);
        assert_eq!(given.map(String::as_str), dollars);
    }

    let claude = Arc::new(Claude {
        answer: kind,
        seen: Mutex::default(),
    });
    let answerer = Answerer {
        runner: Arc::<Claude>::clone(&claude),
        program: PathBuf::from("claude"),
        model: "a-model".to_owned(),
        payer: Payer::Key {
            key: KEY.parse().expect("a key"),
            home: PathBuf::from("/answers"),
            curl: PathBuf::from("curl"),
        },
        folder: PathBuf::from("/answers"),
        env: Env::default(),
    };
    let refused = answerer.sort(alone("The login fails"), &Prices::default());
    assert!(matches!(refused, Err(AskError::Unpriced(_))), "{refused:?}");
    assert_eq!(claude.seen.lock().expect("an unpoisoned list").len(), 0);
}

/// Breaks: keep the caller's HOME, and the session finds the user's sign-in there; or let claude send its telemetry.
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
        model: MODEL.to_owned(),
        payer: Payer::Key {
            key: KEY.parse().expect("a key"),
            home: home.path().to_owned(),
            curl: PathBuf::from("curl"),
        },
        folder: home.path().to_owned(),
        env,
    };

    assert_eq!(
        answerer
            .sort(alone("The login fails"), &Prices::default())
            .expect("a kind"),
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
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1".to_owned(),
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

/// Breaks: hand the caller's key on, or start the session with `--bare`, which takes no sign-in but a key.
#[test]
fn a_caller_pays_by_their_own_sign_in_and_no_key() -> io::Result<()> {
    let printed = r#"{"total_cost_usd":0,"structured_output":{"kind":"question"}}"#;
    let claude = Caught::printing(printed)?;
    let folder = tempfile::tempdir()?;
    let mut env = claude.env();
    env.0.insert("HOME".into(), "/home/the-user".into());
    env.0.insert("ANTHROPIC_API_KEY".into(), KEY.into());
    let shown = Arc::new(Claude {
        answer: r#"{"kind":"question"}"#,
        seen: Mutex::default(),
    });
    let runners: [Arc<dyn CommandRunner + Send + Sync>; 2] =
        [Arc::new(System::default()), Arc::<Claude>::clone(&shown)];
    for runner in runners {
        let answerer = Answerer {
            runner,
            program: claude.program(),
            model: MODEL.to_owned(),
            payer: Payer::Caller,
            folder: folder.path().to_owned(),
            env: env.clone(),
        };
        let sorted = answerer.sort(alone("The login fails"), &Prices::default());
        assert_eq!(sorted.expect("a kind"), Ask::Question);
    }

    let given = claude.environment()?;
    assert!(
        given.contains(&"HOME=/home/the-user".to_owned()),
        "{given:?}"
    );
    assert!(
        !given
            .iter()
            .any(|line| line.contains("ANTHROPIC_API_KEY") || line.contains(KEY)),
        "{given:?}"
    );
    let seen = shown.seen.lock().expect("an unpoisoned list");
    assert!(
        !seen[0].argv.iter().any(|word| word == "--bare"),
        "{:?}",
        seen[0].argv
    );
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
