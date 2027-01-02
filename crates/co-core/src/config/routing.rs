//! routing.toml: triage, reviews by path and importance, and escalation.

use std::{
    collections::BTreeSet,
    fmt,
    num::NonZeroUsize,
};

use indexmap::{
    IndexMap,
    IndexSet,
};
use jiff::Timestamp;
use serde::Deserialize;

use crate::{
    at::At,
    company::OWNER_WORD,
    event::RouteName,
    globs::Globs,
    role::SECURITY_AUDITOR,
    scope::ScopeName,
    subject::Repo,
};

use super::{
    Build,
    ConfigError,
    Group,
    Positions,
    ROUTING,
    Switches,
};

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

/// Whether a rule that names the repo `rule`, or `*` for every repo, holds for `repo`.
fn holds_for(rule: &str, repo: &str) -> bool {
    rule == "*" || rule == repo
}

/// A rule giving the PRs that change some paths of a repo an importance.
#[derive(Clone, Debug, PartialEq)]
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
        holds_for(&self.repo, repo)
    }
}

/// A rule giving the PRs of a repo whose change is in a scope an importance.
#[derive(Clone, Debug)]
pub struct ScopeRule {
    /// The repo, or `*` for every repo.
    pub repo: String,
    /// The scope, as `scopes.toml` names it.
    pub scope: ScopeName,
    /// The importance.
    pub importance: String,
}

impl ScopeRule {
    /// Whether it is a rule of `repo`.
    pub fn covers(&self, repo: &str) -> bool {
        holds_for(&self.repo, repo)
    }
}

/// A rule naming the texts and settings of a repo: a change of them alone needs none of the reviews that every other
/// change needs.
#[derive(Clone, Debug, PartialEq)]
pub struct TextsRule {
    /// The repo, or `*` for every repo.
    pub repo: String,
    /// The paths.
    pub globs: Globs,
}

impl TextsRule {
    /// Whether the rule covers `path` of `repo`.
    fn matches(&self, repo: &str, path: &str) -> bool {
        holds_for(&self.repo, repo) && self.globs.holds(path)
    }
}

impl fmt::Display for TextsRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in {}", self.globs.globs.join(", "), self.repo)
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
    /// The review groups every PR needs, but for one of texts alone: [`Routing::always_for`] names those of a change.
    pub always: Vec<Group>,
    /// The texts and settings whose change alone needs none of them.
    pub texts: Vec<TextsRule>,
    /// Each importance's review groups.
    pub importance: IndexMap<String, Vec<Group>>,
    /// The path rules.
    pub paths: Vec<PathRule>,
    /// The scope rules.
    pub scopes: Vec<ScopeRule>,
    /// The review rounds before escalation.
    pub rounds: u32,
    /// Whom each role escalates to.
    pub next: IndexMap<String, String>,
    /// Whom each topic escalates to.
    pub topic: IndexMap<String, String>,
    /// Whether a write that opens rows of a plan, or splits them anew, needs the answer why no split is faster.
    pub asks_split: bool,
    /// Whether a new row of a plan needs the steps in which it is built, and one without them is offered to nobody.
    pub asks_steps: bool,
    /// Whether an order of the owner's needs a place for each sentence, and each row that builds it what will be otherwise,
    /// before the work.
    pub asks_word: bool,
    /// Whom `co` names the next piece of work as a turn ends.
    pub next_piece: ForWhom,
    /// Whom `co` names, as a turn ends, each task it runs with news the owner has not been told.
    pub news: ForWhom,
    /// From when a row that names a member is open to the others of its role; never where nothing says it.
    pub named_rows_free: Option<At>,
    /// From when `co` calls the reviewers of each open pull request, whenever it was linked; of none where nothing says it.
    pub reviewers_called: Option<At>,
    /// How many members hear of an open review or a free row before `co` waits for a take and asks the next ones.
    pub calls_at_once: NonZeroUsize,
    /// The points of work a member should come to with a take: it is asked why where it has more, or less while others fit.
    pub allowance: u8,
}

/// The repository of the designs, one folder for each row: `designs/T-0001-Menu/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Designs {
    /// The repository.
    pub repository: Repo,
}

impl Designs {
    /// What a path rule names whose repository holds them.
    const RULE: &str = "designs/**";
    /// The folder of all of them.
    const FOLDER: &str = "designs/";
    /// How the tag of a role that a design calls begins.
    const SEAT: &str = "design:";

    /// The file of the design named `name`.
    pub fn file(name: &str) -> String {
        format!("{}{name}/design.md", Designs::FOLDER)
    }

    /// The file beside it that lists the rows into which the design named `name` splits its own.
    pub fn rows(name: &str) -> String {
        format!("{}{name}/rows.md", Designs::FOLDER)
    }

    /// Whether `files` of a request in `repo` are designs and nothing else.
    pub fn hold(&self, repo: &Repo, files: &[String]) -> bool {
        let is_design = |file: &String| file.starts_with(Designs::FOLDER);
        self.repository == *repo && !files.is_empty() && files.iter().all(is_design)
    }

    /// The tag by which a design calls a member of `role` while it is a draft.
    pub fn seat(role: &str) -> String {
        format!("{}{role}", Designs::SEAT)
    }

    /// Whether `tag` is one of those.
    pub fn is_seat(tag: &str) -> bool {
        tag.starts_with(Designs::SEAT)
    }

    /// Whether `groups` are what such a `tag` calls: its own role and no other.
    pub fn calls_its_role(tag: &str, groups: &[Group]) -> bool {
        match groups {
            [group] => matches!(group.as_slice(), [role] if Designs::seat(role) == tag),
            _ => false,
        }
    }
}

impl Routing {
    /// Whether at `now` a row that names a member who has not begun it is open to the others of its role.
    pub fn frees_named_rows(&self, now: Timestamp) -> bool {
        self.named_rows_free
            .is_some_and(|from| Timestamp::from(from) <= now)
    }

    /// Whether `co` calls the reviewers of the open pull requests at `now`.
    pub fn calls_reviewers(&self, now: Timestamp) -> bool {
        self.reviewers_called
            .is_some_and(|from| Timestamp::from(from) <= now)
    }
}

/// The members that a rule is on for: a list of names and roles, or `all`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ForWhom {
    /// Those with one of these names or roles alone.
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

impl Switches for Routing {
    fn switches(&self) -> Positions {
        let Routing {
            asks_split,
            asks_steps,
            asks_word,
            next_piece,
            news,
            named_rows_free,
            reviewers_called,
            questions: _,
            always: _,
            texts: _,
            importance: _,
            paths: _,
            scopes: _,
            rounds: _,
            next: _,
            topic: _,
            calls_at_once: _,
            allowance: _,
        } = self;
        [
            ("asks_split", *asks_split),
            ("asks_steps", *asks_steps),
            ("asks_word", *asks_word),
            ("next_piece", next_piece.is_anybody()),
            ("news", news.is_anybody()),
            ("named_rows_free", named_rows_free.is_some()),
            ("reviewers_called", reviewers_called.is_some()),
        ]
        .map(|(key, is_on)| (key.to_owned(), is_on.into()))
        .into()
    }
}

impl ForWhom {
    /// Whether it names anybody.
    pub fn is_anybody(&self) -> bool {
        match self {
            ForWhom::Members(names) => !names.is_empty(),
            ForWhom::Every(Every::All) => true,
        }
    }

    /// Whether it is on for the member called `name`, whose role is `role`.
    pub fn serves(&self, name: &str, role: &str) -> bool {
        match self {
            ForWhom::Members(names) => names.iter().any(|one| one == name || one == role),
            ForWhom::Every(Every::All) => true,
        }
    }

    /// The names and roles that it lists; none where it is on for every member.
    pub fn listed(&self) -> &[String] {
        match self {
            ForWhom::Members(names) => names,
            ForWhom::Every(Every::All) => &[],
        }
    }
}

impl Routing {
    /// That of `build`.
    pub fn load(build: &Build) -> Result<Routing, ConfigError> {
        Routing::try_from(build.read::<RoutingFile>(ROUTING)?)
    }

    /// Where the designs of rows lie: the one repository whose path rule names their folder; none where no rule does.
    pub fn designs(&self) -> Option<Designs> {
        let rules = self.paths.iter();
        let named = rules
            .filter(|rule| rule.globs.globs.iter().any(|glob| glob == Designs::RULE));
        let mut repositories = named.filter_map(|rule| rule.repo.parse().ok());
        repositories.next().map(|repository| Designs { repository })
    }

    /// The route the questions answered yes in `yes` take.
    pub fn route(&self, yes: &BTreeSet<String>) -> Result<Route, ConfigError> {
        let keys = self.questions.iter().map(|question| &question.key);
        ConfigError::unless_known("triage question", yes, keys)?;
        let answers: IndexMap<String, bool> = self
            .questions
            .iter()
            .map(|q| (q.key.clone(), yes.contains(&q.key)))
            .collect();
        let hit: Vec<&Question> = self
            .questions
            .iter()
            .filter(|q| yes.contains(&q.key))
            .collect();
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

    /// The review groups that a PR of `repo` changing `files` needs whatever a path rule asks: none where each of them is
    /// a text or a setting. No file stands for a list that may be cut short, so that one needs them.
    pub(crate) fn always_for(&self, repo: &str, files: &[String]) -> &[Group] {
        let is_text =
            |file: &String| self.texts.iter().any(|rule| rule.matches(repo, file));
        match !files.is_empty() && files.iter().all(is_text) {
            true => &[],
            false => &self.always,
        }
    }

    /// The review groups a PR of `repo` changing `files` needs.
    pub fn review_groups(&self, repo: &str, files: &[String]) -> Vec<Group> {
        let groups: IndexSet<&Group> = self
            .always_for(repo, files)
            .iter()
            .chain(self.path_groups(repo, files))
            .collect();
        groups.into_iter().cloned().collect()
    }

    /// The review groups the path rules ask of a PR of `repo` changing `files`, in the table's order.
    pub(crate) fn path_groups(
        &self,
        repo: &str,
        files: &[String],
    ) -> impl Iterator<Item = &Group> {
        let rules = self
            .paths
            .iter()
            .filter(move |rule| files.iter().any(|f| rule.matches(repo, f)));
        rules.flat_map(|rule| self.importance.get(&rule.importance).into_iter().flatten())
    }

    /// Whether a path rule gives a PR of `repo` that changes `file` one of `importances`.
    pub fn gives(&self, repo: &str, file: &str, importances: &[String]) -> bool {
        let repo = repo.to_lowercase();
        self.paths.iter().any(|rule| {
            importances.contains(&rule.importance) && rule.matches(&repo, file)
        })
    }

    /// The path rules whose changes need a review by a security auditor.
    pub fn audited(&self) -> impl Iterator<Item = &PathRule> {
        self.paths.iter().filter(|rule| {
            let groups = self.importance.get(&rule.importance);
            let mut roles = groups.into_iter().flatten().flatten();
            roles.any(|role| role == SECURITY_AUDITOR)
        })
    }

    /// Whom `role` escalates to, or the topic's owner where a topic is named.
    pub fn escalate(
        &self,
        role: &str,
        topic: Option<&str>,
    ) -> Result<String, ConfigError> {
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
        Ok(self
            .next
            .get(role)
            .cloned()
            .unwrap_or_else(|| OWNER_WORD.to_owned()))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RoutingFile {
    /// Off where the file does not hold it.
    #[serde(default)]
    asks_split: bool,
    /// Off where the file does not hold it.
    #[serde(default)]
    asks_steps: bool,
    /// Off where the file does not hold it.
    #[serde(default)]
    asks_word: bool,
    /// For nobody where the file does not hold it.
    #[serde(default)]
    next_piece: ForWhom,
    /// For nobody where the file does not hold it.
    #[serde(default)]
    news: ForWhom,
    named_rows_free: Option<At>,
    reviewers_called: Option<At>,
    /// One where the file does not hold it.
    #[serde(default = "one")]
    calls_at_once: NonZeroUsize,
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
    texts: Vec<TextsRow>,
    #[serde(default)]
    path: Vec<PathRow>,
    #[serde(default)]
    scope: Vec<ScopeRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TextsRow {
    repo: String,
    globs: Vec<String>,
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
struct ScopeRow {
    scope: ScopeName,
    repo: String,
    importance: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Escalation {
    rounds: u32,
    next: IndexMap<String, String>,
    topic: IndexMap<String, String>,
}

/// How many members hear of one piece at a time where the file does not say.
fn one() -> NonZeroUsize {
    NonZeroUsize::MIN
}

/// What a member may hold where the file does not say.
fn five() -> u8 {
    5
}

impl TryFrom<RoutingFile> for Routing {
    type Error = ConfigError;

    fn try_from(raw: RoutingFile) -> Result<Routing, ConfigError> {
        let globs = |place: &str, globs| {
            Globs::new(globs).map_err(|source| ConfigError::Glob {
                place: place.to_owned(),
                source,
            })
        };
        let paths = raw.review.path.into_iter().map(|row| {
            Ok(PathRule {
                repo: row.repo.to_lowercase(),
                globs: globs("a review path", row.globs)?,
                importance: row.importance,
            })
        });
        let paths = paths.collect::<Result<_, ConfigError>>()?;
        let texts = raw.review.texts.into_iter().map(|row| {
            Ok(TextsRule {
                repo: row.repo.to_lowercase(),
                globs: globs("review.texts", row.globs)?,
            })
        });
        let texts = texts.collect::<Result<_, ConfigError>>()?;
        let scopes = raw.review.scope.into_iter().map(|row| ScopeRule {
            repo: row.repo.to_lowercase(),
            scope: row.scope,
            importance: row.importance,
        });
        Ok(Routing {
            questions: raw.triage.question,
            always: raw.review.always,
            texts,
            importance: raw.review.importance,
            paths,
            scopes: scopes.collect(),
            rounds: raw.escalation.rounds,
            next: raw.escalation.next,
            topic: raw.escalation.topic,
            asks_split: raw.asks_split,
            asks_steps: raw.asks_steps,
            asks_word: raw.asks_word,
            next_piece: raw.next_piece,
            news: raw.news,
            named_rows_free: raw.named_rows_free,
            reviewers_called: raw.reviewers_called,
            calls_at_once: raw.calls_at_once,
            allowance: raw.allowance,
        })
    }
}
