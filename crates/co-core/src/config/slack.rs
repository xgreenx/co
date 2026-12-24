//! `slack.toml`: who may ask and who may give tasks through the company's application in Slack, what an answer may
//! draw on, and what answering may cost.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use jiff::fmt::serde::unsigned_duration;
use serde::{Deserialize, Serialize};
use toml::de::Error as TomlError;

use crate::subject::Repo;
use crate::text::OneLine as _;

mod id;

pub use id::{SlackChannel, SlackConversation, SlackIdError, SlackLink, SlackPerson, SlackTime, SlackWorkspace};

/// What somebody may do, each with what stands before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Right {
    /// Nothing.
    None,
    /// Ask questions.
    Read,
    /// Give tasks too.
    Write,
}

/// What somebody may do where they write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlackGrant {
    /// What the answers to their questions may draw on.
    pub level: SlackLevel,
    /// Whether they give tasks there.
    pub tasks: bool,
}

/// What somebody gets where they write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlackRight {
    /// Silence: they may nothing, or the place is not the company's.
    Nothing,
    /// The word to ask in a channel: they may ask, but not in a direct message.
    InChannel,
    /// An answer.
    May(SlackGrant),
}

/// What everybody of a kind may do. It names no `write`: who gives tasks is named one by one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Unnamed {
    None,
    Read,
}

impl From<Unnamed> for Right {
    fn from(unnamed: Unnamed) -> Right {
        match unnamed {
            Unnamed::None => Right::None,
            Unnamed::Read => Right::Read,
        }
    }
}

/// How Slack lists somebody.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackStanding {
    /// A full member of their workspace.
    Member,
    /// A guest, a bot, somebody of another company, or whoever cannot be read.
    Outside,
}

/// Where a message stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackPlace {
    /// A channel, or a message to several people at once.
    Channel(SlackChannel),
    /// A message to the application alone.
    Direct,
}

/// The settings, read from their text: whoever has only a folder first takes the text of a merged commit.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "SlackFile")]
pub struct SlackSettings {
    default: Defaults,
    workspaces: BTreeSet<SlackWorkspace>,
    /// Each named person's right, their own line before their group's.
    people: BTreeMap<SlackPerson, Named>,
    /// The most anybody may do in each channel that has a line of its own.
    channels: BTreeMap<SlackChannel, Right>,
    /// What an answer may draw on.
    pub sources: Vec<SlackSource>,
    /// What answering may cost.
    pub limits: SlackLimits,
    /// Who answers.
    pub answers: SlackAnswers,
}

/// What a line says of a person.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Named {
    may: Right,
    name: Option<String>,
}

/// What nobody's name decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Defaults {
    company: Unnamed,
    outside: Unnamed,
    /// The most a channel without a line of its own allows.
    channels: Right,
}

/// Files of one repository that an answer may draw on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlackSource {
    /// The repository.
    pub repository: Repo,
    /// The files and folders, `.` for all of it.
    pub paths: Vec<PathBuf>,
    /// The version that is read.
    pub at: SlackRevision,
    /// Whose questions it answers.
    pub level: SlackLevel,
    /// Whether the repository's pull requests may be told of too.
    #[serde(default)]
    pub requests: bool,
}

impl SlackSource {
    /// Whether `path` is one of its files.
    pub fn holds(&self, path: &Path) -> bool {
        inside(path)
            && self
                .paths
                .iter()
                .any(|open| path.starts_with(open.strip_prefix(".").unwrap_or(open)))
    }
}

/// Whether `path` names something in the repository, and no way out of it.
fn inside(path: &Path) -> bool {
    path.components().next().is_some()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

/// The version of a repository that is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackRevision {
    /// Its main branch.
    Main,
    /// What its users have now.
    Live,
}

/// Whose questions a source answers, each with what stands before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackLevel {
    /// Everybody's in a channel of the company.
    Company,
    /// A direct message of somebody who gives tasks.
    Work,
}

/// What answering may cost.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlackLimits {
    /// The most questions of one person in an hour.
    pub person_an_hour: NonZeroU32,
    /// The most questions in a day.
    pub day: NonZeroU32,
    /// How many of a day's only those who give tasks may ask.
    pub kept_for_writers: u32,
    /// The most tasks in a day.
    pub tasks_a_day: NonZeroU32,
    /// The most characters of a task.
    pub task_characters: NonZeroUsize,
    /// How many are answered at once.
    pub at_once: NonZeroUsize,
    /// The most one answer may cost, in dollars at list price.
    pub dollars_an_answer: f64,
    /// How long one answer may take.
    #[serde(deserialize_with = "unsigned_duration::required::deserialize")]
    pub answer_within: Duration,
}

/// Who answers.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlackAnswers {
    /// The model, by its id in a model call.
    pub model: String,
}

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlackFile {
    default: Defaults,
    workspace: Vec<Workspace>,
    #[serde(default)]
    group: Vec<Group>,
    #[serde(default)]
    person: Vec<Person>,
    #[serde(default)]
    channel: Vec<Channel>,
    #[serde(default)]
    source: Vec<SlackSource>,
    limits: SlackLimits,
    answers: SlackAnswers,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Workspace {
    id: SlackWorkspace,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    name: String,
    may: Right,
    people: Vec<Listed>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    id: SlackPerson,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Person {
    id: SlackPerson,
    /// A person of a group has it there.
    name: Option<String>,
    may: Right,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Channel {
    id: SlackChannel,
    may: Right,
}

/// What the settings say that nobody can go by.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
enum Unusable {
    #[error("{0} is of no [[workspace]] listed")]
    Workspace(String),
    #[error("{person} stands in the group {group:?} and in one before it")]
    Groups { person: SlackPerson, group: String },
    #[error("{0} has two lines")]
    Twice(String),
    #[error("{0} may write and has no name")]
    Unnamed(SlackPerson),
    #[error("{name:?} of {person} is no name on one line")]
    Name { person: SlackPerson, name: String },
    #[error("the source {0} opens no path; write \".\" for all of it")]
    Closed(Repo),
    #[error("{path:?} of the source {repository} is no path in it")]
    Path { repository: Repo, path: PathBuf },
    #[error("limits: kept_for_writers is more than day")]
    Kept,
    #[error("limits: dollars_an_answer is no price")]
    Price,
    #[error("limits: answer_within is no time")]
    Time,
    #[error("answers: model is empty")]
    Model,
}

impl TryFrom<SlackFile> for SlackSettings {
    type Error = Unusable;

    fn try_from(file: SlackFile) -> Result<SlackSettings, Unusable> {
        let workspaces: BTreeSet<SlackWorkspace> = file.workspace.into_iter().map(|line| line.id).collect();
        let listed = |id: String, workspace: &SlackWorkspace| match workspaces.contains(workspace) {
            true => Ok(()),
            false => Err(Unusable::Workspace(id)),
        };
        let mut people = BTreeMap::new();
        for group in file.group {
            for Listed { id, name } in group.people {
                listed(id.to_string(), id.workspace())?;
                let named = Named {
                    may: group.may,
                    name: Some(name),
                };
                if people.insert(id.clone(), named).is_some() {
                    return Err(Unusable::Groups {
                        person: id,
                        group: group.name,
                    });
                }
            }
        }
        let mut own = BTreeSet::new();
        for Person { id, name, may } in file.person {
            listed(id.to_string(), id.workspace())?;
            if !own.insert(id.clone()) {
                return Err(Unusable::Twice(id.to_string()));
            }
            let name = name.or_else(|| people.get(&id).and_then(|named: &Named| named.name.clone()));
            people.insert(id, Named { may, name });
        }
        for (person, named) in &people {
            match &named.name {
                Some(name) if name.trim().is_empty() || !name.is_one_line() => {
                    return Err(Unusable::Name {
                        person: person.clone(),
                        name: name.clone(),
                    });
                }
                None if named.may == Right::Write => return Err(Unusable::Unnamed(person.clone())),
                _ => {}
            }
        }
        let mut channels = BTreeMap::new();
        for Channel { id, may } in file.channel {
            listed(id.to_string(), id.workspace())?;
            if channels.insert(id.clone(), may).is_some() {
                return Err(Unusable::Twice(id.to_string()));
            }
        }
        for source in &file.source {
            if source.paths.is_empty() {
                return Err(Unusable::Closed(source.repository.clone()));
            }
            if let Some(path) = source.paths.iter().find(|path| !inside(path)) {
                return Err(Unusable::Path {
                    repository: source.repository.clone(),
                    path: path.clone(),
                });
            }
        }
        let limits = file.limits;
        if limits.kept_for_writers > limits.day.get() {
            return Err(Unusable::Kept);
        }
        if !(limits.dollars_an_answer.is_finite() && limits.dollars_an_answer > 0.0) {
            return Err(Unusable::Price);
        }
        if limits.answer_within.is_zero() {
            return Err(Unusable::Time);
        }
        if file.answers.model.trim().is_empty() {
            return Err(Unusable::Model);
        }
        Ok(SlackSettings {
            default: file.default,
            workspaces,
            people,
            channels,
            sources: file.source,
            limits,
            answers: file.answers,
        })
    }
}

impl FromStr for SlackSettings {
    type Err = TomlError;

    fn from_str(text: &str) -> Result<SlackSettings, TomlError> {
        toml::from_str(text)
    }
}

impl SlackSettings {
    /// The workspaces it is for.
    pub fn workspaces(&self) -> impl Iterator<Item = &SlackWorkspace> {
        self.workspaces.iter()
    }

    /// What `person` gets in `place`: their own line, else their group's, else the default. A channel only lowers it,
    /// one without a line to what the default says of channels, and one of a workspace that is not listed gives
    /// nothing. Nothing lifts an outsider above what outsiders may, and a direct message is for those who give tasks.
    pub fn grant(&self, person: &SlackPerson, standing: SlackStanding, place: &SlackPlace) -> SlackRight {
        let member = standing == SlackStanding::Member && self.workspaces.contains(person.workspace());
        let default = Right::from(match member {
            true => self.default.company,
            false => self.default.outside,
        });
        let named = self.people.get(person).map_or(default, |named| named.may);
        let right = match member {
            true => named,
            false => named.min(default),
        };
        let (right, level) = match place {
            SlackPlace::Channel(channel) if !self.workspaces.contains(channel.workspace()) => {
                return SlackRight::Nothing;
            }
            SlackPlace::Channel(channel) => {
                let most = self.channels.get(channel).copied().unwrap_or(self.default.channels);
                (right.min(most), SlackLevel::Company)
            }
            SlackPlace::Direct if right == Right::Write => (right, SlackLevel::Work),
            SlackPlace::Direct if right == Right::Read => return SlackRight::InChannel,
            SlackPlace::Direct => return SlackRight::Nothing,
        };
        match right {
            Right::None => SlackRight::Nothing,
            Right::Read | Right::Write => SlackRight::May(SlackGrant {
                level,
                tasks: right == Right::Write,
            }),
        }
    }

    /// The name `person` goes by for the company, which is never the one they give themselves in Slack.
    pub fn name(&self, person: &SlackPerson) -> Option<&str> {
        self.people.get(person)?.name.as_deref()
    }
}
