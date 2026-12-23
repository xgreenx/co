//! The build files: the routing table and the approvals table, checked against each other at load, the review seats,
//! and the texts a launcher keeps as it read them at its start.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use toml::de::Error as TomlError;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::company::OWNER_WORD;
use crate::git_dir::GitDir;
use crate::process::{Command, CommandRunner, Env, RunError};
use crate::realpath::Realpath;
use crate::refusal::Refusal;
use crate::role::MANAGER;
use crate::subject::Repo;

mod approvals;
mod guides;
mod limits;
mod merge;
mod notes;
mod projects;
mod routing;

use approvals::ApprovalsFile;
pub use approvals::{Approvals, Gate, GateName};
pub use guides::Guide;
use guides::RecallFile;
pub use limits::{Limit, Never, PassedOver, StaffLimits, Work};
pub use merge::{Account, AskedMethod, MergeTable, MergedBy};
use merge::{MergeFieldsFile, MergeFile};
pub use notes::ClosedTasks;
use notes::NotesFile;
pub use projects::{ProjectName, ProjectNameError, Projects};
use routing::RoutingFile;
pub use routing::{PathRule, Question, Route, Routing};

/// One group of roles: an approval from any of them satisfies it.
pub type Group = Vec<String>;

/// The files a harness launcher reads, from the build folder; the watcher's own are left live.
const LAUNCHER_FILES: [&str; 7] = [
    "app.toml",
    APPROVALS,
    "harness.toml",
    REVIEWS,
    "roles.toml",
    "routing.toml",
    ORG,
];
/// The review seats and the standing review task.
const REVIEWS: &str = "reviews.toml";
/// The task whose plan takes the notes a program could replace, and the tasks whose texts stay with their members.
const NOTES: &str = "notes.toml";
/// The repositories that make each project.
const PROJECTS: &str = "projects.toml";
/// What the members never take.
const LIMITS: &str = "limits.toml";
/// The company's own texts that `co recall` searches.
const RECALL: &str = "recall.toml";
/// The roles and gates.
const APPROVALS: &str = "approvals.toml";
/// The issues somebody is told of.
const ISSUES: &str = "issues.toml";
/// The positions roles.toml's roles take, read with it, so the two never pair across a merge.
const ORG: &str = "../docs/org.md";
/// How long git has to name the main checkout.
const GIT_DEADLINE: Duration = Duration::from_secs(60);

/// A build file that is missing, unreadable, or says something the company cannot run on.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// A file that cannot be read.
    #[error("{name} is unreadable: {source}")]
    Read {
        /// The file.
        name: String,
        /// Why.
        source: io::Error,
    },
    /// A file that does not parse.
    #[error("{name} does not parse: {source}")]
    Toml {
        /// The file.
        name: String,
        /// Why.
        source: Box<TomlError>,
    },
    /// Names no table of the files holds.
    #[error("no {what} {}; known: {}", quoted(.named), quoted(.known))]
    Unknown {
        /// What they would name.
        what: &'static str,
        /// The names.
        named: Vec<String>,
        /// The names there are.
        known: Vec<String>,
    },
    /// A setting that holds nothing where the company needs a value.
    #[error("{place} is empty")]
    Empty {
        /// The file and the setting.
        place: String,
    },
    /// A regular expression that does not compile.
    #[error("{place}: {source}")]
    Pattern {
        /// The file and the setting.
        place: String,
        /// Why.
        source: regex::Error,
    },
    /// A path glob that does not compile.
    #[error("{place}: {source}")]
    Glob {
        /// The file and the setting.
        place: String,
        /// Why.
        source: globset::Error,
    },
    /// A list of roles a file holds twice.
    #[error("{file} holds both `roles` and `{former}`, its former key: keep `roles`")]
    Twice {
        /// The file.
        file: &'static str,
        /// The former key.
        former: &'static str,
    },
    /// A name that would leave the folder it stands in.
    #[error("{place} {named:?} is no folder name")]
    NoFolder {
        /// The file and the setting.
        place: String,
        /// The name.
        named: String,
    },
}

/// Names as an error lists them, each in quotes.
fn quoted(names: &[String]) -> String {
    names
        .iter()
        .map(|name| format!("{name:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl From<ConfigError> for Refusal {
    fn from(error: ConfigError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// The `build/` folder of a company checkout, with the launcher's files as it read them at its start where it
/// pinned them.
#[derive(Clone, Debug)]
pub struct Build {
    root: PathBuf,
    pinned: BTreeMap<PathBuf, String>,
}

impl Build {
    /// The build folder at `root`, read live.
    pub fn at(root: impl Into<PathBuf>) -> Build {
        Build {
            root: root.into(),
            pinned: BTreeMap::new(),
        }
    }

    /// The build folder this crate was compiled for: the main checkout's in the binary `co update` installs.
    pub fn compiled() -> Build {
        Build::at(env!("CO_BUILD"))
    }

    /// The folder itself.
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// The checkout the folder stands in.
    pub fn checkout(&self) -> PathBuf {
        self.root.join("..")
    }

    /// The checkout's `docs/decisions.md`, the rulings by their `D-…` ids.
    pub fn decisions_md(&self) -> PathBuf {
        self.checkout().join("docs").join("decisions.md")
    }

    fn read(name: &str, path: &Path) -> Result<String, ConfigError> {
        fs::read_to_string(path).map_err(|source| ConfigError::Read {
            name: name.to_owned(),
            source,
        })
    }

    fn parse<T: DeserializeOwned>(name: &str, text: &str) -> Result<T, ConfigError> {
        toml::from_str(text).map_err(|source| ConfigError::Toml {
            name: name.to_owned(),
            source: Box::new(source),
        })
    }

    /// This build with each launcher file and `docs/org.md` kept as it is now: a launcher reads the config its code
    /// was loaded with, whatever a merge writes, until it reloads. A file missing or not parsing refuses, so launchd
    /// starts the launcher again rather than keep one git was writing.
    pub fn pinned(&self) -> Result<Build, ConfigError> {
        let mut pinned = BTreeMap::new();
        for name in LAUNCHER_FILES {
            let path = self.root.join(name);
            let text = Build::read(name, &path)?;
            if name != ORG {
                Build::parse::<toml::Table>(name, &text)?;
            }
            pinned.insert(path.realpath(), text);
        }
        Ok(Build {
            root: self.root.clone(),
            pinned,
        })
    }

    /// A build file's text, as pinned where this build pinned it, else as on disk.
    pub fn text(&self, name: &str) -> Result<String, ConfigError> {
        let path = self.root.join(name);
        if let Some(text) = self.pinned.get(&path.realpath()) {
            return Ok(text.clone());
        }
        Build::read(name, &path)
    }

    fn toml<T: DeserializeOwned>(&self, name: &str) -> Result<T, ConfigError> {
        Build::parse(name, &self.text(name)?)
    }

    /// The roles whose review is a `co pr review` run, as `reviews.toml` lists them, developer first.
    pub fn seats(&self) -> Result<Vec<String>, ConfigError> {
        let reviews: Reviews = self.toml(REVIEWS)?;
        let former = FormerKey {
            file: REVIEWS,
            key: "seats",
        };
        Ok(former.or(reviews.roles, reviews.seats)?.unwrap_or_default())
    }

    /// The standing task that reviews the PRs requesting the owner's review, as `reviews.toml` names it; none when
    /// empty.
    pub fn review_task(&self) -> Result<Option<String>, ConfigError> {
        let task = self.toml::<Reviews>(REVIEWS)?.task;
        Ok((!task.is_empty()).then_some(task))
    }

    /// The issues somebody is told of, as `issues.toml` lists them.
    pub fn issue_watch(&self) -> Result<Vec<IssueWatch>, ConfigError> {
        Ok(self.toml::<Issues>(ISSUES)?.watch)
    }

    /// The task whose plan takes a row for each note a program could take the place of, as `notes.toml` names it; none
    /// when empty.
    pub fn notes_task(&self) -> Result<Option<String>, ConfigError> {
        let task = self.toml::<NotesFile>(NOTES)?.task;
        Ok((!task.is_empty()).then_some(task))
    }

    /// The tasks whose texts no other member and no note's reader is shown, as `notes.toml` lists them.
    pub fn closed_tasks(&self) -> Result<ClosedTasks, ConfigError> {
        let closed = self.toml::<NotesFile>(NOTES)?.closed;
        ClosedTasks::of(closed).map_err(|source| ConfigError::Pattern {
            place: format!("{NOTES}: closed"),
            source,
        })
    }

    /// The company's own texts that `co recall` searches, as `recall.toml` lists them; none without the file.
    pub fn guides(&self) -> Result<Vec<Guide>, ConfigError> {
        let listed: RecallFile = match self.toml(RECALL) {
            Err(ConfigError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => RecallFile::default(),
            read => read?,
        };
        Ok(listed.read(&self.checkout()))
    }

    /// The projects and their repositories, as `projects.toml` lists them.
    pub fn projects(&self) -> Result<Projects, ConfigError> {
        Projects::of(PROJECTS, self.toml(PROJECTS)?)
    }

    /// What the members never take, as `limits.toml` lists it.
    pub fn limits(&self) -> Result<StaffLimits, ConfigError> {
        self.toml(LIMITS)
    }

    /// The roles a standing member can hold: every role prompt in `roles.toml` but the manager's.
    pub fn staff_roles(&self) -> Result<BTreeSet<String>, ConfigError> {
        let mut roles: BTreeSet<String> = self.toml::<Roles>("roles.toml")?.role.into_keys().collect();
        roles.remove(MANAGER);
        Ok(roles)
    }

    /// When each role's weekly run falls due, by role, as `roles.toml` writes it (`tuesday 06:45`, UTC); a role that
    /// names no `every` has none.
    pub fn schedules(&self) -> Result<BTreeMap<String, String>, ConfigError> {
        Ok(self
            .toml::<Roles>("roles.toml")?
            .role
            .into_iter()
            .filter_map(|(role, prompt)| prompt.every.map(|every| (role, every)))
            .collect())
    }

    /// Whether the role's prompt is a company brief, not the owner's card: its member is no copy of the owner and
    /// records nothing on a PR. A role `roles.toml` lacks has none.
    pub fn briefed(&self, role: &str) -> Result<bool, ConfigError> {
        let roles = self.toml::<Roles>("roles.toml")?.role;
        Ok(roles
            .get(role)
            .and_then(|prompt| prompt.brief.as_deref())
            .is_some_and(|brief| !brief.is_empty()))
    }

    /// The company's main checkout, shared by every worktree of it: read from the checkout's git files, and asked of
    /// git only in a layout they do not answer.
    pub fn main_checkout(&self, runner: &impl CommandRunner) -> Result<PathBuf, RunError> {
        if let Some(git) = GitDir::of(&self.root) {
            return Ok(git.main_checkout());
        }
        let argv = ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"].map(String::from);
        let command = Command::new(argv, GIT_DEADLINE)
            .cwd(&self.root)
            .env(Env::current().real().for_repo());
        let done = runner.run(&command)?.checked()?;
        let common = PathBuf::from(String::from_utf8_lossy(&done.stdout).trim());
        Ok(common.parent().map_or(common.clone(), Path::to_path_buf))
    }
}

/// A list of approval groups, each a set of roles any one of which approves.
pub trait Groups {
    /// The groups without those a narrower one implies: requiring `architect` already covers
    /// `architect or team-lead`.
    fn narrowest(&self) -> Vec<Group>;
}

impl Groups for [Group] {
    fn narrowest(&self) -> Vec<Group> {
        let mut unique: Vec<&Group> = Vec::new();
        for g in self {
            if !unique.contains(&g) {
                unique.push(g);
            }
        }
        let roles = |g: &&Group| -> BTreeSet<String> { g.iter().cloned().collect() };
        unique
            .iter()
            .filter(|g| {
                !unique.iter().any(|h| {
                    let (h, g) = (roles(h), roles(g));
                    h.is_subset(&g) && h != g
                })
            })
            .map(|g| (*g).clone())
            .collect()
    }
}

/// The routing and approvals tables, checked against each other.
#[derive(Clone, Debug)]
pub struct Config {
    /// routing.toml.
    pub routing: Routing,
    /// approvals.toml.
    pub approvals: Approvals,
}

impl Config {
    /// Loads and checks both tables from `build`.
    pub fn load(build: &Build) -> Result<Config, ConfigError> {
        let routing = Routing::try_from(build.toml::<RoutingFile>("routing.toml")?)?;
        let approvals = Approvals::try_from(build.toml::<ApprovalsFile>(APPROVALS)?)?;
        let config = Config { routing, approvals };
        config.check()?;
        Ok(config)
    }

    /// These tables with the merge gate of `approvals`, the text of an approvals.toml at another commit. Refused where
    /// that gate holds a field this program does not know.
    pub fn with_merge_gate(&self, approvals: &str) -> Result<Config, ConfigError> {
        Build::parse::<MergeFieldsFile>(APPROVALS, approvals)?;
        let file = Build::parse::<MergeFile>(APPROVALS, approvals)?;
        let (gate, merge) = file.gate.merge.split();
        let mut config = self.clone();
        config.approvals.gates.insert(GateName::Merge, gate);
        config.approvals.merge = merge;
        config.check()?;
        Ok(config)
    }

    /// The review groups a PR or a push from the owner's account in `repo` changing `files` needs at `gate`: the paths'
    /// groups, then `tags`, the groups its team lead's tags recorded (none for a write, whose turn adds the tags
    /// standing when it is read), then the gate's own groups in the repo, without those a narrower one implies. A
    /// triage agreement is on the task's route, not on each PR.
    pub fn required(&self, repo: &Repo, files: &[String], gate: GateName, tags: &[Group]) -> Vec<Group> {
        let mut groups = self.routing.review_groups(repo.as_str(), files);
        groups.extend_from_slice(tags);
        if let Some(gate) = self.approvals.gate(gate) {
            groups.extend_from_slice(gate.requires_for(repo.as_str()));
        }
        groups.narrowest()
    }

    fn check(&self) -> Result<(), ConfigError> {
        let roles: BTreeSet<&String> = self.approvals.roles.iter().collect();
        let routing = &self.routing;
        let mut named: BTreeSet<&String> = routing.always.iter().flatten().collect();
        named.extend(routing.importance.values().flatten().flatten());
        named.extend(
            routing
                .questions
                .iter()
                .filter_map(|q| q.agree.as_ref())
                .filter(|a| !a.is_empty()),
        );
        named.extend(routing.next.keys());
        named.extend(routing.next.values().filter(|v| *v != OWNER_WORD));
        named.extend(routing.topic.values().filter(|v| *v != OWNER_WORD));
        for gate in self.approvals.gates.values() {
            named.extend(&gate.owners);
            named.extend(gate.requires.values().flatten().flatten());
        }
        let unknown: Vec<&&String> = named.iter().filter(|r| !roles.contains(**r)).collect();
        if !unknown.is_empty() {
            return Err(ConfigError::Unknown {
                what: "role of approvals.toml",
                named: unknown.into_iter().map(|role| (*role).clone()).collect(),
                known: roles.into_iter().cloned().collect(),
            });
        }
        if let Some(rule) = routing
            .paths
            .iter()
            .find(|r| !routing.importance.contains_key(&r.importance))
        {
            return Err(ConfigError::Unknown {
                what: "importance of a path rule",
                named: vec![rule.importance.clone()],
                known: routing.importance.keys().cloned().collect(),
            });
        }
        Ok(())
    }
}

/// The key a file held its list of roles under before `roles`.
pub(crate) struct FormerKey {
    /// The file.
    pub(crate) file: &'static str,
    /// The key.
    pub(crate) key: &'static str,
}

impl FormerKey {
    /// The list `roles` holds, else the one under this key; refused when the file holds both.
    pub(crate) fn or<T>(&self, roles: Option<T>, former: Option<T>) -> Result<Option<T>, ConfigError> {
        match (roles, former) {
            (Some(_), Some(_)) => Err(ConfigError::Twice {
                file: self.file,
                former: self.key,
            }),
            (roles, former) => Ok(roles.or(former)),
        }
    }
}

/// `reviews.toml`: the roles that review and the standing review task.
#[derive(Deserialize)]
struct Reviews {
    roles: Option<Vec<String>>,
    /// The former key of `roles`.
    seats: Option<Vec<String>>,
    #[serde(default)]
    task: String,
}

/// A row of `issues.toml`: whom to tell of a repository's open issues with one label that one account opened.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IssueWatch {
    /// The repository.
    pub repo: Repo,
    /// The issues' label.
    pub label: String,
    /// The account that opened them: a label alone, which anyone with triage rights sets, tells nobody.
    pub creator: String,
    /// The address told, as `co msg send` takes it.
    pub to: String,
    /// The standing task an issue becomes a row of.
    pub task: String,
    /// How the issue is handled, the end of the message that tells it.
    pub brief: String,
    /// The fields an issue is summed up in, beside what was expected and what happened.
    #[serde(default, rename = "field")]
    pub fields: Vec<FieldList>,
}

/// A field of a report's summary and the values it may have.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldList {
    /// Its name.
    pub name: String,
    /// Its values; "not said" is one more.
    pub values: Vec<String>,
}

/// `issues.toml`: its rows.
#[derive(Deserialize)]
struct Issues {
    #[serde(default)]
    watch: Vec<IssueWatch>,
}

/// `roles.toml`'s role prompts, by role.
#[derive(Deserialize)]
struct Roles {
    role: BTreeMap<String, RolePrompt>,
}

/// A role prompt: the owner's card, or a company brief, and when the role's weekly run falls due if it has one.
#[derive(Deserialize)]
struct RolePrompt {
    #[serde(default)]
    brief: Option<String>,
    #[serde(default)]
    every: Option<String>,
}
