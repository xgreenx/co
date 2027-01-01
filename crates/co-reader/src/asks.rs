//! What a message to the company wants: a session that has no tool, and sees the writer's words alone and whether they
//! stand in a task's thread, says whether they give a task or ask a question. Nobody else's words can turn one into the other.

use std::{
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    RunError,
    attached::FileKind,
};
use co_usage::{
    Headless,
    prices::{
        Most,
        Prices,
        PricesError,
        Unpriced,
    },
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::session::{
    Answered as _,
    Bounds,
    Payer,
    cut,
    input,
};

/// The session's whole system prompt, and its answer's schema.
const PROMPT: &str = include_str!("asks.md");
const SCHEMA: &str = include_str!("asks.json");
/// How long the sorting may take: its writer waits for a first word.
const DEADLINE: Duration = Duration::from_secs(60);
/// The most tokens the sorting may use.
const MOST: Most = Most {
    input: 100_000,
    output: 20_000,
};
/// What a message that is a task for certain begins with, in any case.
const TASK: &str = "task:";

/// What a message wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Something done.
    Task,
    /// Something told.
    Question,
    /// A task taken back.
    Cancel,
    /// It could be either, or is neither: its writer is asked.
    Unclear,
}

impl Ask {
    /// What `message` wants, where its first word says so and no session has to read it: one that begins with "Task:".
    pub fn plain(message: &str) -> Option<Ask> {
        let start = message.trim_start().get(..TASK.len())?;
        start.eq_ignore_ascii_case(TASK).then_some(Ask::Task)
    }
}

/// The session's answer.
#[derive(Deserialize)]
struct Sorted {
    kind: Ask,
}

/// A message to be sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written<'m> {
    /// The writer's own words.
    pub message: &'m str,
    /// Whether it stands in the thread of a task and its writer gives tasks. Then a wish about a text is about the task's,
    /// else about an answer.
    pub in_task: bool,
    /// What the files that came with it are, by the word of whoever stores them: nobody has opened them yet.
    pub files: &'m [FileKind],
}

/// The session's question.
#[derive(Serialize)]
struct Given {
    message: String,
    in_task: bool,
    files: Vec<String>,
}

/// Why a message was not sorted. It quotes nothing of the message or of the session's answer.
#[derive(Debug, Error)]
pub enum AskError {
    /// The question did not write.
    #[error("the message's question: {0}")]
    Json(#[from] serde_json::Error),
    /// The company's prices do not read.
    #[error("the message's reader: {0}")]
    Prices(#[from] PricesError),
    /// Its model has no price.
    #[error("the message's reader: {0}")]
    Unpriced(#[from] Unpriced),
    /// claude did not run to its end.
    #[error("the message's reader: {0}")]
    Run(#[from] RunError),
    /// claude ended without one of the kinds.
    #[error("the message's reader named no kind, exit code {0:?}")]
    Unanswered(Option<i32>),
}

/// Answers whoever writes to the company, each message in sessions of its own.
pub struct Answerer {
    /// What runs `claude`.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// The program to run, `Home::claude`.
    pub program: PathBuf,
    /// The model, by its id in a model call.
    pub model: String,
    /// Who pays.
    pub payer: Payer,
    /// The folder the sessions run in.
    pub folder: PathBuf,
    /// The caller's environment, of which a session keeps its PATH and its locale.
    pub env: Env,
}

impl Answerer {
    /// What the words of `written` want, where tokens cost `prices`. [`Ask::plain`] costs no session.
    pub fn sort(&self, written: Written<'_>, prices: &Prices) -> Result<Ask, AskError> {
        if let Some(ask) = Ask::plain(written.message) {
            return Ok(ask);
        }
        let given = Given {
            message: cut(written.message.trim()),
            in_task: written.in_task,
            files: written.files.iter().map(FileKind::to_string).collect(),
        };
        let command = Command::new(self.sorting(prices)?, DEADLINE)
            .env(self.payer.session(&self.env))
            .cwd(&self.folder)
            .input(input(&given)?);
        let answer = self.runner.run(&command)?.answer("sort a message");
        let Sorted { kind } = answer.map_err(AskError::Unanswered)?;
        Ok(kind)
    }

    /// The sorting's command line, which every process of this user can read: it holds neither the message nor the
    /// key.
    fn sorting(&self, prices: &Prices) -> Result<Vec<String>, Unpriced> {
        let dollars = prices.most(&self.model, MOST)?.map(|usd| usd.to_string());
        let bounds = Bounds {
            schema: SCHEMA,
            dollars: dollars.as_deref(),
            looks: None,
            blocks: false,
        };
        Ok(self.paid(PROMPT, &bounds))
    }

    /// The command line of a session, with the flags of its payer.
    pub(crate) fn paid(&self, prompt: &str, bounds: &Bounds<'_>) -> Vec<String> {
        let session = Headless {
            program: &self.program,
            model: &self.model,
            prompt: prompt.into(),
            tools: "",
        };
        session.argv(&[self.payer.flags(), &bounds.flags()].concat())
    }
}
