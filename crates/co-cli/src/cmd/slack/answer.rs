//! What the manager's answer to a question from the chat may hold, and who will read it.

use std::{
    collections::BTreeSet,
    sync::LazyLock,
};

use co_core::{
    Approvals,
    ChatPerson,
    PullRequestRef,
    Repo,
    TaskId,
    pattern,
};
use co_reader::{
    Leaving,
    SlackLevel,
    SlackOpen,
    SlackRevision,
    SlackSource,
    Stays,
};
use co_slack::{
    SlackPlace,
    SlackSettings,
};
use co_store::roster::Directory;
use regex::Regex;
use sha2::{
    Digest as _,
    Sha256,
};

use super::questions::Question;

/// The number of a record of ours, but for a task's.
static RECORD: LazyLock<Regex> =
    pattern!(r"(?i)\b(?:[CGMNPQRSW]-[0-9]{4,}|D-[0-9]{3,})\b");
/// What may name a repository.
static REPOSITORY: LazyLock<Regex> = pattern!(r"[\w-]+/[\w.-]*[\w-]");
/// How many characters of a text's sum name it.
const SEEN: usize = 12;

/// The manager's answer to a question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamAnswer {
    /// Its words.
    pub words: String,
    /// The pull requests that prove them.
    pub requests: Vec<PullRequestRef>,
}

/// Why an answer stays here.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AnswerStays {
    /// It holds what no text may leave with.
    #[error(transparent)]
    Text(#[from] Stays),
    /// It names a record of ours.
    #[error("the text names {0}, a record of ours")]
    Record(String),
    /// It names a member.
    #[error("the text names {0}, a member")]
    Member(String),
    /// It names a repository that is no source of the answers there.
    #[error(
        "the text names {0}, which `build/slack.toml` does not list as a source there"
    )]
    Repository(Repo),
    /// It names a task that whoever reads it may not hear of.
    #[error(
        "the text names {0}: a released task alone may be named, in a direct message"
    )]
    Task(TaskId),
    /// It is proved by a request that whoever reads it may not hear of.
    #[error("{0} is of no source there that tells of its pull requests")]
    Proof(PullRequestRef),
}

/// What an answer to one place is judged by.
#[derive(Clone, Copy, Debug)]
pub struct Bounds<'b> {
    /// What the place may be told of.
    pub level: SlackLevel,
    /// The sources of each level.
    pub settings: &'b SlackSettings,
    /// The patterns of a credential.
    pub approvals: &'b Approvals,
    /// The members, whose names stay here.
    pub directory: &'b Directory,
    /// The tasks released for the chat.
    pub released: &'b BTreeSet<TaskId>,
}

impl Bounds<'_> {
    /// Whether a source `holds` in something that it opens to the place's level.
    fn lists(&self, holds: impl Fn(&SlackSource, &SlackOpen) -> bool) -> bool {
        self.settings.sources.iter().any(|source| {
            let mut open = source.open.iter();
            open.any(|open| open.level <= self.level && holds(source, open))
        })
    }

    /// Refuses `answer` where something in it has to stay.
    pub fn allow(&self, answer: &TeamAnswer) -> Result<(), AnswerStays> {
        let leaving = Leaving::of(&answer.words, Vec::new(), [], self.approvals)?;
        let text = &leaving.text();
        if let Some(record) = RECORD.find(text) {
            return Err(AnswerStays::Record(record.as_str().to_owned()));
        }
        let may_name =
            |id: &TaskId| self.level == SlackLevel::Work && self.released.contains(id);
        // Whoever reads `t-0007` knows which task is meant.
        if let Some(id) =
            TaskId::named_in(&text.to_ascii_uppercase()).find(|id| !may_name(id))
        {
            return Err(AnswerStays::Task(id));
        }
        // A role such as `manager` is a word of everybody's.
        let mut names = self.directory.names.values();
        if let Some(name) = names.find(|name| {
            !self.directory.roles.contains_key(*name) && stands_in(name, text)
        }) {
            return Err(AnswerStays::Member(name.clone()));
        }
        let named = REPOSITORY.find_iter(text);
        let mut ours = named
            .filter_map(|name| name.as_str().parse::<Repo>().ok())
            .filter(Repo::ours);
        if let Some(repo) =
            ours.find(|repo| !self.lists(|source, _| source.repository == *repo))
        {
            return Err(AnswerStays::Repository(repo));
        }
        let told = |request: &PullRequestRef| {
            // A merged request of a source that is read as it is live may not be live.
            self.lists(|source, open| {
                open.requests
                    && source.at == SlackRevision::Main
                    && source.repository.as_str() == request.repo.as_str()
            })
        };
        match answer.requests.iter().find(|request| !told(request)) {
            Some(request) => Err(AnswerStays::Proof(request.clone())),
            None => Ok(()),
        }
    }
}

/// Whether `name` stands in `text` as a word of its own, whatever its case.
fn stands_in(name: &str, text: &str) -> bool {
    let (name, text) = (name.to_lowercase(), text.to_lowercase());
    let part = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    !name.is_empty()
        && text.match_indices(&name).any(|(at, _)| {
            !text[..at].ends_with(part) && !text[at + name.len()..].starts_with(part)
        })
}

impl Question {
    /// Who reads an answer to it, as `settings` name them.
    pub fn readers(&self, settings: &SlackSettings) -> String {
        match &self.by.place {
            SlackPlace::Channel(channel) => {
                format!("everybody in the channel {channel}, and whoever joins it later")
            }
            SlackPlace::Direct => {
                let ChatPerson::Slack { person } = &self.by.person;
                let name = settings
                    .name(person)
                    .map_or_else(|| person.to_string(), str::to_owned);
                format!("{name} alone, in a direct message")
            }
        }
    }

    /// The letters that name `answer` to it: another text or proof, or the answer to another question, has others.
    pub fn letters(&self, answer: &TeamAnswer) -> String {
        let mut sum = Sha256::new();
        sum.update(self.id.to_string());
        for part in answer
            .requests
            .iter()
            .map(ToString::to_string)
            .chain([answer.words.clone()])
        {
            sum.update([0]);
            sum.update(part);
        }
        let mut seen = hex::encode(sum.finalize());
        seen.truncate(SEEN);
        seen
    }
}
