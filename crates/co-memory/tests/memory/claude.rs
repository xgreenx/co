//! A question to a Claude model through `claude -p`.
//!
//! Fixtures, the line `claude -p --model claude-haiku-5-5 --output-format json` prints, with made-up ids, times and
//! counts:
//! - `claude/answer.json`: a structured answer.
//! - `claude/error.json`: `is_error`, with an API error's text.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use co_core::{Command, CommandRunner, Done, Env, RunError};
use co_memory::{ChatError, ClaudeAsk, ClaudeCli, ClaudeRun, Model};

const ANSWER: &[u8] = include_bytes!("../fixtures/claude/answer.json");
const ERROR: &[u8] = include_bytes!("../fixtures/claude/error.json");
const SCHEMA: &str = r#"{"type": "object"}"#;

/// `claude` as a double: prints its fixture and exits with its code.
struct Answering {
    stdout: &'static [u8],
    code: i32,
}

impl Answering {
    /// `claude -p` run by this double.
    fn cli(&self) -> ClaudeCli<'_> {
        ClaudeCli::new(self, PathBuf::from("claude"), &Env::current(), PathBuf::from("/tmp"))
    }
}

impl CommandRunner for Answering {
    fn run(&self, _command: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: "claude".to_owned(),
            code: Some(self.code),
            signal: None,
            stdout: self.stdout.to_vec(),
            stderr: b"overloaded".to_vec(),
        })
    }
}

fn haiku() -> Model {
    "claude-haiku-5-5".parse().expect("a model")
}

fn ask(model: &Model) -> ClaudeAsk<'_> {
    ClaudeAsk {
        model,
        text: "a question",
        schema: SCHEMA,
    }
}

/// Break: a model's id taken without its form.
#[test]
fn a_model_is_a_claude_id() {
    assert_eq!(haiku().as_str(), "claude-haiku-5-5");
    for other in ["gpt-6", "claude-", "claude haiku"] {
        assert!(other.parse::<Model>().is_err(), "{other}");
    }
}

#[test]
fn a_run_reads_its_answer_and_cost() {
    let runner = Answering {
        stdout: ANSWER,
        code: 0,
    };
    let answer = runner.cli().run(&ask(&haiku())).expect("an answer");
    assert_eq!(answer.usd, 0.0010295);
    assert!(answer.output.is_some_and(|output| output.starts_with('{')));
}

/// Break: `is_error` not read, and the failed run is an answer without output.
#[test]
fn a_model_error_is_the_runs_error() {
    let runner = Answering { stdout: ERROR, code: 1 };
    let failed = runner.cli().run(&ask(&haiku()));
    assert!(
        matches!(&failed, Err(ChatError::Model(why)) if why.contains("529")),
        "{failed:?}"
    );
}

#[test]
fn a_run_with_no_result_fails_with_its_exit() {
    let runner = Answering { stdout: b"", code: 1 };
    let failed = runner.cli().run(&ask(&haiku()));
    assert!(
        matches!(&failed, Err(ChatError::Run(RunError::Failed { .. }))),
        "{failed:?}"
    );
}

#[test]
fn the_command_gives_the_model_no_tools_and_loads_no_settings() {
    let argv = ask(&haiku()).argv(Path::new("/home/m/claude"));
    assert_eq!(argv.first().map(String::as_str), Some("/home/m/claude"));
    let after = |flag: &str| {
        argv.iter()
            .position(|arg| arg == flag)
            .and_then(|at| argv.get(at + 1))
            .map(String::as_str)
    };
    assert_eq!(after("--model"), Some("claude-haiku-5-5"));
    assert_eq!(after("--tools"), Some(""));
    assert_eq!(after("--setting-sources"), Some(""));
    assert_eq!(after("--output-format"), Some("json"));
    assert_eq!(after("--json-schema"), Some(SCHEMA));
    for flag in [
        "--no-session-persistence",
        "--strict-mcp-config",
        "--disable-slash-commands",
    ] {
        assert!(argv.iter().any(|arg| arg == flag), "{flag}");
    }
}

#[test]
fn the_child_keeps_only_the_callers_path_home_and_user() {
    let caller = Env([
        ("PATH", "/usr/bin"),
        ("HOME", "/home/m"),
        ("GH_TOKEN", "secret"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "real"),
        ("ANTHROPIC_API_KEY", "sk-secret"),
        ("HTTPS_PROXY", "http://other:1"),
    ]
    .into_iter()
    .map(|(name, value)| (OsString::from(name), OsString::from(value)))
    .collect());
    let runner = Answering { stdout: b"", code: 0 };
    let env = ClaudeCli::new(&runner, PathBuf::from("claude"), &caller, PathBuf::from("/tmp")).env;
    let names: BTreeSet<_> = env.0.keys().filter_map(|name| name.to_str()).collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "CLAUDE_CODE_DISABLE_ATTACHMENTS",
            "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
            "CLAUDE_CODE_DISABLE_CLAUDE_MDS",
            "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS",
            "HOME",
            "PATH",
        ])
    );
}
