//! The application in Slack as `co slack` starts it: its secrets, and the sessions that answer.

use std::{
    error::Error,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
        Stdio,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_cli::cmd::slack::{
    application::Answers,
    key::SlackKeys,
};
use co_core::{
    Build,
    CommandRunner,
    Config,
    Done,
    Env,
    Refusal,
    RunError,
    Whole as _,
};
use co_reader::{
    ApiKey,
    Ask,
    AskError,
    Payer,
    Shelf,
    SlackLevel,
    Written,
};
use co_slack::{
    ChatQuestion,
    Mind as _,
    SlackSettings,
};

use crate::shelf::LIMITS;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A claude that sorts each message as a question, and keeps what it was started with.
#[derive(Default)]
struct Claude(Mutex<Vec<Vec<String>>>);

impl CommandRunner for Claude {
    fn run(&self, command: &co_core::Command<'_>) -> Result<Done, RunError> {
        let mut started = self.0.lock().whole();
        started.push(command.argv().to_vec());
        Ok(Done {
            program: "claude".to_owned(),
            code: Some(0),
            signal: None,
            stdout: br#"{"total_cost_usd":0,"structured_output":{"kind":"question"}}"#
                .to_vec(),
            stderr: Vec::new(),
        })
    }
}

/// Runs `co slack` with `args` in `home`, with no terminal.
fn slack(home: &Path, args: &[&str]) -> Outcome<Output> {
    Ok(Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("slack")
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("CO_GIT", "/usr/bin/git")
        .env("CO_CLAUDE", "/usr/bin/false")
        .stdin(Stdio::null())
        .output()?)
}

/// Types `app`, `bot` and `key` for the secrets of `folder`: how many were asked for, and why not if it is refused.
fn types(folder: &Path, lines: [&str; 3]) -> Outcome<(usize, Option<String>)> {
    let mut left = lines.into_iter();
    let keys = SlackKeys::asked(folder, |_| {
        left.next()
            .map(str::to_owned)
            .ok_or_else(|| Refusal::new("a fourth secret"))
    });
    let asked = lines.len() - left.len();
    match keys {
        Ok(keys) => keys.write(folder)?,
        Err(refusal) => return Ok((asked, Some(refusal.to_string()))),
    }
    Ok((asked, None))
}

const MADE_UP: [&str; 3] = [" xapp-made-up\n", "xoxb-made-up\n", "made-up-key\n"];

/// What the application's sessions are started with, by `runner` at `home`.
fn answers(
    runner: Arc<dyn CommandRunner + Send + Sync>,
    home: &Path,
) -> Outcome<Answers> {
    let build = Build::at(home.join("build"));
    fs::create_dir_all(home.join("build"))?;
    let price = "[model.a-model]\npage = \"anthropic\"\ncard = { input = 1.0, write_5m = 1.25, write_1h = 2.0, read = 0.1, output = 5.0 }\n";
    fs::write(home.join("build/prices.toml"), price)?;
    Ok(Answers {
        runner,
        claude: PathBuf::from("/opt/claude"),
        git: PathBuf::from("/opt/git"),
        co: PathBuf::from("/opt/co"),
        payer: Payer::Key {
            key: "made-up-key".parse()?,
            home: home.to_owned(),
            curl: "curl".into(),
        },
        folder: home.to_owned(),
        env: Env::current(),
        build,
        approvals: Config::load(&Build::compiled())?.approvals,
    })
}

/// `message` in a thread of its own.
fn alone(message: &str) -> Written<'_> {
    Written {
        message,
        in_task: false,
        files: &[],
    }
}

/// Break: name one model for every company, or leave out the limit of an answer.
#[test]
fn an_answer_goes_by_the_model_and_the_limits_of_the_settings() -> Outcome {
    let home = tempfile::tempdir()?;
    let claude = Arc::new(Claude::default());
    let runner: Arc<dyn CommandRunner + Send + Sync> = Arc::<Claude>::clone(&claude);
    let answers = answers(runner, home.path())?;
    let settings: SlackSettings = LIMITS.parse()?;

    assert_eq!(
        answers.sort(alone("Is the refund live?"), &settings)?,
        Ask::Question
    );
    // This claude looks nothing up, so its answer counts for nothing: what it was started with does.
    let replied = answers.reply(&ChatQuestion {
        question: "Is the refund live?",
        thread: &[],
        files: &[],
        shelf: &Shelf::default(),
        level: SlackLevel::Company,
        rules: "Name the unit.",
        settings: &settings,
    });

    assert!(replied.is_err());
    let started = claude.0.lock().whole();
    let [sorts, replies] = &started[..] else {
        return Err(format!("{} sessions", started.len()).into());
    };
    for argv in [sorts, replies] {
        assert_eq!(argv.first().map(String::as_str), Some("/opt/claude"));
        assert!(
            argv.windows(2).any(|two| two == ["--model", "a-model"]),
            "{argv:?}"
        );
        assert!(
            !argv.iter().any(|word| word.contains("made-up-key")),
            "{argv:?}"
        );
    }
    let limit = ["--max-budget-usd", "0.05"];
    assert!(replies.windows(2).any(|two| two == limit), "{replies:?}");
    let served = |word: &String| {
        word.contains("/opt/co") && word.contains("look") && word.contains("/opt/git")
    };
    assert!(replies.iter().any(served), "{replies:?}");
    Ok(())
}

/// A model and its price that the company writes while the application runs. Break: keep the prices of its start.
#[test]
fn a_message_is_sorted_at_the_price_that_stands_there_now() -> Outcome {
    let home = tempfile::tempdir()?;
    let runner: Arc<dyn CommandRunner + Send + Sync> = Arc::new(Claude::default());
    let answers = answers(runner, home.path())?;
    let settings: SlackSettings = LIMITS.replace("a-model", "a-newer-model").parse()?;
    let sorted = || answers.sort(alone("Is the refund live?"), &settings);
    assert!(matches!(sorted(), Err(AskError::Unpriced(_))));

    let file = home.path().join("build/prices.toml");
    let both = fs::read_to_string(&file)?.replace("a-model", "a-newer-model");
    fs::write(&file, both)?;
    assert_eq!(sorted()?, Ask::Question);
    Ok(())
}

/// Break: leave the folder as it was, open to every account.
#[test]
fn the_secrets_lie_where_this_account_alone_reads_them() -> Outcome {
    let home = tempfile::tempdir()?;
    let folder = home.path().join("slack");
    fs::create_dir(&folder)?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;

    assert_eq!(types(&folder, MADE_UP)?, (3, None));

    let mode = |path: &Path| {
        Ok::<_, std::io::Error>(fs::metadata(path)?.permissions().mode() & 0o777)
    };
    assert_eq!(mode(&folder)?, 0o700);
    for (name, holds) in [
        ("app-token", "xapp-made-up"),
        ("bot-token", "xoxb-made-up"),
        ("api-key", "made-up-key"),
    ] {
        assert_eq!(fs::read_to_string(folder.join(name))?, holds);
        assert_eq!(mode(&folder.join(name))?, 0o600, "{name}");
    }
    assert_eq!(ApiKey::read(&folder)?, "made-up-key".parse()?);
    Ok(())
}

/// Break: check them once all are typed, and a wrong first one is refused after the key was typed for nothing.
#[test]
fn a_token_in_the_other_s_place_is_refused_at_once_without_its_text() -> Outcome {
    let home = tempfile::tempdir()?;
    let refused = "co slack: app-token: no token that starts with xapp-".to_owned();
    let swapped = types(home.path(), ["xoxb-made-up", "xapp-made-up", "made-up-key"])?;
    assert_eq!(swapped, (1, Some(refused)));
    Ok(())
}

/// Break: ask for all three each time, and a new token costs a new API key, which its provider shows once.
#[test]
fn an_empty_line_keeps_the_secret_that_is_there() -> Outcome {
    let home = tempfile::tempdir()?;
    let none = "co slack: app-token: there is none yet to keep".to_owned();
    assert_eq!(
        types(home.path(), ["\n", "xoxb-new", "key"])?,
        (1, Some(none))
    );

    types(home.path(), MADE_UP)?;
    assert_eq!(types(home.path(), ["\n", "xoxb-new\n", "\n"])?, (3, None));
    for (name, holds) in [
        ("app-token", "xapp-made-up"),
        ("bot-token", "xoxb-new"),
        ("api-key", "made-up-key"),
    ] {
        assert_eq!(fs::read_to_string(home.path().join(name))?, holds);
    }
    Ok(())
}

/// Break: only make the folder, and what a cut-off session was given to read stays there for good.
#[test]
fn a_start_empties_the_sessions_home() -> Outcome {
    let folder = tempfile::tempdir()?;
    let home = folder.path().join("claude");
    let answers = answers(Arc::new(Claude::default()), &home)?;
    answers.clear_folder()?;
    fs::write(home.join("left"), "a page of a task kept back since")?;
    answers.clear_folder()?;
    assert_eq!(fs::read_dir(&home)?.count(), 0);
    assert_eq!(fs::metadata(&home)?.permissions().mode() & 0o777, 0o700);
    Ok(())
}

/// Break: read them from a pipe, and the secrets stand in the command that wrote them there.
#[test]
fn the_secrets_are_taken_at_a_terminal_alone() -> Outcome {
    let home = tempfile::tempdir()?;
    let done = slack(home.path(), &["key"])?;
    let said = String::from_utf8(done.stderr)?;
    assert!(
        !done.status.success() && said.contains("in a terminal"),
        "{said}"
    );
    Ok(())
}

/// Break: start without the key, and every question ends in an excuse.
#[test]
fn the_application_does_not_start_without_its_key() -> Outcome {
    let home = tempfile::tempdir()?;
    let done = slack(home.path(), &["--door", "/nowhere/slack.sock"])?;
    let said = String::from_utf8(done.stderr)?;
    assert!(!done.status.success(), "{said}");
    assert!(said.contains("co slack: the API key: "), "{said}");
    Ok(())
}
