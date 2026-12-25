//! routing.toml: triage, reviews by path and importance, and escalation.

use std::collections::BTreeSet;
use std::fmt;
use std::num::NonZeroU8;

use indexmap::{IndexMap, IndexSet};
use jiff::Timestamp;
use serde::Deserialize;
use thiserror::Error;

use crate::at::At;
use crate::company::OWNER_WORD;
use crate::event::RouteName;
use crate::globs::Globs;

use super::{ConfigError, Group};

/// A triage question.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// Its key.
    pub key: String,
    /// What it asks.
    pub ask: String,
    /// Whether a yes sends the task to discovery.
    #[serde(default)]
    pub discovery: bool,
    /// The role whose agreement a yes needs.
    #[serde(default)]
    pub agree: Option<String>,
}

/// A task's route from its triage answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    /// Its name.
    pub name: RouteName,
    /// Each question's answer, in the table's order.
    pub answers: IndexMap<String, bool>,
    /// The roles whose agreement it needs.
    pub agree: Vec<String>,
}

/// A rule giving the PRs that change some paths of a repo an importance.
#[derive(Clone, Debug)]
pub struct PathRule {
    /// The repo, or `*` for every repo.
    pub repo: String,
    /// The paths.
    pub globs: Globs,
    /// The importance.
    pub importance: String,
}

impl PathRule {
    /// Whether the rule covers `path` of `repo`.
    pub fn matches(&self, repo: &str, path: &str) -> bool {
        self.covers(repo) && self.globs.holds(path)
    }

    /// Whether it is a rule of `repo`.
    pub(crate) fn covers(&self, repo: &str) -> bool {
        self.repo == "*" || self.repo == repo
    }
}

impl fmt::Display for PathRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in {}", self.importance, self.repo)
    }
}

/// routing.toml: triage, reviews by path and importance, and escalation.
#[derive(Clone, Debug)]
pub struct Routing {
    /// The triage questions.
    pub questions: Vec<Question>,
    /// The review groups every PR needs.
    pub always: Vec<Group>,
    /// Each importance's review groups.
    pub importance: IndexMap<String, Vec<Group>>,
    /// The path rules.
    pub paths: Vec<PathRule>,
    /// The review rounds before escalation.
    pub rounds: u32,
    /// Whom each role escalates to.
    pub next: IndexMap<String, String>,
    /// Whom each topic escalates to.
    pub topic: IndexMap<String, String>,
    /// Whether a write that opens rows of a plan, or splits them anew, needs the answer why no split is faster.
    pub asks_split: bool,
    /// Whom `co` names the next piece of work as a turn ends.
    pub next_piece: ForWhom,
    /// Whom `co` names, as a turn ends, each task it runs with news the owner has not been told.
    pub news: ForWhom,
    /// Whose session begins an empty conversation once a row of its own has ended.
    pub fresh_start: ForWhom,
    /// Which of them begin one after a number of reviews too; none do where nothing says it.
    pub fresh_reviews: Option<FreshReviews>,
    /// From when a row that names a member is open to the others of its role; never where nothing says it.
    pub named_rows_free: Option<At>,
    /// `co` calls the reviewers of each pull request linked from then on; of none where nothing says it.
    pub reviewers_called: Option<At>,
    /// The points of work a member should come to with a take: it is asked why where it has more, or less while others fit.
    pub allowance: u8,
}

impl Routing {
    /// Whether at `now` a row that names a member who has not begun it is open to the others of its role.
    pub fn frees_named_rows(&self, now: Timestamp) -> bool {
        self.named_rows_free.is_some_and(|from| Timestamp::from(from) <= now)
    }

    /// Whether `co` calls the reviewers of a pull request linked at `linked`.
    pub fn calls_reviewers(&self, linked: At) -> bool {
        self.reviewers_called.is_some_and(|from| from <= linked)
    }
}

/// After how many requests of others that a member judged its conversation ends.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "FreshReviewsRow")]
pub struct FreshReviews {
    /// Whose.
    pub members: ForWhom,
    /// The number, between two reviews.
    pub after: NonZeroU8,
    /// The number past which a review still under way holds nothing back; no less than the other.
    pub latest: NonZeroU8,
}

/// [`FreshReviews`] as the table writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FreshReviewsRow {
    #[serde(rename = "for")]
    members: ForWhom,
    after: NonZeroU8,
    latest: NonZeroU8,
}

/// Numbers of reviews of which the latest comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("fresh_reviews: `latest` is {latest}, less than `after`, {after}")]
pub struct FreshReviewsError {
    after: NonZeroU8,
    latest: NonZeroU8,
}

impl TryFrom<FreshReviewsRow> for FreshReviews {
    type Error = FreshReviewsError;

    fn try_from(row: FreshReviewsRow) -> Result<FreshReviews, FreshReviewsError> {
        let FreshReviewsRow { members, after, latest } = row;
        match latest < after {
            true => Err(FreshReviewsError { after, latest }),
            false => Ok(FreshReviews { members, after, latest }),
        }
    }
}

/// The members that a rule is on for: a list of names or `all`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ForWhom {
    /// These alone.
    Members(Vec<String>),
    /// Every member.
    Every(Every),
}

/// The word for every member.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    /// `all`.
    All,
}

impl Default for ForWhom {
    fn default() -> ForWhom {
        ForWhom::Members(Vec::new())
    }
}

impl ForWhom {
    /// Whether it is on for the member called `name`.
    pub fn serves(&self, name: &str) -> bool {
        match self {
            ForWhom::Members(names) => names.iter().any(|one| one == name),
            ForWhom::Every(Every::All) => true,
        }
    }
}

impl Routing {
    /// The route the questions answered yes in `yes` take.
    pub fn route(&self, yes: &BTreeSet<String>) -> Result<Route, ConfigError> {
        let keys: Vec<&str> = self.questions.iter().map(|q| q.key.as_str()).collect();
        let unknown: Vec<&String> = yes.iter().filter(|y| !keys.contains(&y.as_str())).collect();
        if !unknown.is_empty() {
            return Err(ConfigError::Unknown {
                what: "triage question",
                named: unknown.into_iter().cloned().collect(),
                known: keys.into_iter().map(str::to_owned).collect(),
            });
        }
        let answers: IndexMap<String, bool> = self
            .questions
            .iter()
            .map(|q| (q.key.clone(), yes.contains(&q.key)))
            .collect();
        let hit: Vec<&Question> = self.questions.iter().filter(|q| yes.contains(&q.key)).collect();
        let agree: IndexSet<&String> = hit
            .iter()
            .filter_map(|q| q.agree.as_ref())
            .filter(|a| !a.is_empty())
            .collect();
        let name = if hit.iter().any(|q| q.discovery) {
            RouteName::Discovery
        } else {
            RouteName::Direct
        };
        Ok(Route {
            name,
            answers,
            agree: agree.into_iter().cloned().collect(),
        })
    }

    /// Whether a review group of any PR holds `role`.
    pub fn reviews(&self, role: &str) -> bool {
        let groups = self.always.iter().chain(self.importance.values().flatten());
        groups.flatten().any(|reviewer| reviewer == role)
    }

    /// The review groups a PR of `repo` changing `files` needs.
    pub fn review_groups(&self, repo: &str, files: &[String]) -> Vec<Group> {
        let groups: IndexSet<&Group> = self.always.iter().chain(self.path_groups(repo, files)).collect();
        groups.into_iter().cloned().collect()
    }

    /// The review groups the path rules ask of a PR of `repo` changing `files`, in the table's order.
    pub(crate) fn path_groups(&self, repo: &str, files: &[String]) -> impl Iterator<Item = &Group> {
        let rules = self
            .paths
            .iter()
            .filter(move |rule| files.iter().any(|f| rule.matches(repo, f)));
        rules.flat_map(|rule| self.importance.get(&rule.importance).into_iter().flatten())
    }

    /// Whom `role` escalates to, or the topic's owner where a topic is named.
    pub fn escalate(&self, role: &str, topic: Option<&str>) -> Result<String, ConfigError> {
        if let Some(topic) = topic {
            return self.topic.get(topic).cloned().ok_or_else(|| {
                let mut topics: Vec<String> = self.topic.keys().cloned().collect();
                topics.sort();
                ConfigError::Unknown {
                    what: "escalation topic",
                    named: vec![topic.to_owned()],
                    known: topics,
                }
            });
        }
        Ok(self.next.get(role).cloned().unwrap_or_else(|| OWNER_WORD.to_owned()))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RoutingFile {
    /// Off where the file does not hold it.
    #[serde(default)]
    asks_split: bool,
    /// For nobody where the file does not hold it.
    #[serde(default)]
    next_piece: ForWhom,
    /// For nobody where the file does not hold it.
    #[serde(default)]
    news: ForWhom,
    /// For nobody where the file does not hold it.
    #[serde(default)]
    fresh_start: ForWhom,
    fresh_reviews: Option<FreshReviews>,
    named_rows_free: Option<At>,
    reviewers_called: Option<At>,
    #[serde(default = "five")]
    allowance: u8,
    triage: Triage,
    review: Review,
    escalation: Escalation,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Triage {
    question: Vec<Question>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    always: Vec<Group>,
    importance: IndexMap<String, Vec<Group>>,
    #[serde(default)]
    path: Vec<PathRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathRow {
    repo: String,
    globs: Vec<String>,
    importance: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Escalation {
    rounds: u32,
    next: IndexMap<String, String>,
    topic: IndexMap<String, String>,
}

/// What a member may hold where the file does not say.
fn five() -> u8 {
    5
}

impl TryFrom<RoutingFile> for Routing {
    type Error = ConfigError;

    fn try_from(raw: RoutingFile) -> Result<Routing, ConfigError> {
        let paths = raw
            .review
            .path
            .into_iter()
            .map(|p| {
                let globs = Globs::new(p.globs).map_err(|source| ConfigError::Glob {
                    place: "a review path".to_owned(),
                    source,
                })?;
                Ok(PathRule {
                    repo: p.repo.to_lowercase(),
                    globs,
                    importance: p.importance,
                })
            })
            .collect::<Result<_, ConfigError>>()?;
        Ok(Routing {
            questions: raw.triage.question,
            always: raw.review.always,
            importance: raw.review.importance,
            paths,
            rounds: raw.escalation.rounds,
            next: raw.escalation.next,
            topic: raw.escalation.topic,
            asks_split: raw.asks_split,
            next_piece: raw.next_piece,
            news: raw.news,
            fresh_start: raw.fresh_start,
            fresh_reviews: raw.fresh_reviews,
            named_rows_free: raw.named_rows_free,
            reviewers_called: raw.reviewers_called,
            allowance: raw.allowance,
        })
    }
}
