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

use crate::company::{self, OWNER_WORD};
use crate::git_dir::GitDir;
use crate::home::Home;
use crate::process::{Command, CommandRunner, Done, Env, RunError};
use crate::realpath::Realpath;
use crate::refusal::Refusal;
use crate::role::MANAGER;
use crate::subject::Repo;

mod acts;
mod approvals;
mod buttons;
mod disk;
mod docker;
mod guides;
mod lanes;
mod limits;
mod merge;
mod notes;
mod page;
mod projects;
mod roles;
mod routing;
mod slack;
mod wake;

pub use acts::{Acts, ActsError, Doer, Kind, NoDoer, NoProgramFile, ProgramFile};
use approvals::ApprovalsFile;
pub use approvals::{Approvals, Gate, GateName};
pub use buttons::{Buttons, Doing, Meaning};
pub use disk::{Cache, DiskRules};
pub use docker::{DockerRules, Mount, MountError, MountPath};
pub use guides::Guide;
use guides::RecallFile;
pub use lanes::{Ci, Front, Lane, Lanes, NamedTests};
pub use limits::{Limit, Never, PassedOver, StaffLimits, Work};
use merge::MergeFile;
pub use merge::{
    Account, AskedMethod, ByHand, ByRepoError, Changed, Critical, HeldBy, MergeTable, Ruling, UnknownWord,
};
pub use notes::ClosedTasks;
use notes::NotesFile;
use page::PageFile;
pub use page::{
    HeaderName, HttpsAddress, Identity, PageList, PageLook, PageScreen, Provider, Screens, Shows, SignIn, Site,
    SiteError, SiteName, Stored, Unnamed, UnnamedError, VersionsReport,
};
pub use projects::{ProjectName, ProjectNameError, Projects};
use roles::Roles;
pub use roles::{Effort, RoleSettings};
use routing::RoutingFile;
pub use routing::{PathRule, Question, Route, Routing};
pub use slack::{
    SlackAnswers, SlackChannel, SlackConversation, SlackGrant, SlackIdError, SlackLevel, SlackLimits, SlackLink,
    SlackPerson, SlackPlace, SlackRevision, SlackRight, SlackSettings, SlackSource, SlackStanding, SlackTime,
    SlackWorkspace,
};
pub use wake::WakeServers;

/// One group of roles: an approval from any of them satisfies it.
pub type Group = Vec<String>;

/// The files a harness launcher reads, from the build folder; the watcher's own are left live.
const LAUNCHER_FILES: [&str; 7] = [
    "app.toml",
    APPROVALS,
    "harness.toml",
    REVIEWS,
    "roles.toml",
    ROUTING,
    ORG,
];
/// The review seats and the standing review task.
const REVIEWS: &str = "reviews.toml";
/// The task whose plan takes the notes a program could replace, and the tasks whose texts stay with their members.
const NOTES: &str = "notes.toml";
/// What the owner's page never shows, and its look.
const PAGE: &str = "page.toml";
/// What may go from the machine's disk.
const DISK: &str = "disk.toml";
/// The virtual machine Docker runs in.
const DOCKER: &str = "docker.toml";
/// What the machine's queue of builds and tests may start.
const LANES: &str = "lanes.toml";
/// The repositories that make each project.
const PROJECTS: &str = "projects.toml";
/// What the members never take.
const LIMITS: &str = "limits.toml";
/// The company's own texts that `co recall` searches.
const RECALL: &str = "recall.toml";
/// The roles and gates.
const APPROVALS: &str = "approvals.toml";
/// The table of who reviews which path.
const ROUTING: &str = "routing.toml";
/// The tool servers of a woken member.
const WAKE: &str = "wake.toml";
/// What the acts behind the buttons of the owner's page do.
const BUTTONS: &str = "buttons.toml";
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

/// `path` as settings write it, with a `~/` at its start read as the user's home.
fn expanded(path: String) -> Result<PathBuf, ConfigError> {
    let Some(rest) = path.strip_prefix("~/") else {
        return Ok(PathBuf::from(path));
    };
    let home = Home::of_user().map_err(|source| ConfigError::Read {
        name: "the user database".to_owned(),
        source,
    })?;
    Ok(home.path().join(rest))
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
        Build::at(company::tables())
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
        Ok(self.toml::<Reviews>(REVIEWS)?.roles)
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

    /// Where its `page.toml` lies, which a company without the owner's page does not have.
    pub fn page_file(&self) -> PathBuf {
        self.root.join(PAGE)
    }

    /// What the owner's page never shows, as `page.toml` lists it. Without the file this refuses, so that no answer
    /// goes out unjudged.
    pub fn unnamed(&self) -> Result<PageList, ConfigError> {
        Ok(PageList::of(self.toml::<PageFile>(PAGE)?))
    }

    /// How the owner's page draws and names the company, as `page.toml` says. A creature for a role `roles.toml` lacks
    /// is refused.
    pub fn page_look(&self) -> Result<PageLook, ConfigError> {
        let roles = self.toml::<Roles>("roles.toml")?.role;
        PageLook::of(self.toml(PAGE)?, roles.into_keys())
    }

    /// The file that lists what the owner wished for, by its path among the tasks, as `page.toml` names it.
    pub fn wishes(&self) -> Result<Option<String>, ConfigError> {
        Ok(self.toml::<PageFile>(PAGE)?.wishes)
    }

    /// The file that keeps this machine's builds quiet while it stands, as `page.toml` names it; none where it names
    /// none, and without `page.toml`.
    pub fn quiet_file(&self) -> Result<Option<PathBuf>, ConfigError> {
        let page: PageFile = match self.toml(PAGE) {
            Err(ConfigError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
            read => read?,
        };
        page.quiet.map(expanded).transpose()
    }

    /// Where the page's versions are reported, as `page.toml` says; none where it names no report.
    pub fn versions_report(&self) -> Result<Option<VersionsReport>, ConfigError> {
        Ok(self.toml::<PageFile>(PAGE)?.versions)
    }

    /// Where the owner's page stands and who opens it, as `page.toml` says; none where it says nothing of it.
    pub fn site(&self) -> Result<Option<Site>, ConfigError> {
        Ok(self.toml::<PageFile>(PAGE)?.site)
    }

    /// [`Build::site`] as origin's main last held `page.toml`: a line of the working tree alone names nobody who vouches
    /// for the owner.
    pub fn site_on_main(&self, runner: &dyn CommandRunner) -> Result<Option<Site>, Refusal> {
        Ok(self.on_main::<PageFile>(PAGE, runner)?.site)
    }

    /// The build file `name` as origin's main last held it.
    fn on_main<T: DeserializeOwned>(&self, name: &str, runner: &dyn CommandRunner) -> Result<T, Refusal> {
        let argv = ["git", "show", &format!("refs/remotes/origin/main:./{name}")].map(String::from);
        let command = Command::new(argv, GIT_DEADLINE)
            .cwd(&self.root)
            .env(Env::current().real().for_repo());
        let shown = runner
            .run(&command)
            .and_then(Done::checked)
            .map_err(|error| Refusal::new(format!("{name} on origin's main is not read: {error}")))?;
        Ok(Build::parse(name, &String::from_utf8_lossy(&shown.stdout))?)
    }

    /// The company's own texts that `co recall` searches, as `recall.toml` lists them; none without the file.
    pub fn guides(&self) -> Result<Vec<Guide>, ConfigError> {
        let listed: RecallFile = match self.toml(RECALL) {
            Err(ConfigError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => RecallFile::default(),
            read => read?,
        };
        Ok(listed.read(&self.checkout()))
    }

    /// What may go from the machine's disk, as `disk.toml` lists it.
    pub fn disk(&self) -> Result<DiskRules, ConfigError> {
        self.toml(DISK)
    }

    /// What may go from the machine's disk, as origin's main last held `disk.toml`: a line of the working tree alone
    /// lets nothing go.
    pub fn disk_on_main(&self, runner: &dyn CommandRunner) -> Result<DiskRules, Refusal> {
        self.on_main(DISK, runner)
    }

    /// The virtual machine Docker runs in, as `docker.toml` describes it; none without the file, and then co neither
    /// starts nor stops one.
    pub fn docker(&self) -> Result<Option<DockerRules>, ConfigError> {
        match self.toml(DOCKER) {
            Err(ConfigError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => Ok(None),
            read => read.map(Some),
        }
    }

    /// What the machine's queue of builds and tests may start, as `lanes.toml` lists it.
    pub fn lanes(&self) -> Result<Lanes, ConfigError> {
        self.toml(LANES)
    }

    /// The projects and their repositories, as `projects.toml` lists them.
    pub fn projects(&self) -> Result<Projects, ConfigError> {
        Projects::of(PROJECTS, self.toml(PROJECTS)?)
    }

    /// What the members never take, as `limits.toml` lists it.
    pub fn limits(&self) -> Result<StaffLimits, ConfigError> {
        self.toml(LIMITS)
    }

    /// The tool servers a wake hands to claude, as `wake.toml` lists them; none without the file.
    pub fn wake_servers(&self) -> Result<WakeServers, ConfigError> {
        match self.toml(WAKE) {
            Err(ConfigError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Ok(WakeServers::default())
            }
            read => read,
        }
    }

    /// What the acts behind the buttons of the owner's page do, as `buttons.toml` says; without the file, nothing is
    /// known of any.
    pub fn buttons(&self) -> Result<Buttons, ConfigError> {
        let buttons: Buttons = match self.toml(BUTTONS) {
            Err(ConfigError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => Buttons::default(),
            read => read?,
        };
        match buttons.silent() {
            true => Err(ConfigError::Empty {
                place: format!("{BUTTONS}: says"),
            }),
            false => Ok(buttons),
        }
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

    /// The settings of each role, the manager's too, by role.
    pub fn role_settings(&self) -> Result<BTreeMap<String, RoleSettings>, ConfigError> {
        let roles = self.toml::<Roles>("roles.toml")?.role;
        Ok(roles
            .into_iter()
            .map(|(role, prompt)| (role, prompt.settings))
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
        let routing = Routing::try_from(build.toml::<RoutingFile>(ROUTING)?)?;
        let mut approvals = Approvals::try_from(build.toml::<ApprovalsFile>(APPROVALS)?)?;
        approvals.merge.route(&routing)?;
        let config = Config { routing, approvals };
        config.check()?;
        Ok(config)
    }

    /// These tables with the merge gate of `approvals`, the text of an approvals.toml at another commit, and with
    /// `routing`, the text of that commit's routing.toml: the paths of an importance, and which reviews a path asks for
    /// beyond those every PR needs. The reviews a PR needs are those its verdicts recorded.
    pub fn with_merge_gate(&self, approvals: &str, routing: &str) -> Result<Config, ConfigError> {
        let file = Build::parse::<MergeFile>(APPROVALS, approvals)?;
        let (gate, mut merge) = file.gate.merge.split();
        let mut config = self.clone();
        config.routing = Routing::try_from(Build::parse::<RoutingFile>(ROUTING, routing)?)?;
        merge.route(&config.routing)?;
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

    /// The review groups every PR in `repo` needs whatever it changes, without those whose approve also meets a group a
    /// path of `files` or one of `tags` asks for: what a PR requires names the narrower of the two alone.
    pub fn whatever_it_changes(&self, repo: &Repo, files: &[String], tags: &[&Group]) -> Vec<&Group> {
        let gate = self.approvals.gate(GateName::Merge);
        let gate = gate.map_or(&[][..], |gate| gate.requires_for(repo.as_str()));
        let paths = self.routing.path_groups(repo.as_str(), files);
        let asked: Vec<&Group> = paths.chain(tags.iter().copied()).collect();
        let every = self.routing.always.iter().chain(gate);
        every
            .filter(|group| {
                let meets = |by: &&Group| group.iter().all(|role| by.contains(role));
                !asked.iter().any(meets)
            })
            .collect()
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

/// `reviews.toml`: the roles that review and the standing review task.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reviews {
    #[serde(default)]
    roles: Vec<String>,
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
