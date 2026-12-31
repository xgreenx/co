//! The answer to a question from outside the team: a session whose only tools are the look-ups over a [`Shelf`] writes
//! a text and names the lines that show it, and code checks both before the text may leave.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io::{
        self,
        Write as _,
    },
    time::Duration,
};

use crate::source::SlackLevel;
use co_core::{
    Approvals,
    Command,
    RunError,
};
use co_usage::Tokens;
use serde::{
    Deserialize,
    Serialize,
};
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::{
    asks::Answerer,
    files::{
        GivenFile,
        Listed,
    },
    leaving::{
        Leaving,
        Proof,
        Stays,
    },
    session::{
        Block,
        Bounds,
        Heard,
        cut,
        input,
        served,
    },
    sites::OwnSites,
    sources::Shelf,
};

/// The session's system prompt, before the rules of whoever runs it, and its answer's schema.
const PROMPT: &str = include_str!("reply.md");
const SCHEMA: &str = include_str!("reply.json");
/// The most words of the thread that the session is given, the newest.
const THREAD: usize = 20;

/// A question.
#[derive(Clone, Copy, Debug)]
pub struct Asking<'q> {
    /// The words of whoever asks.
    pub question: &'q str,
    /// What was said before in the same place, oldest first.
    pub thread: &'q [Earlier],
    /// The files that came with it and before it.
    pub files: &'q [GivenFile],
    /// What answers are drawn from.
    pub shelf: &'q Shelf,
    /// How much of it whoever asks may read.
    pub level: SlackLevel,
    /// What an answer keeps to besides, in the words of whoever runs the answerer.
    pub rules: &'q str,
    /// The most the answer may cost, in dollars at list price.
    pub dollars: f64,
    /// How long it may take.
    pub within: Duration,
    /// The command line that serves the look-ups; the file that holds the shelf follows it.
    pub server: &'q [String],
    /// The addresses of our own that an answer may name.
    pub sites: &'q OwnSites,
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
    /// The question asks for what stands in files that were not read, by their numbers: one at least.
    Unread(BTreeSet<u32>),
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
    /// The answer names nothing that shows it, or a line that no look-up showed, or a file that was not read.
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
    /// Whether the session answered and a check kept its answer back.
    pub fn is_held_back(&self) -> bool {
        matches!(self, ReplyError::Unproved { .. } | ReplyError::Stays { .. })
    }

    /// What the session cost; none where it never said.
    pub fn spent(&self) -> Option<&Tokens> {
        match self {
            ReplyError::Unserved { spent }
            | ReplyError::Unproved { spent }
            | ReplyError::Stays { spent, .. } => Some(spent),
            ReplyError::Unanswered { spent, .. } => spent.as_ref(),
            ReplyError::Shelf(_) | ReplyError::Json(_) | ReplyError::Run(_) => None,
        }
    }
}

/// What stands in place of the version of a repository that can't be read.
const OUT: &str = "can't be read now";

/// What the session is given.
#[derive(Serialize)]
struct Given<'q> {
    question: String,
    thread: Vec<Earlier>,
    files: Vec<Listed<'q>>,
    /// Each repository's version.
    repositories: BTreeMap<&'q str, String>,
    pages: Vec<&'q str>,
    sites: &'q OwnSites,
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
    Unread,
    Security,
}

/// What shows a statement.
#[derive(Deserialize)]
#[serde(untagged)]
enum Shown {
    /// A line of a look-up's answer.
    Line { look: u32, line: usize },
    /// A file, by its number.
    File { file: u32 },
}

impl<'q> Asking<'q> {
    fn given<'s>(&'s self, shelf: &'s Shelf) -> Given<'s> {
        let newest = self.thread.len().saturating_sub(THREAD);
        let room = GivenFile::room(self.files);
        let out = shelf
            .out
            .iter()
            .map(|(repo, _)| (repo.as_str(), OUT.to_owned()));
        let read = shelf
            .files
            .iter()
            .map(|files| (files.repository.as_str(), files.version.to_string()));
        Given {
            question: cut(self.question),
            thread: self.thread[newest..]
                .iter()
                .map(|said| Earlier {
                    by: said.by.clone(),
                    text: cut(&said.text),
                })
                .collect(),
            files: self.files.iter().map(|file| file.listed(room)).collect(),
            repositories: out.chain(read).collect(),
            pages: shelf.pages.iter().map(|page| page.name.as_str()).collect(),
            sites: self.sites,
        }
    }

    /// What the session reads: each file that is there, then the question.
    fn line(&self, shelf: &Shelf) -> Result<String, serde_json::Error> {
        let room = GivenFile::room(self.files);
        let files = self.files.iter().filter_map(|file| file.block(room));
        let mut blocks: Vec<Block<'_>> = files.collect::<Result<_, _>>()?;
        blocks.push(Block::text(input(&self.given(shelf))?));
        Block::line(&blocks)
    }

    /// Whether the session read the file `number`.
    fn has_read(&self, number: u32) -> bool {
        self.files
            .iter()
            .any(|file| file.number == number && file.bytes().is_some())
    }

    /// The reply to a question that needs the files `shown`; one without an answer where they are no files that were left out.
    fn unread(&self, shown: &[Shown]) -> Reply {
        let left = |shown: &Shown| match *shown {
            Shown::File { file } => {
                let mut given = self.files.iter();
                let is_left = given.any(|of| of.number == file && of.bytes().is_none());
                is_left.then_some(file)
            }
            Shown::Line { .. } => None,
        };
        let files: Option<BTreeSet<u32>> = shown.iter().map(left).collect();
        files
            .filter(|files| !files.is_empty())
            .map_or(Reply::Unknown, Reply::Unread)
    }

    /// `written` as a reply: `shelf` holds every line it names, a look-up showed it, each file it names was read, and the
    /// text may leave. No link stands for a file, and what a file alone names shows no name.
    fn checked(
        &self,
        shelf: &Shelf,
        written: &Written,
        heard: &Heard<Written>,
        spent: Tokens,
    ) -> Result<Replied, ReplyError> {
        let reply = match written.kind {
            Kind::Unknown => Reply::Unknown,
            Kind::Unread => self.unread(&written.proof),
            Kind::Security => Reply::Security,
            Kind::Told => {
                let place = |shown: &Shown| match *shown {
                    Shown::Line { look, line } => {
                        shelf.place(heard.answered.get(&look)?, line).map(Some)
                    }
                    Shown::File { file } => self.has_read(file).then_some(None),
                };
                let places: Option<Vec<Option<Proof>>> =
                    written.proof.iter().map(place).collect();
                let Some(places) = places.filter(|places| !places.is_empty()) else {
                    return Err(ReplyError::Unproved { spent });
                };
                let mut proofs: Vec<Proof> = places.into_iter().flatten().collect();
                let mut seen = BTreeSet::new();
                proofs.retain(|proof| seen.insert(proof.clone()));
                let looked_up = heard.answered.values().map(String::as_str);
                let files = shelf.files.iter();
                let sites = self.sites.beside(files.map(|of| of.repository.as_str()));
                match Leaving::of(
                    &written.text,
                    proofs,
                    looked_up,
                    &sites,
                    self.approvals,
                ) {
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
        let mut file = NamedTempFile::new_in(&self.folder)?;
        serde_json::to_writer(&mut file, &shelf)?;
        file.flush()?;
        let mut server = asking.server.to_vec();
        server.push(file.path().display().to_string());
        let command =
            Command::new(self.replying(asking, &served(&server)?), asking.within)
                .env(self.payer.session(&self.env))
                .cwd(&self.folder)
                .input(asking.line(&shelf)?);
        let done = self.runner.run(&command)?;
        let heard = Heard::<Written>::of(&done.stdout)?;
        let Some(ending) = &heard.ending else {
            return Err(ReplyError::Unanswered {
                code: done.code,
                spent: None,
            });
        };
        let spent = ending.spent();
        tracing::info!(
            usd = spent.usd,
            looked = heard.answered.len(),
            "co answerer: replied"
        );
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
        let prompt = format!("{PROMPT}\n{}", asking.rules);
        let bounds = Bounds {
            schema: SCHEMA,
            dollars: Some(&asking.dollars.to_string()),
            looks: Some(servers),
            blocks: true,
        };
        self.paid(prompt.trim_end(), &bounds)
    }
}
