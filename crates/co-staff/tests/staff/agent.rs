//! A small agent's job, run against an `sh` script standing in for claude: the command it starts, the environment it
//! signs in with, and the answer it reads back.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::PathBuf,
    slice,
    time::Duration,
};

use co_core::{
    Env,
    Home,
    RunError,
    System,
    company::{
        CHECKOUT,
        WAKE_MODEL,
    },
};
use co_fixtures::Program;
use co_staff::{
    agent::{
        AgentError,
        Answer,
        Cents,
        Folders,
        Job,
        Model,
    },
    architect::Architect,
};
use co_usage::{
    Fault,
    JobSpend,
    Tokens,
};
use tempfile::TempDir;

/// A claude that notes its arguments, environment, folder and standard input in its home, prints the home's
/// `printed` and `said`, and exits with the home's `code`.
const CLAUDE: &str = r#"printf '%s\n' "$@" > "$HOME/argv"
env > "$HOME/env"
pwd -P > "$HOME/cwd"
cat > "$HOME/stdin"
cat "$HOME/printed"
cat "$HOME/said" >&2
exit "$(cat "$HOME/code")"
"#;

/// The result claude prints for an answered job: `usage` counts the main loop alone, `modelUsage` every model's
/// requests, a web search's included, and `total_cost_usd` their cost with the search fee.
const ANSWERED: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"the answer","num_turns":2,
"usage":{"input_tokens":2,"cache_creation_input_tokens":762,"cache_read_input_tokens":2638,"output_tokens":40},
"modelUsage":{
"claude-sonnet-5-5":{"inputTokens":2,"outputTokens":40,"cacheReadInputTokens":2638,"cacheCreationInputTokens":762,
"webSearchRequests":2,"costUSD":0.0215,"costBasis":"list"},
"claude-haiku-5-5":{"inputTokens":100,"outputTokens":10,"cacheReadInputTokens":0,"cacheCreationInputTokens":0,
"webSearchRequests":0,"costUSD":0.0001,"costBasis":"list"}},
"total_cost_usd":0.0216}"#;

/// One caller of the agent: its home, its PATH with the stand-in claude, and two folders a job reads.
struct Desk {
    root: TempDir,
}

impl Desk {
    fn new() -> Desk {
        let root = tempfile::tempdir().expect("a temp folder");
        for folder in ["home", "bin", "repo-a", "repo-b"] {
            fs::create_dir_all(root.path().join(folder)).expect("a folder");
        }
        let claude = root.path().join("bin/claude");
        claude
            .script(&format!("#!/bin/sh\n{CLAUDE}"))
            .expect("the claude script");
        let desk = Desk { root };
        desk.prints(ANSWERED, "", 0);
        desk
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.root
            .path()
            .join(name)
            .canonicalize()
            .expect("a folder")
    }

    fn home(&self) -> Home {
        Home::at(self.folder("home"))
    }

    /// Makes claude print `printed`, say `said` and exit `code`.
    fn prints(&self, printed: &str, said: &str, code: i32) {
        let home = self.folder("home");
        fs::write(home.join("printed"), printed).expect("printed");
        fs::write(home.join("said"), said).expect("said");
        fs::write(home.join("code"), code.to_string()).expect("code");
    }

    /// The caller's environment: its home, a PATH that finds the stand-in, and variables no agent may see.
    fn parent(&self) -> Env {
        let path = format!("{}:/bin:/usr/bin", self.folder("bin").display());
        Env(BTreeMap::from(
            [
                ("HOME", self.folder("home").into_os_string()),
                ("PATH", path.into()),
                ("LANG", "en_US.UTF-8".into()),
                ("GH_TOKEN", "gh-secret".into()),
                ("ANTHROPIC_API_KEY", "an-api-key".into()),
                ("CLAUDECODE", "1".into()),
                ("CLAUDE_CODE_HOST_SESSION_ID", "dev-11".into()),
            ]
            .map(|(name, value): (&str, OsString)| (name.into(), value)),
        ))
    }

    fn folders(&self, names: &[&str]) -> Folders {
        let dirs: Vec<PathBuf> = names.iter().map(|name| self.folder(name)).collect();
        Folders::of(&dirs, &self.home()).expect("the folders")
    }

    fn job(&self, text: &str) -> Job {
        Job::of(
            text.to_owned(),
            Model::default(),
            false,
            self.folders(&["repo-a"]),
        )
        .expect("a job")
    }

    fn answer(&self, job: &Job) -> Result<Answer, AgentError> {
        job.answer(&System::default(), &self.home(), &self.parent())
    }

    fn noted(&self, file: &str) -> String {
        fs::read_to_string(self.folder("home").join(file)).expect("claude ran")
    }

    fn argv(&self) -> Vec<String> {
        self.noted("argv").lines().map(str::to_owned).collect()
    }

    fn env(&self) -> BTreeMap<String, String> {
        self.noted("env")
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect()
    }
}

#[test]
fn a_job_runs_claude_on_the_reading_model_with_the_read_tools_and_none_of_the_company_s_context()
 {
    let desk = Desk::new();

    desk.answer(&desk.job("find the lock")).expect("an answer");

    let tools = "Read,Grep,Glob";
    let expected = [
        "-p",
        "--model",
        "claude-sonnet-5-5",
        "--system-prompt",
        Job::SYSTEM,
        "--tools",
        tools,
        "--setting-sources",
        "",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--output-format",
        "json",
    ];
    assert_eq!(desk.argv(), expected.map(str::to_owned));
}

#[test]
fn a_web_job_on_the_searching_model_gets_the_web_tools_and_none_that_read_its_folders() {
    let desk = Desk::new();
    let job = Job::of(
        "find the release notes".to_owned(),
        Model::Search,
        true,
        desk.folders(&["repo-a"]),
    )
    .expect("a job");

    desk.answer(&job).expect("an answer");

    let argv = desk.argv();
    let tools = "WebSearch";
    assert!(
        argv.windows(2)
            .any(|pair| pair == ["--model", "claude-haiku-5-5"]),
        "{argv:?}"
    );
    assert!(
        argv.windows(2).any(|pair| pair == ["--tools", tools]),
        "{argv:?}"
    );
    assert!(
        argv.windows(2)
            .any(|pair| pair == ["--allowedTools", "WebSearch"]),
        "{argv:?}"
    );
}

#[test]
fn a_job_in_a_member_s_role_gets_its_card_the_member_s_model_and_the_limit_of_its_money()
{
    let desk = Desk::new();
    let job = Job::of(
        "which guard is missing?".to_owned(),
        Model::Member,
        false,
        desk.folders(&["repo-a"]),
    )
    .expect("a job")
    .system("You are the architect.".to_owned())
    .at_most(Cents(105));

    desk.answer(&job).expect("an answer");

    let argv = desk.argv();
    for pair in [
        ["--model", &*WAKE_MODEL],
        ["--system-prompt", "You are the architect."],
        ["--max-budget-usd", "1.05"],
    ] {
        assert!(argv.windows(2).any(|had| had == pair), "{pair:?}: {argv:?}");
    }
}

#[test]
fn a_job_past_the_time_its_caller_set_is_ended() {
    let desk = Desk::new();
    let claude = desk.root.path().join("bin/claude");
    claude
        .script("#!/bin/sh\nexec sleep 60\n")
        .expect("the claude script");
    let within = Duration::from_millis(200);

    let ended = desk.answer(&desk.job("find the lock").within(within));

    let ended = ended.expect_err("no answer");
    assert!(
        matches!(&ended, AgentError::Run(RunError::Timeout { deadline, .. }) if *deadline == within),
        "{ended:?}"
    );
}

#[test]
fn a_job_reads_its_text_on_stdin_in_its_first_folder_with_the_others_added() {
    let desk = Desk::new();
    let job = Job::of(
        "compare the two locks\nand say which one waits".to_owned(),
        Model::default(),
        false,
        desk.folders(&["repo-a", "repo-b"]),
    )
    .expect("a job");

    desk.answer(&job).expect("an answer");

    assert_eq!(
        desk.noted("stdin"),
        "compare the two locks\nand say which one waits"
    );
    assert_eq!(
        desk.noted("cwd").trim_end(),
        desk.folder("repo-a").display().to_string()
    );
    let added = desk.folder("repo-b").display().to_string();
    assert!(
        desk.argv()
            .windows(2)
            .any(|pair| pair == ["--add-dir", added.as_str()]),
        "{:?}",
        desk.argv()
    );
}

#[test]
fn the_agent_gets_none_of_the_caller_s_tokens_and_the_settings_proxy() {
    let desk = Desk::new();

    desk.answer(&desk.job("find the lock")).expect("an answer");

    let env = desk.env();
    for (name, value) in [
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1".to_owned()),
        ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1".to_owned()),
        ("CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS", "1".to_owned()),
        ("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1".to_owned()),
        ("FORCE_PROMPT_CACHING_5M", "1".to_owned()),
        ("LANG", "en_US.UTF-8".to_owned()),
        ("HTTPS_PROXY", "http://127.0.0.1:8080".to_owned()),
    ] {
        assert_eq!(env.get(name), Some(&value), "{name}");
    }
    for name in [
        "GH_TOKEN",
        "ANTHROPIC_API_KEY",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDECODE",
        "CLAUDE_CODE_HOST_SESSION_ID",
    ] {
        assert!(!env.contains_key(name), "{name} reached the agent");
    }
}

#[test]
fn the_answer_is_the_result_claude_printed() {
    let desk = Desk::new();

    let answer = desk.answer(&desk.job("find the lock"));

    assert_eq!(answer.expect("an answer").text, "the answer");
}

#[test]
fn the_answer_carries_every_model_s_tokens_its_searches_and_claude_s_whole_cost() {
    let desk = Desk::new();

    let answer = desk.answer(&desk.job("find the lock")).expect("an answer");

    assert_eq!(answer.spent.model, Model::Read);
    assert_eq!(
        answer.spent.tokens,
        Tokens {
            usd: 0.0216,
            ..Tokens::counted(102, 762, 2638, 50)
        }
    );
    assert_eq!(answer.spent.searches, 2);
}

#[test]
fn what_a_job_spent_reads_as_one_line() {
    let desk = Desk::new();

    let answer = desk.answer(&desk.job("find the lock")).expect("an answer");

    assert_eq!(
        answer.spent.to_string(),
        "claude-sonnet-5-5: 102 input, 762 cache write, 2638 cache read, 50 output tokens, 2 web searches, $0.0216 at list price"
    );
}

#[test]
fn a_folder_that_does_not_exist_is_refused_by_its_name() {
    let desk = Desk::new();
    let gone = desk.root.path().join("gone");

    let refused =
        Folders::of(slice::from_ref(&gone), &desk.home()).expect_err("a refusal");

    assert!(
        matches!(&refused, AgentError::Folder { dir, .. } if *dir == gone),
        "{refused:?}"
    );
    assert!(
        refused
            .to_string()
            .starts_with(&format!("the folder {}: ", gone.display())),
        "{refused}"
    );
}

#[test]
fn an_empty_job_is_refused() {
    let desk = Desk::new();

    let refused = Job::of(
        " \n".to_owned(),
        Model::default(),
        false,
        desk.folders(&["repo-a"]),
    )
    .expect_err("a refusal");

    assert!(matches!(refused, AgentError::Empty), "{refused:?}");
}

#[test]
fn an_error_result_is_refused_with_claude_s_text() {
    let desk = Desk::new();
    desk.prints(
        r#"{"type":"result","is_error":true,"result":"Failed to authenticate"}"#,
        "",
        1,
    );

    let refused = desk
        .answer(&desk.job("find the lock"))
        .expect_err("a refusal");

    assert!(
        matches!(&refused, AgentError::Failed { said, .. } if said == "Failed to authenticate"),
        "{refused:?}"
    );
}

#[test]
fn a_job_that_failed_says_what_it_spent_until_then() {
    let desk = Desk::new();
    desk.prints(
        &ANSWERED.replace(r#""is_error":false"#, r#""is_error":true"#),
        "",
        1,
    );

    let refused = desk
        .answer(&desk.job("find the lock"))
        .expect_err("a refusal");
    let spent = refused.spent().expect("what it spent");

    assert_eq!((spent.tokens.usd, spent.searches), (0.0216, 2));
}

#[test]
fn an_answered_job_is_recorded_with_its_model_its_tokens_its_searches_and_their_cost() {
    let desk = Desk::new();

    let answer = desk.answer(&desk.job("find the lock")).expect("an answer");

    let ended = "2026-12-22T06:40:00Z".parse().expect("a moment");
    assert_eq!(
        answer.spent.job(ended),
        JobSpend {
            at: ended,
            model: "claude-sonnet-5-5".to_owned(),
            tokens: Tokens {
                usd: 0.0216,
                ..Tokens::counted(102, 762, 2638, 50)
            },
            searches: 2,
        }
    );
}

#[test]
fn a_job_that_claude_ended_says_why() {
    let desk = Desk::new();
    desk.prints(
        r#"{"type":"result","subtype":"error_max_budget_usd","is_error":true,"errors":["Reached maximum budget ($1.5)"]}"#,
        "",
        1,
    );

    let refused = desk
        .answer(&desk.job("find the lock"))
        .expect_err("a refusal");

    assert_eq!(refused.to_string(), "claude: Reached maximum budget ($1.5)");
}

/// The results are those that claude printed for a name of no model, for a question past its money and without a sign-in. Break: take one
/// for another.
#[test]
fn an_error_names_what_kept_claude_from_an_answer() {
    let desk = Desk::new();
    let refused = |status: u16| {
        format!(
            r#"{{"subtype":"success","is_error":true,"api_error_status":{status},"result":"refused"}}"#
        )
    };
    for (printed, kept) in [
        (refused(404), Fault::Model),
        (refused(401), Fault::SignIn),
        (refused(429), Fault::Limit),
        (refused(529), Fault::Service),
        (refused(400), Fault::Other),
        (
            r#"{"subtype":"success","is_error":true,"api_error_status":null,"api_error":"no_credential","result":"Not logged in · Please run /login"}"#.to_owned(),
            Fault::SignIn,
        ),
        (
            r#"{"subtype":"error_max_budget_usd","is_error":true,"errors":["Reached maximum budget ($0.1)"]}"#.to_owned(),
            Fault::Money,
        ),
    ] {
        desk.prints(&printed, "", 1);
        let failed = desk.answer(&desk.job("find the lock"));
        assert!(
            matches!(&failed, Err(AgentError::Failed { fault, .. }) if *fault == kept),
            "{printed}: {failed:?}"
        );
    }
}

#[test]
fn an_error_with_no_result_says_so() {
    let desk = Desk::new();
    desk.prints(
        r#"{"type":"result","subtype":"error_max_turns","is_error":true}"#,
        "",
        1,
    );

    let refused = desk
        .answer(&desk.job("find the lock"))
        .expect_err("a refusal");

    assert_eq!(refused.to_string(), "claude: an error with no result");
}

#[test]
fn a_claude_that_prints_no_result_is_refused_with_its_exit_and_what_it_said() {
    let desk = Desk::new();
    desk.prints("", "error: unknown option '--setting-sources'\n", 2);

    let refused = desk
        .answer(&desk.job("find the lock"))
        .expect_err("a refusal");

    assert!(
        matches!(&refused, AgentError::Unanswered { code: Some(2), said, .. } if said == "error: unknown option '--setting-sources'"),
        "{refused:?}"
    );
}

#[test]
fn a_model_reads_from_its_name() {
    for (model, word, before) in [
        (Model::Read, "read", "sonnet"),
        (Model::Search, "search", "haiku"),
    ] {
        assert_eq!(model.to_string(), word);
        assert_eq!(word.parse(), Ok(model));
        assert_eq!(before.parse(), Ok(model));
    }
    assert!("judge".parse::<Model>().is_err());
}

#[test]
fn the_home_folder_a_folder_that_holds_it_and_its_hidden_folders_are_refused() {
    let desk = Desk::new();
    fs::create_dir_all(desk.folder("home").join(".aws/sso")).expect("a hidden folder");

    for dir in [
        desk.folder("home"),
        desk.root.path().to_owned(),
        desk.folder("home").join(".aws/sso"),
    ] {
        let refused =
            Folders::of(slice::from_ref(&dir), &desk.home()).expect_err("a refusal");

        assert!(
            matches!(&refused, AgentError::Private(private) if *private == dir.canonicalize().expect("a folder")),
            "{refused:?}"
        );
    }
}

#[test]
fn a_folder_inside_the_home_folder_that_is_not_hidden_is_read() {
    let desk = Desk::new();
    fs::create_dir_all(desk.folder("home").join(&*CHECKOUT)).expect("a clone");
    let clone = desk.folder("home").join(&*CHECKOUT);

    let folders = Folders::of(&[clone], &desk.home());

    assert!(folders.is_ok(), "{folders:?}");
}

/// Breaks: start it without its limits; let it see the company's settings; or tell it anything but its card beside the
/// question.
#[test]
fn an_architect_gets_its_card_one_question_and_its_limits() {
    let desk = Desk::new();
    let architect = Architect {
        card: "You are an architect.".to_owned(),
        text: "Which rule has somebody to know?".to_owned(),
        folder: desk.folders(&["repo-a"]),
        effort: "high".to_owned(),
        dollars: 1.5,
        within: Duration::from_secs(240),
    };
    architect
        .answer(&System::default(), &desk.home(), &desk.parent())
        .expect("an answer");
    let argv = desk.argv();
    let after = |flag: &str| {
        let at = argv.iter().position(|word| word == flag)?;
        argv.get(at + 1).map(String::as_str)
    };
    let set = [
        "--system-prompt",
        "--tools",
        "--setting-sources",
        "--effort",
        "--max-budget-usd",
    ];
    assert_eq!(
        set.map(after),
        [
            Some("You are an architect."),
            Some("Read,Grep,Glob"),
            Some(""),
            Some("high"),
            Some("1.5"),
        ]
    );
    assert!(!desk.env().contains_key("GH_TOKEN"));
}
