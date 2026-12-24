//! The application in Slack as `co slack` starts it: its secrets, and the sessions that answer.

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use co_cli::cmd::slack::application::Answers;
use co_cli::cmd::slack::key::SlackKeys;
use co_core::{Build, CommandRunner, Config, Done, Env, RunError, SlackLevel, SlackSettings};
use co_reader::{ApiKey, Ask, Shelf};
use co_slack::{ChatQuestion, Mind as _, SlackTokens};

use crate::shelf::LIMITS;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A claude that sorts each message as a question, and keeps what it was started with.
#[derive(Default)]
struct Claude(Mutex<Vec<Vec<String>>>);

impl CommandRunner for Claude {
    fn run(&self, command: &co_core::Command<'_>) -> Result<Done, RunError> {
        let mut started = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        started.push(command.argv().to_vec());
        Ok(Done {
            program: "claude".to_owned(),
            code: Some(0),
            signal: None,
            stdout: br#"{"total_cost_usd":0,"structured_output":{"kind":"question"}}"#.to_vec(),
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

fn made_up() -> Outcome<SlackKeys> {
    Ok(SlackKeys {
        tokens: SlackTokens::of(" xapp-made-up\n", "xoxb-made-up")?,
        key: "made-up-key\n".parse()?,
    })
}

/// Break: name one model for every company, or leave out the limit of an answer.
#[test]
fn an_answer_goes_by_the_model_and_the_limits_of_the_settings() -> Outcome {
    let home = tempfile::tempdir()?;
    let claude = Arc::new(Claude::default());
    let runner: Arc<dyn CommandRunner + Send + Sync> = Arc::<Claude>::clone(&claude);
    let answers = Answers {
        runner,
        claude: PathBuf::from("/opt/claude"),
        git: PathBuf::from("/opt/git"),
        co: PathBuf::from("/opt/co"),
        key: "made-up-key".parse()?,
        home: home.path().to_owned(),
        env: Env::current(),
        approvals: Config::load(&Build::compiled())?.approvals,
    };
    let settings: SlackSettings = LIMITS.parse()?;

    assert_eq!(answers.sort("Is the refund live?", &settings)?, Ask::Question);
    // This claude looks nothing up, so its answer counts for nothing: what it was started with does.
    let replied = answers.reply(&ChatQuestion {
        question: "Is the refund live?",
        thread: &[],
        shelf: &Shelf::default(),
        level: SlackLevel::Company,
        rules: "Name the unit.",
        settings: &settings,
    });

    assert!(replied.is_err());
    let started = claude.0.lock().unwrap_or_else(PoisonError::into_inner);
    let [sorts, replies] = &started[..] else {
        return Err(format!("{} sessions", started.len()).into());
    };
    for argv in [sorts, replies] {
        assert_eq!(argv.first().map(String::as_str), Some("/opt/claude"));
        assert!(argv.windows(2).any(|two| two == ["--model", "a-model"]), "{argv:?}");
        assert!(!argv.iter().any(|word| word.contains("made-up-key")), "{argv:?}");
    }
    let limit = ["--max-budget-usd", "0.05"];
    assert!(replies.windows(2).any(|two| two == limit), "{replies:?}");
    let served = |word: &String| word.contains("/opt/co") && word.contains("look") && word.contains("/opt/git");
    assert!(replies.iter().any(served), "{replies:?}");
    Ok(())
}

/// Break: leave the folder as it was, open to every account.
#[test]
fn the_secrets_lie_where_this_account_alone_reads_them() -> Outcome {
    let home = tempfile::tempdir()?;
    let folder = home.path().join("slack");
    fs::create_dir(&folder)?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;

    made_up()?.write(&folder)?;

    let mode = |path: &Path| Ok::<_, std::io::Error>(fs::metadata(path)?.permissions().mode() & 0o777);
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

/// Break: take the two tokens in either order, and the application connects with the one that posts.
#[test]
fn a_token_in_the_other_s_place_is_refused_without_its_text() {
    let refused = SlackTokens::of("xoxb-made-up", "xapp-made-up").map_err(|error| error.to_string());
    assert_eq!(
        refused.err().as_deref(),
        Some("app-token: no token that starts with xapp-")
    );
}

/// Break: read them from a pipe, and the secrets stand in the command that wrote them there.
#[test]
fn the_secrets_are_taken_at_a_terminal_alone() -> Outcome {
    let home = tempfile::tempdir()?;
    let done = slack(home.path(), &["key"])?;
    let said = String::from_utf8(done.stderr)?;
    assert!(!done.status.success() && said.contains("in a terminal"), "{said}");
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
