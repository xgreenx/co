//! A Claude model asked through `claude -p`, with no tools: one text in, one object of the question's schema out.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{Command, CommandRunner, Env};
use serde::Deserialize;

use crate::chat::{ChatError, ClaudeAnswer, ClaudeAsk, ClaudeRun};

/// How long one `claude -p` may take.
const DEADLINE: Duration = Duration::from_secs(300);
/// The caller's variables `claude -p` keeps: its PATH, home and user, so it signs in as the user does.
const KEPT: [&str; 3] = ["PATH", "HOME", "USER"];
/// What `claude -p` runs with besides: no auto memory, CLAUDE.md or git status in its prompt.
const SET: [(&str, &str); 3] = [
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS", "1"),
];

/// `claude -p` on this machine, with no session, settings, MCP servers or slash commands of its own, so it loads no
/// member hooks, starts no lookups and writes no transcript.
pub struct ClaudeCli<'r> {
    /// What runs `claude`.
    pub runner: &'r dyn CommandRunner,
    /// The program to run, `Home::claude`.
    pub program: PathBuf,
    /// The environment it runs with.
    pub env: Env,
    /// The folder it runs in.
    pub folder: PathBuf,
}

impl<'r> ClaudeCli<'r> {
    /// `claude -p` of `program`, run by `runner` in `folder`, with only the variables of `caller` it needs.
    pub fn new(runner: &'r dyn CommandRunner, program: PathBuf, caller: &Env, folder: PathBuf) -> ClaudeCli<'r> {
        let mut env: BTreeMap<OsString, OsString> = KEPT
            .iter()
            .filter_map(|name| caller.0.get_key_value(&OsString::from(name)))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        env.extend(
            SET.iter()
                .map(|(name, value)| (OsString::from(name), OsString::from(value))),
        );
        ClaudeCli {
            runner,
            program,
            env: Env(env).attaching_nothing(),
            folder,
        }
    }
}

impl ClaudeAsk<'_> {
    /// `claude -p`'s command line for this question, `program` being claude.
    pub fn argv(&self, program: &Path) -> Vec<String> {
        let program = program.display().to_string();
        [
            program.as_str(),
            "-p",
            "--model",
            self.model.as_str(),
            "--effort",
            "low",
            "--tools",
            "",
            "--no-session-persistence",
            "--setting-sources",
            "",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--output-format",
            "json",
            "--json-schema",
            self.schema.trim_end(),
        ]
        .map(str::to_owned)
        .to_vec()
    }
}

impl ClaudeRun for ClaudeCli<'_> {
    fn run(&self, ask: &ClaudeAsk<'_>) -> Result<ClaudeAnswer, ChatError> {
        let command = Command::new(ask.argv(&self.program), DEADLINE)
            .input(ask.text)
            .env(self.env.clone())
            .cwd(&self.folder);
        let done = self.runner.run(&command)?;
        match serde_json::from_slice::<Ending>(&done.stdout) {
            Ok(ending) if ending.is_error => Err(ChatError::Model(ending.result.unwrap_or_default())),
            Ok(ending) => Ok(ClaudeAnswer {
                output: ending.structured_output.map(|output| output.to_string()),
                usd: ending.total_cost_usd.unwrap_or_default(),
            }),
            Err(_) => {
                done.checked()?;
                Err(ChatError::Model("claude -p printed no result".to_owned()))
            }
        }
    }
}

/// What `claude -p --output-format json` prints: the answer within the schema and what the run cost.
#[derive(Debug, Deserialize)]
struct Ending {
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    result: Option<String>,
    #[serde(default)]
    total_cost_usd: Option<f64>,
    /// Any object the schema allows; the caller reads it into its own type.
    #[serde(default)]
    structured_output: Option<serde_json::Value>,
}
