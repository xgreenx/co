//! A small agent: one headless claude for a narrow job a member hands it, such as searching repos, reading and
//! summarising, or researching a question on the web. It starts with a short system prompt and only the tools the job
//! needs. It loads no settings, hooks, CLAUDE.md, auto-memory, skills or MCP servers, and signs in as a wake does.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt;
use std::io;
use std::path::{Component, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use co_core::{Command, CommandRunner, Env, Home, RunError};
use co_usage::{JobSpend, Tokens};
use jiff::Timestamp;
use serde::Deserialize;
use thiserror::Error;

use crate::wake::KEPT;

/// The tools a job reads its folders with: claude lets them read inside the folders and refuses them outside.
const READ: [&str; 3] = ["Read", "Grep", "Glob"];
/// The tool a web job gets instead of [`READ`], so a page it finds cannot steer it to read a file and send it out. It
/// is allowed outright: claude asks before each search, and `-p` has no one to ask.
const WEB: [&str; 1] = ["WebSearch"];
/// The switches that keep the company's context out of the agent's first request, beside `--setting-sources ""`.
const BARE: [&str; 3] = [
    "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
    "CLAUDE_CODE_DISABLE_CLAUDE_MDS",
    "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS",
];

/// The model a job runs on: a cheaper one than the members' Opus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Model {
    /// Sonnet, for reading, summarising and research.
    #[default]
    Sonnet,
    /// Haiku, for a plain search.
    Haiku,
}

impl Model {
    /// Its id in a model call.
    pub fn id(self) -> &'static str {
        match self {
            Model::Sonnet => "claude-sonnet-5-5",
            Model::Haiku => "claude-haiku-5-5",
        }
    }
}

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Model::Sonnet => "sonnet",
            Model::Haiku => "haiku",
        })
    }
}

/// A model name that is neither `sonnet` nor `haiku`.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("no model {0}: sonnet or haiku")]
pub struct UnknownModel(String);

impl FromStr for Model {
    type Err = UnknownModel;

    fn from_str(name: &str) -> Result<Model, UnknownModel> {
        [Model::Sonnet, Model::Haiku]
            .into_iter()
            .find(|model| model.to_string() == name)
            .ok_or_else(|| UnknownModel(name.to_owned()))
    }
}

/// The folders a job reads, each resolved: it runs in the first, and the others are added to what it may read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders(Vec<PathBuf>);

impl Folders {
    /// `dirs`, each resolved. A folder that does not exist is refused, and so is the home folder, a folder that holds
    /// it, or one inside a hidden folder of it, where sign-ins and keys live.
    pub fn of(dirs: &[PathBuf], home: &Home) -> Result<Folders, AgentError> {
        let home = home.path().canonicalize().unwrap_or_else(|_| home.path().to_owned());
        dirs.iter()
            .map(|dir| {
                let resolved = dir.canonicalize().map_err(|source| AgentError::Folder {
                    dir: dir.clone(),
                    source,
                })?;
                let hidden = resolved
                    .strip_prefix(&home)
                    .ok()
                    .and_then(|below| below.components().next());
                let hidden =
                    matches!(hidden, Some(Component::Normal(name)) if name.as_encoded_bytes().starts_with(b"."));
                match home.starts_with(&resolved) || hidden {
                    true => Err(AgentError::Private(resolved)),
                    false => Ok(resolved),
                }
            })
            .collect::<Result<_, _>>()
            .map(Folders)
    }
}

/// One job for the agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    text: String,
    model: Model,
    web: bool,
    folders: Folders,
}

/// What the agent answered, and what it spent.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The answer's text.
    pub text: String,
    /// The tokens it spent.
    pub spent: Spent,
}

/// What a job spent over every model's requests, a web search's included, at the list price claude counts with its
/// search fee.
#[derive(Clone, Debug, PartialEq)]
pub struct Spent {
    /// The model it ran on.
    pub model: Model,
    /// Its tokens, and their cost.
    pub tokens: Tokens,
    /// Its web searches.
    pub searches: u64,
}

impl Spent {
    /// The line that records it, for a job that ended at `at`.
    pub fn job(&self, at: Timestamp) -> JobSpend {
        JobSpend {
            at,
            model: self.model.id().to_owned(),
            tokens: self.tokens.clone(),
            searches: self.searches,
        }
    }
}

impl fmt::Display for Spent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Tokens {
            input,
            cache_write,
            cache_read,
            output,
            usd,
            ..
        } = self.tokens;
        write!(
            f,
            "{}: {input} input, {cache_write} cache write, {cache_read} cache read, {output} output tokens, {} web \
             searches, ${usd:.4} at list price",
            self.model, self.searches
        )
    }
}

/// Why a job has no answer.
#[derive(Debug, Error)]
pub enum AgentError {
    /// The job's text is empty.
    #[error("the job is empty")]
    Empty,
    /// A folder the job names does not resolve.
    #[error("the folder {}: {source}", dir.display())]
    Folder {
        /// The folder as named.
        dir: PathBuf,
        /// Why it does not resolve.
        source: io::Error,
    },
    /// A folder the job names is the home folder, holds it, or lies inside a hidden folder of it.
    #[error("the folder {} is the home folder, holds it, or lies inside its hidden folders, where sign-ins and keys live", .0.display())]
    Private(PathBuf),
    /// claude did not run to its end.
    #[error("claude: {0}")]
    Run(#[from] RunError),
    /// claude printed no result.
    #[error("claude exited {code:?} with no result: {said}")]
    Unanswered {
        /// Its exit code; none when a signal ended it.
        code: Option<i32>,
        /// What it wrote to standard error.
        said: String,
    },
    /// claude's result is an error.
    #[error("claude: {said}")]
    Failed {
        /// What it says.
        said: String,
        /// What the job spent until then.
        spent: Spent,
    },
}

impl AgentError {
    /// What the job spent before it failed; none where claude printed no result.
    pub fn spent(&self) -> Option<&Spent> {
        match self {
            AgentError::Failed { spent, .. } => Some(spent),
            AgentError::Empty
            | AgentError::Folder { .. }
            | AgentError::Private(_)
            | AgentError::Run(_)
            | AgentError::Unanswered { .. } => None,
        }
    }
}

/// What claude prints with `--output-format json`, the fields a job reads: `modelUsage` counts every model's
/// requests, a web search's included, where `usage` counts the main loop alone.
#[derive(Deserialize)]
struct Printed {
    is_error: bool,
    result: Option<String>,
    #[serde(rename = "modelUsage", default)]
    model_usage: BTreeMap<String, ModelUsage>,
    #[serde(default)]
    total_cost_usd: f64,
}

/// One model's requests over a job, as claude's result counts them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelUsage {
    input_tokens: u64,
    output_tokens: u64,
    cache_read_input_tokens: u64,
    cache_creation_input_tokens: u64,
    #[serde(default)]
    web_search_requests: u64,
}

impl Printed {
    /// What the job on `model` spent: every model's tokens and searches, at the cost claude counted.
    fn spent(&self, model: Model) -> Spent {
        let used = || self.model_usage.values();
        Spent {
            model,
            tokens: Tokens {
                usd: self.total_cost_usd,
                ..Tokens::counted(
                    used().map(|u| u.input_tokens).sum(),
                    used().map(|u| u.cache_creation_input_tokens).sum(),
                    used().map(|u| u.cache_read_input_tokens).sum(),
                    used().map(|u| u.output_tokens).sum(),
                )
            },
            searches: used().map(|u| u.web_search_requests).sum(),
        }
    }
}

impl Job {
    /// How long a job may run before it is ended.
    pub const WITHIN: Duration = Duration::from_secs(20 * 60);
    /// The agent's whole system prompt.
    pub const SYSTEM: &str = "You do one job for a member of an engineering company and answer it in one reply. \
Read and search before you answer, and never guess a fact you can read. Name each fact's source as file:line or URL. \
Answer in short plain sentences, with no preamble and no account of your steps. When the tools you have cannot \
answer the job, say what is missing.";

    /// The job `text` on `model`, given the web or `folders` to read; an empty text is refused.
    pub fn of(text: String, model: Model, web: bool, folders: Folders) -> Result<Job, AgentError> {
        if text.trim().is_empty() {
            return Err(AgentError::Empty);
        }
        Ok(Job {
            text,
            model,
            web,
            folders,
        })
    }

    /// The answer the agent printed, run by `runner` for the caller whose home is `home` and whose environment is
    /// `parent`.
    pub fn answer(&self, runner: &dyn CommandRunner, home: &Home, parent: &Env) -> Result<Answer, AgentError> {
        let done = runner.run(&self.command(home, parent))?;
        let Ok(printed) = serde_json::from_slice::<Printed>(&done.stdout) else {
            return Err(AgentError::Unanswered {
                code: done.code,
                said: String::from_utf8_lossy(&done.stderr).trim().to_owned(),
            });
        };
        let spent = printed.spent(self.model);
        match (printed.is_error, printed.result) {
            (false, Some(text)) => Ok(Answer { text, spent }),
            (_, result) => Err(AgentError::Failed {
                said: result.unwrap_or_else(|| "an error with no result".to_owned()),
                spent,
            }),
        }
    }

    fn command(&self, home: &Home, parent: &Env) -> Command<'static> {
        let command = Command::new(self.argv(home), Job::WITHIN)
            .env(Job::env(parent))
            .input(self.text.clone());
        match self.folders.0.first() {
            Some(dir) => command.cwd(dir),
            None => command,
        }
    }

    fn argv(&self, home: &Home) -> Vec<String> {
        let tools = match self.web {
            true => WEB.join(","),
            false => READ.join(","),
        };
        let claude = home.claude().display().to_string();
        let mut argv: Vec<String> = [
            claude.as_str(),
            "-p",
            "--model",
            self.model.id(),
            "--system-prompt",
            Job::SYSTEM,
            "--tools",
            &tools,
            "--setting-sources",
            "",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--no-session-persistence",
            "--output-format",
            "json",
        ]
        .map(str::to_owned)
        .to_vec();
        if self.web {
            argv.extend(["--allowedTools".to_owned(), tools]);
        }
        for dir in self.folders.0.iter().skip(1) {
            argv.extend(["--add-dir".to_owned(), dir.display().to_string()]);
        }
        argv
    }

    /// The agent's environment: [`KEPT`] of `parent`, the switches in [`BARE`], and no attachments.
    fn env(parent: &Env) -> Env {
        let mut vars: Env = Env(parent
            .0
            .iter()
            .filter(|(name, _)| KEPT.iter().any(|kept| OsStr::new(kept) == *name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect());
        vars.0.extend(BARE.map(|name| (name.into(), "1".into())));
        vars.attaching_nothing()
    }
}
