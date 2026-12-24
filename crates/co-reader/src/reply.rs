//! The answer to a question from outside the team: a session whose only tools are the look-ups over a [`Shelf`] writes
//! a text and names the lines that show it, and code checks both before the text may leave.

use std::collections::BTreeSet;
use std::io::{self, Write as _};
use std::time::Duration;

use co_core::{Approvals, Command, Leaving, Proof, RunError, SlackLevel, Stays};
use co_usage::Tokens;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::asks::Answerer;
use crate::session::{Heard, TOOLS, input, served};
use crate::sources::Shelf;

/// The session's system prompt, before the rules of whoever runs it, and its answer's schema.
const PROMPT: &str = include_str!("reply.md");
const SCHEMA: &str = include_str!("reply.json");
/// How long one answer may take.
const DEADLINE: Duration = Duration::from_secs(3 * 60);
/// The most characters of the question, and of each word before it, that the session is given.
const GIVEN: usize = 8_000;
/// The most words of the thread that the session is given, the newest.
const THREAD: usize = 20;

/// A question.
#[derive(Clone, Copy, Debug)]
pub struct Asking<'q> {
    /// The words of whoever asks.
    pub question: &'q str,
    /// What was said before in the same place, oldest first.
    pub thread: &'q [Earlier],
    /// What answers are drawn from.
    pub shelf: &'q Shelf,
    /// How much of it whoever asks may read.
    pub level: SlackLevel,
    /// What an answer keeps to besides, in the words of whoever runs the answerer.
    pub rules: &'q str,
    /// The most the answer may cost, in dollars at list price.
    pub dollars: f64,
    /// The command line that serves the look-ups; the file that holds the shelf follows it.
    pub server: &'q [String],
    /// The patterns of a credential, which no answer may hold.
    pub approvals: &'q Approvals,
}

/// Something said before the question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Earlier {
    /// Who said it, by a name the session may see.
    pub by: String,
    /// The words.
    pub text: String,
}

/// What comes back to whoever asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The answer, with one proof at least.
    Told(Leaving),
    /// No source shows the answer.
    Unknown,
    /// The question is one that nobody is answered here.
    Security,
}

/// A reply and its price.
#[derive(Clone, Debug, PartialEq)]
pub struct Replied {
    /// The reply.
    pub reply: Reply,
    /// What it cost.
    pub spent: Tokens,
}

/// Why a question has no reply. Its words quote nothing of the question or of the session's answer.
#[derive(Debug, Error)]
pub enum ReplyError {
    /// The shelf's file did not write.
    #[error("the answer's sources: {0}")]
    Shelf(#[from] io::Error),
    /// The question did not write, or the session's stream did not read.
    #[error("the answer's JSON does not read: {:?}", .0.classify())]
    Json(#[from] serde_json::Error),
    /// claude did not run to its end.
    #[error("the answerer: {0}")]
    Run(#[from] RunError),
    /// claude ended without an answer.
    #[error("the answerer gave no answer, exit code {code:?}")]
    Unanswered {
        /// Its exit code.
        code: Option<i32>,
        /// What it cost; none where claude never said.
        spent: Option<Tokens>,
    },
    /// The model had no look-ups.
    #[error("the answer's look-ups did not reach it")]
    Unserved {
        /// What it cost.
        spent: Tokens,
    },
    /// The answer names no line that shows it, or one that no look-up showed.
    #[error("the answer has no proof")]
    Unproved {
        /// What it cost.
        spent: Tokens,
    },
    /// The answer holds what has to stay.
    #[error("{why}")]
    Stays {
        /// Why.
        why: Stays,
        /// What it cost.
        spent: Tokens,
    },
}

impl ReplyError {
    /// What the session cost before it failed; none where claude never said.
    pub fn spent(&self) -> Option<&Tokens> {
        match self {
            ReplyError::Unserved { spent } | ReplyError::Unproved { spent } | ReplyError::Stays { spent, .. } => {
                Some(spent)
            }
            ReplyError::Unanswered { spent, .. } => spent.as_ref(),
            ReplyError::Shelf(_) | ReplyError::Json(_) | ReplyError::Run(_) => None,
        }
    }
}

/// What the session is given.
#[derive(Serialize)]
struct Given<'q> {
    question: String,
    thread: Vec<Earlier>,
    repositories: BTreeSet<&'q str>,
    pages: Vec<&'q str>,
}

/// The session's answer.
#[derive(Deserialize)]
struct Written {
    kind: Kind,
    text: String,
    proof: Vec<Shown>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Told,
    Unknown,
    Security,
}

/// A line of a look-up's answer.
#[derive(Deserialize)]
struct Shown {
    look: u32,
    line: usize,
}

fn cut(text: &str) -> String {
    text.chars().take(GIVEN).collect()
}

impl<'q> Asking<'q> {
    fn given<'s>(&'s self, shelf: &'s Shelf) -> Given<'s> {
        let newest = self.thread.len().saturating_sub(THREAD);
        let repositories: BTreeSet<&str> = shelf
            .files
            .iter()
            .map(|files| files.source.repository.as_str())
            .collect();
        Given {
            question: cut(self.question),
            thread: self.thread[newest..]
                .iter()
                .map(|said| Earlier {
                    by: said.by.clone(),
                    text: cut(&said.text),
                })
                .collect(),
            repositories,
            pages: shelf.pages.iter().map(|page| page.name.as_str()).collect(),
        }
    }

    /// `written` as a reply: `shelf` holds every line it names, a look-up showed it, and the text may leave.
    fn checked(
        &self,
        shelf: &Shelf,
        written: &Written,
        heard: &Heard<Written>,
        spent: Tokens,
    ) -> Result<Replied, ReplyError> {
        let reply = match written.kind {
            Kind::Unknown => Reply::Unknown,
            Kind::Security => Reply::Security,
            Kind::Told => {
                let place = |shown: &Shown| shelf.place(heard.answered.get(&shown.look)?, shown.line);
                let proofs: Option<Vec<Proof>> = written.proof.iter().map(place).collect();
                let Some(mut proofs) = proofs.filter(|proofs| !proofs.is_empty()) else {
                    return Err(ReplyError::Unproved { spent });
                };
                let mut seen = BTreeSet::new();
                proofs.retain(|proof| seen.insert(proof.clone()));
                let looked_up = heard.answered.values().map(String::as_str);
                match Leaving::of(&written.text, proofs, looked_up, self.approvals) {
                    Ok(leaving) => Reply::Told(leaving),
                    Err(why) => return Err(ReplyError::Stays { why, spent }),
                }
            }
        };
        Ok(Replied { reply, spent })
    }
}

impl Answerer {
    /// The reply to `asking`.
    pub fn reply(&self, asking: &Asking<'_>) -> Result<Replied, ReplyError> {
        let shelf = asking.shelf.open_to(asking.level);
        // The session's tool server reads the shelf from here; the file goes with `file`.
        let mut file = NamedTempFile::new_in(&self.home)?;
        serde_json::to_writer(&mut file, &shelf)?;
        file.flush()?;
        let mut server = asking.server.to_vec();
        server.push(file.path().display().to_string());
        let command = Command::new(self.replying(asking, &served(&server)?), DEADLINE)
            .env(self.key.session(&self.env, &self.home))
            .cwd(&self.home)
            .input(input(&asking.given(&shelf))?);
        let done = self.runner.run(&command)?;
        let heard = Heard::<Written>::of(&done.stdout)?;
        let Some(ending) = &heard.ending else {
            return Err(ReplyError::Unanswered {
                code: done.code,
                spent: None,
            });
        };
        let spent = ending.spent();
        tracing::info!(usd = spent.usd, looked = heard.answered.len(), "co answerer: replied");
        if !heard.served {
            return Err(ReplyError::Unserved { spent });
        }
        match &ending.structured_output {
            Some(written) => asking.checked(&shelf, written, &heard, spent),
            None => Err(ReplyError::Unanswered {
                code: done.code,
                spent: Some(spent),
            }),
        }
    }

    /// The command line of a reply, which every process of this user can read: it holds neither the question nor the
    /// key.
    fn replying(&self, asking: &Asking<'_>, servers: &str) -> Vec<String> {
        let program = self.program.display().to_string();
        let prompt = format!("{PROMPT}\n{}", asking.rules);
        let dollars = asking.dollars.to_string();
        [
            program.as_str(),
            "-p",
            "--bare",
            "--model",
            &self.model,
            "--system-prompt",
            prompt.trim_end(),
            "--tools",
            "",
            "--allowedTools",
            TOOLS,
            "--setting-sources",
            "",
            "--strict-mcp-config",
            "--mcp-config",
            servers,
            "--disable-slash-commands",
            "--no-session-persistence",
            "--max-budget-usd",
            &dollars,
            "--json-schema",
            SCHEMA.trim_end(),
            "--output-format",
            "stream-json",
            "--verbose",
        ]
        .map(str::to_owned)
        .to_vec()
    }
}
