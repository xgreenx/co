//! The build files: the routing table and the approvals table, checked against each other at load, the review seats,
//! and the texts a launcher keeps as it read them at its start.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    io,
    num::NonZeroU32,
    path::{
        Path,
        PathBuf,
    },
    slice,
    str::FromStr,
    time::Duration,
};
use toml::de::Error as TomlError;

use indexmap::IndexSet;
use serde::{
    Deserialize,
    de::DeserializeOwned,
};

use crate::{
    at::At,
    company::{
        self,
        OWNER_WORD,
        main_ref,
    },
    git_dir::GitDir,
    globs::Globs,
    heard::{
        Seen,
        heard,
    },
    home::Home,
    ids::TaskId,
    process::{
        Command,
        CommandRunner,
        Done,
        Env,
        RunError,
    },
    realpath::Realpath,
    refusal::{
        Refusal,
        Refuses,
    },
    role::{
        CompanyRoles,
        MANAGER,
        RoleNames,
    },
    row_id::DecisionId,
    subject::Repo,
};

mod acts;
mod approvals;
mod limits;
mod merge;
mod newer;
mod notes;
mod roles;
mod routing;
mod switches;

pub use acts::{
    Acts,
    ActsError,
    Doer,
    Kind,
    NoDoer,
    NoProgramFile,
    ProgramFile,
    ProgramSetup,
    SearchFolder,
};
use approvals::ApprovalsFile;
pub use approvals::{
    Approvals,
    CredentialShapes,
    Gate,
    GateName,
    PushAsked,
};
pub use limits::{
    Limit,
    Never,
    PassedOver,
    StaffLimits,
    Work,
};
use merge::MergeFile;
pub use merge::{
    Account,
    AskedMethod,
    ByHand,
    ByRepoError,
    Changed,
    Critical,
    HeldBy,
    LeftToManager,
    MergeTable,
    PinnedLine,
    Ruling,
    TestedRun,
    UnknownWord,
};
pub use newer::{
    NewerError,
    SettingsReader,
    Waiting,
    WaitingKey,
};
pub use notes::ClosedTasks;
use notes::NotesFile;
pub use roles::{
    Compaction,
    Effort,
    RoleSettings,
};
use roles::{
    RolePrompt,
    Roles,
};
use routing::RoutingFile;
pub use routing::{
    Designs,
    Every,
    ForWhom,
    PathRule,
    Question,
    Route,
    Routing,
    ScopeRule,
    TextsRule,
};
pub use switches::{
    Positions,
    SwitchPosition,
    Switches,
};

/// One group of roles: an approval from any of them satisfies it.
pub type Group = Vec<String>;

/// The files a harness launcher reads, from the build folder; the watcher's own are left live.
const LAUNCHER_FILES: [&str; 7] = [
    "app.toml",
    APPROVALS,
    "harness.toml",
    REVIEWS,
    Build::ROLES,
    ROUTING,
    Build::ORG,
];
/// The review seats and the standing review task.
const REVIEWS: &str = "reviews.toml";
/// The task whose plan takes the notes a program could replace, and the tasks whose texts stay with their members.
pub const NOTES_FILE: &str = "notes.toml";
/// The files a service takes anew as it runs, as one set.
pub const SET_FILES: [&str; 4] = [APPROVALS, LIMITS, Build::ROLES, ROUTING];
/// What the members never take.
pub const LIMITS: &str = "limits.toml";
/// The roles and gates.
const APPROVALS: &str = "approvals.toml";
/// The table of who reviews which path.
const ROUTING: &str = "routing.toml";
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
    /// Keys for a later version that the file may not hold so.
    #[error("{name}: [newer]: {source}")]
    Newer {
        /// The file.
        name: String,
        /// Why.
        source: NewerError,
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
    /// A review or an agreement that no role of the company gives, so what needs it would wait for ever.
    #[error(
        "{place} asks for {}, which no role of roles.toml gives: add the role there, or take it out here",
        .group.join(" or ")
    )]
    Unseated {
        /// What asks for it, and the file that says so.
        place: String,
        /// The positions, any one of which would do.
        group: Group,
    },
    /// Texts whose change alone would be read by nobody.
    #[error(
        "review.texts of routing.toml, for {texts}: gate.merge of approvals.toml asks for no review there, so nobody would \
         read such a change"
    )]
    Unread {
        /// Which texts, and of which repository.
        texts: String,
    },
    /// Roles without the one every company has.
    #[error(
        "roles.toml has no role.manager: every company needs one, who has each duty no other role has"
    )]
    NoManager,
    /// A setting that holds nothing where the company needs a value.
    #[error("{place} is empty")]
    Empty {
        /// The file and the setting.
        place: String,
    },
    /// One thing named by two entries of which one alone can count.
    #[error("{place} names {named} twice: {why}")]
    Twice {
        /// The file and the setting.
        place: String,
        /// What they name.
        named: String,
        /// Why one alone counts.
        why: &'static str,
    },
    /// A whole that has no room for one of its parts.
    #[error(
        "{place} is less than {part}, so nothing would ever begin: raise it, or take it out"
    )]
    Short {
        /// The file and the setting.
        place: String,
        /// The setting of one part.
        part: &'static str,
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

impl Refuses for ConfigError {}

impl ConfigError {
    /// An error with each of `names` that is none of `known`; `what` says in it what they are.
    pub fn unless_known<'n>(
        what: &'static str,
        names: impl IntoIterator<Item = &'n String>,
        known: impl IntoIterator<Item = &'n String>,
    ) -> Result<(), ConfigError> {
        let known: Vec<String> = known.into_iter().cloned().collect();
        let unknown: BTreeSet<&String> = names
            .into_iter()
            .filter(|name| !known.contains(name))
            .collect();
        if unknown.is_empty() {
            return Ok(());
        }
        let named = unknown.into_iter().cloned().collect();
        Err(ConfigError::Unknown { what, named, known })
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
    /// The role catalog: each role's prompt and settings.
    pub const ROLES: &str = "roles.toml";
    /// The positions roles.toml's roles take, read with it, so the two never pair across a merge.
    pub const ORG: &str = "../docs/org.md";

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

    /// `path` as settings write it, with a `~/` at its start read as the user's home.
    pub fn expanded(path: String) -> Result<PathBuf, ConfigError> {
        let Some(rest) = path.strip_prefix("~/") else {
            return Ok(PathBuf::from(path));
        };
        let home = Home::of_user().map_err(|source| ConfigError::Read {
            name: "the user database".to_owned(),
            source,
        })?;
        Ok(home.path().join(rest))
    }

    fn on_disk(name: &str, path: &Path) -> Result<String, ConfigError> {
        fs::read_to_string(path).map_err(|source| ConfigError::Read {
            name: name.to_owned(),
            source,
        })
    }

    /// `text`, the build file `name`, as a `T`, without the keys that only a later version knows.
    pub fn parse<T: DeserializeOwned>(name: &str, text: &str) -> Result<T, ConfigError> {
        Ok(SettingsReader::here().read(name, text)?.0)
    }

    /// The keys that the build file `name` has ready for a later version than `reader`'s, as the disk holds it; none where there is no such
    /// file. A job whose listener notes what it read is not told of this read, which decides nothing it does.
    pub fn waiting(
        &self,
        name: &str,
        reader: SettingsReader,
    ) -> Result<Waiting, ConfigError> {
        match Build::on_disk(name, &self.root.join(name)) {
            Err(ConfigError::Read { source, .. })
                if source.kind() == io::ErrorKind::NotFound =>
            {
                Ok(Waiting::default())
            }
            text => Ok(reader.read::<toml::Table>(name, &text?)?.1),
        }
    }

    /// This build with each launcher file and `docs/org.md` kept as it is now: a launcher reads the config its code
    /// was loaded with, whatever a merge writes, until it reloads. A file missing or not parsing refuses, so launchd
    /// starts the launcher again rather than keep one git was writing; `reviews.toml` alone may be missing, and is then
    /// read as it is at each use.
    pub fn pinned(&self) -> Result<Build, ConfigError> {
        self.pinning(&LAUNCHER_FILES)
    }

    /// This build with each of `names` kept as [`Build::pinned`] keeps the launcher's.
    pub fn pinning(&self, names: &[&str]) -> Result<Build, ConfigError> {
        let mut pinned = BTreeMap::new();
        for &name in names {
            let path = self.root.join(name);
            let text = match Build::on_disk(name, &path) {
                Err(ConfigError::Read { source, .. })
                    if name == REVIEWS && source.kind() == io::ErrorKind::NotFound =>
                {
                    continue;
                }
                text => text?,
            };
            if name != Build::ORG {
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
            heard(&path, Seen::Text(text.as_bytes()));
            return Ok(text.clone());
        }
        let read = Build::on_disk(name, &path);
        match &read {
            Ok(text) => heard(&path, Seen::Text(text.as_bytes())),
            Err(ConfigError::Read { source, .. })
                if source.kind() == io::ErrorKind::NotFound =>
            {
                heard(&path, Seen::Missing)
            }
            Err(_) => {}
        }
        read
    }

    /// The build file `name` as a `T`, as pinned where this build pinned it.
    pub fn read<T: DeserializeOwned>(&self, name: &str) -> Result<T, ConfigError> {
        Build::parse(name, &self.text(name)?)
    }

    /// The build file `name` as [`Build::read`] reads it; none where there is no such file.
    pub fn read_if_there<T: DeserializeOwned>(
        &self,
        name: &str,
    ) -> Result<Option<T>, ConfigError> {
        match self.read(name) {
            Err(ConfigError::Read { source, .. })
                if source.kind() == io::ErrorKind::NotFound =>
            {
                Ok(None)
            }
            read => read.map(Some),
        }
    }

    /// The roles whose review is a `co pr review` run, as `reviews.toml` lists them, developer first; none without it.
    pub fn seats(&self) -> Result<Vec<String>, ConfigError> {
        Ok(self
            .read_if_there::<Reviews>(REVIEWS)?
            .unwrap_or_default()
            .roles)
    }

    /// The standing task that reviews the PRs requesting the owner's review, as `reviews.toml` names it; none when
    /// empty or without the file.
    pub fn review_task(&self) -> Result<Option<String>, ConfigError> {
        let task = self
            .read_if_there::<Reviews>(REVIEWS)?
            .unwrap_or_default()
            .task;
        Ok((!task.is_empty()).then_some(task))
    }

    /// The standing task whose plan takes the rows of the findings that reviews left for later, as `reviews.toml` names it;
    /// none where each goes into the task of its request.
    pub fn later_task(&self) -> Result<Option<TaskId>, ConfigError> {
        let reviews = self.read_if_there::<Reviews>(REVIEWS)?;
        Ok(reviews.unwrap_or_default().later)
    }

    /// The questions that a reviewer in `role` answers one after the other once its review is handed in, each a round of its
    /// own, as `reviews.toml` lists them: those that name the role, else those that name none. Empty without any.
    pub fn review_rounds(&self, role: &str) -> Result<Vec<AskedRound>, ConfigError> {
        let reviews = self.read_if_there::<Reviews>(REVIEWS)?;
        let rounds = reviews.unwrap_or_default().round;
        let has_own = rounds.iter().any(|round| round.is_of(role));
        let asked = rounds.into_iter().filter(|round| match has_own {
            true => round.is_of(role),
            false => round.roles.is_empty(),
        });
        Ok(asked.collect())
    }

    /// What stays with us of the reviews of coworkers' requests by a decision of the owner, as `reviews.toml` lists it.
    pub fn kept_back(&self) -> Result<Vec<ClosedPaths>, ConfigError> {
        let reviews = self.read_if_there::<Reviews>(REVIEWS)?;
        Ok(reviews.unwrap_or_default().kept_back)
    }

    /// Whose requests make a review task by themselves, as `reviews.toml` says; none where nobody's do.
    pub fn theirs(&self) -> Result<Option<Theirs>, ConfigError> {
        let reviews = self.read_if_there::<Reviews>(REVIEWS)?;
        Ok(reviews.unwrap_or_default().theirs)
    }

    /// The importances of `routing.toml` whose paths need none of those questions, as `reviews.toml` lists them.
    pub fn skipped_rounds(&self) -> Result<Vec<String>, ConfigError> {
        let reviews = self.read_if_there::<Reviews>(REVIEWS)?;
        Ok(reviews.unwrap_or_default().skip_rounds)
    }

    /// How long the printed text of a review is, as `reviews.toml` sets it.
    pub fn review_length(&self) -> Result<ReviewLength, ConfigError> {
        let reviews = self.read_if_there::<Reviews>(REVIEWS)?;
        Ok(reviews.unwrap_or_default().printed)
    }

    /// The task whose plan takes a row for each note a program could take the place of, as `notes.toml` names it; none
    /// when empty.
    pub fn notes_task(&self) -> Result<Option<String>, ConfigError> {
        let task = self.read::<NotesFile>(NOTES_FILE)?.task;
        Ok((!task.is_empty()).then_some(task))
    }

    /// The tasks whose texts no other member and no note's reader is shown, as `notes.toml` lists them.
    pub fn closed_tasks(&self) -> Result<ClosedTasks, ConfigError> {
        let closed = self.read::<NotesFile>(NOTES_FILE)?.closed;
        ClosedTasks::of(closed).map_err(|source| ConfigError::Pattern {
            place: format!("{NOTES_FILE}: closed"),
            source,
        })
    }

    /// The build file `name` as origin's main last held it.
    pub fn read_on_main<T: DeserializeOwned>(
        &self,
        name: &str,
        runner: &dyn CommandRunner,
    ) -> Result<T, Refusal> {
        let argv = ["show", &format!("{}:./{name}", main_ref())];
        let command = Command::git(argv, GIT_DEADLINE)
            .cwd(&self.root)
            .env(Env::current().real().for_repo());
        let shown = runner
            .run(&command)
            .and_then(Done::checked)
            .map_err(|error| {
                Refusal::new(format!("{name} on main is not read: {error}"))
            })?;
        heard(&self.root.join(name), Seen::Main(&shown.stdout));
        Ok(Build::parse(name, &String::from_utf8_lossy(&shown.stdout))?)
    }

    /// What the members never take, as `limits.toml` lists it, and whether a large row waits for its design.
    pub fn limits(&self) -> Result<StaffLimits, ConfigError> {
        self.limits_by(&Routing::load(self)?)
    }

    /// The same, by a `routing` that was read already.
    pub fn limits_by(&self, routing: &Routing) -> Result<StaffLimits, ConfigError> {
        let designs_first = routing.designs().is_some();
        let closed = match designs_first {
            true => self.read_if_there::<NotesFile>(NOTES_FILE)?,
            false => None,
        };
        Ok(StaffLimits {
            designs_first,
            closed: closed.map(|notes| notes.closed).unwrap_or_default(),
            ..self.read(LIMITS)?
        })
    }

    /// The limit that keeps the member `name` from every review seat, by `limits.toml` alone; none where it reviews.
    pub fn seatless(&self, name: &str) -> Result<Option<Limit>, ConfigError> {
        let limits: StaffLimits = self.read(LIMITS)?;
        let mut own = limits.of(name);
        Ok(own.find(|limit| limit.never == Never::Reviews).cloned())
    }

    /// The roles a standing member can hold: every role prompt in `roles.toml` but the manager's.
    pub fn staff_roles(&self) -> Result<BTreeSet<String>, ConfigError> {
        let mut roles: BTreeSet<String> =
            self.read::<Roles>(Build::ROLES)?.role.into_keys().collect();
        roles.remove(MANAGER);
        Ok(roles)
    }

    /// The roles the company has, the manager's among them; refused without it.
    pub fn roles(&self) -> Result<CompanyRoles, ConfigError> {
        let prompts = self.read::<Roles>(Build::ROLES)?.role;
        let roles = prompts
            .iter()
            .map(|(role, prompt)| (role.as_str(), prompt.briefed()));
        let roles = CompanyRoles::of(roles);
        roles
            .has(MANAGER)
            .then_some(roles)
            .ok_or(ConfigError::NoManager)
    }

    /// What the company calls its roles.
    pub fn role_names(&self) -> Result<RoleNames, ConfigError> {
        Ok(self.read::<Roles>(Build::ROLES)?.names)
    }

    /// When each role's weekly run falls due, by role, as `roles.toml` writes it (`tuesday 06:45`, UTC); a role that
    /// names no `every` has none.
    pub fn schedules(&self) -> Result<BTreeMap<String, String>, ConfigError> {
        Ok(self
            .read::<Roles>(Build::ROLES)?
            .role
            .into_iter()
            .filter_map(|(role, prompt)| prompt.every.map(|every| (role, every)))
            .collect())
    }

    /// The settings of each role, the manager's too, by role.
    pub fn role_settings(&self) -> Result<BTreeMap<String, RoleSettings>, ConfigError> {
        let roles = self.read::<Roles>(Build::ROLES)?.role;
        Ok(roles
            .into_iter()
            .map(|(role, prompt)| (role, prompt.settings))
            .collect())
    }

    /// When the conversations of `role` are compacted, or those of a session without one; none where `roles.toml` leaves
    /// it to Claude Code, or is not there yet.
    pub fn compaction(
        &self,
        role: Option<&str>,
    ) -> Result<Option<Compaction>, ConfigError> {
        let Some(roles) = self.read_if_there::<Roles>(Build::ROLES)? else {
            return Ok(None);
        };
        let own = role
            .and_then(|role| roles.role.get(role))
            .and_then(|prompt| prompt.compact_at);
        Ok(roles.compact_at.map(|window| {
            let at = own.unwrap_or(window);
            let review = roles.review_compact_at.unwrap_or(window);
            Compaction {
                window,
                at,
                review: review.max(at),
            }
        }))
    }

    /// The size at which the conversations of each role with one of its own are compacted, by role.
    pub fn own_compactions(&self) -> Result<BTreeMap<String, u64>, ConfigError> {
        let roles = self.read_if_there::<Roles>(Build::ROLES)?;
        Ok(roles
            .into_iter()
            .flat_map(|roles| roles.role)
            .filter_map(|(role, prompt)| Some((role, prompt.compact_at?)))
            .collect())
    }

    /// Whether the role's prompt is a company brief, not the owner's card: its member is no copy of the owner and
    /// records nothing on a PR. A role `roles.toml` lacks has none.
    pub fn briefed(&self, role: &str) -> Result<bool, ConfigError> {
        let roles = self.read::<Roles>(Build::ROLES)?.role;
        Ok(roles.get(role).is_some_and(RolePrompt::briefed))
    }

    /// The company's main checkout, shared by every worktree of it: the folder that holds their git folder.
    pub fn main_checkout(
        &self,
        runner: &impl CommandRunner,
    ) -> Result<PathBuf, RunError> {
        let common = GitDir::shared(&self.root, runner)?;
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
        let unique: IndexSet<&Group> = self.iter().collect();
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

/// The routing and approvals tables and the company's roles, checked against each other.
#[derive(Clone, Debug)]
pub struct Config {
    /// routing.toml.
    pub routing: Routing,
    /// approvals.toml.
    pub approvals: Approvals,
    /// The roles of roles.toml.
    pub roles: CompanyRoles,
}

impl Config {
    /// Loads and checks the tables from `build`.
    pub fn load(build: &Build) -> Result<Config, ConfigError> {
        let routing = Routing::load(build)?;
        let mut approvals = Approvals::try_from(build.read::<ApprovalsFile>(APPROVALS)?)?;
        approvals.merge.route(&routing)?;
        let roles = build.roles()?;
        let config = Config {
            routing,
            approvals,
            roles,
        };
        config.check()?;
        config.seated()?;
        Ok(config)
    }

    /// These tables with the merge gate of `approvals`, the text of an approvals.toml at another commit, and with
    /// `routing`, the text of that commit's routing.toml: the paths of an importance, and which reviews a path asks for
    /// beyond those every PR needs. The reviews a PR needs are those its verdicts recorded.
    pub fn with_merge_gate(
        &self,
        approvals: &str,
        routing: &str,
    ) -> Result<Config, ConfigError> {
        let file = Build::parse::<MergeFile>(APPROVALS, approvals)?;
        let (gate, mut merge) = file.gate.merge.split();
        let mut config = self.clone();
        config.routing =
            Routing::try_from(Build::parse::<RoutingFile>(ROUTING, routing)?)?;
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
    pub fn required(
        &self,
        repo: &Repo,
        files: &[String],
        gate: GateName,
        tags: &[Group],
    ) -> Vec<Group> {
        let mut groups = self.routing.review_groups(repo.as_str(), files);
        groups.extend_from_slice(tags);
        if let Some(gate) = self.approvals.gate(gate) {
            groups.extend_from_slice(gate.requires_for(repo.as_str()));
        }
        groups.narrowest()
    }

    /// The review groups every PR in `repo` needs whatever it changes, without those whose approve also meets a group a
    /// path of `files` or one of `tags` asks for: what a PR requires names the narrower of the two alone.
    pub fn whatever_it_changes(
        &self,
        repo: &Repo,
        files: &[String],
        tags: &[&Group],
    ) -> Vec<&Group> {
        let gate = self.approvals.gate(GateName::Merge);
        let gate = gate.map_or(&[][..], |gate| gate.requires_for(repo.as_str()));
        let paths = self.routing.path_groups(repo.as_str(), files);
        let asked: Vec<&Group> = paths.chain(tags.iter().copied()).collect();
        let always = self.routing.always_for(repo.as_str(), files);
        let every = always.iter().chain(gate);
        every
            .filter(|group| {
                let meets = |by: &&Group| group.iter().all(|role| by.contains(role));
                !asked.iter().any(meets)
            })
            .collect()
    }

    /// Refused where a review or an agreement is one that no role of the company gives.
    fn seated(&self) -> Result<(), ConfigError> {
        let refuse = |place: String, groups: &[Group]| match groups
            .iter()
            .find(|group| !self.roles.gives(group))
        {
            Some(group) => Err(ConfigError::Unseated {
                place,
                group: group.clone(),
            }),
            None => Ok(()),
        };
        let routing = &self.routing;
        refuse("review.always of routing.toml".to_owned(), &routing.always)?;
        for (importance, groups) in &routing.importance {
            let path = routing
                .paths
                .iter()
                .find(|rule| rule.importance == *importance);
            let paths = path.map_or(String::new(), |rule| {
                format!(", for {} in {}", rule.globs.globs.join(", "), rule.repo)
            });
            refuse(
                format!("review.importance {importance} of routing.toml{paths}"),
                groups,
            )?;
        }
        for question in &routing.questions {
            let agree = question.agree.iter().filter(|role| !role.is_empty());
            let groups: Vec<Group> = agree.map(|role| vec![role.clone()]).collect();
            refuse(
                format!("triage question {} of routing.toml", question.key),
                &groups,
            )?;
        }
        for gate in self.approvals.gates.values() {
            for (repo, groups) in &gate.requires {
                refuse(
                    format!("gate.{} of approvals.toml, for {repo}", gate.name),
                    groups,
                )?;
            }
        }
        // A pin that requires no review is a group of nobody's to give.
        for pin in self
            .approvals
            .merge
            .pins
            .iter()
            .filter(|pin| !pin.requires.is_empty())
        {
            refuse(
                format!("gate.merge.pins of approvals.toml, for {}", pin.path),
                slice::from_ref(&pin.requires),
            )?;
        }
        Ok(())
    }

    fn check(&self) -> Result<(), ConfigError> {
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
        named.extend(
            self.approvals
                .merge
                .pins
                .iter()
                .flat_map(|pin| &pin.requires),
        );
        ConfigError::unless_known(
            "role of approvals.toml",
            named,
            &self.approvals.roles,
        )?;
        let ruled = routing.paths.iter().map(|rule| &rule.importance);
        ConfigError::unless_known(
            "importance of a path rule",
            ruled,
            routing.importance.keys(),
        )?;
        let gate = self.approvals.gate(GateName::Merge);
        let is_read =
            |rule: &&TextsRule| gate.is_some_and(|gate| gate.asks_wherever(&rule.repo));
        if let Some(rule) = routing.texts.iter().find(|rule| !is_read(rule)) {
            return Err(ConfigError::Unread {
                texts: rule.to_string(),
            });
        }
        ConfigError::unless_known(
            "importance of a scope rule",
            routing.scopes.iter().map(|rule| &rule.importance),
            routing.importance.keys(),
        )
    }
}

/// `reviews.toml`: the roles that review, and the standing tasks of the reviews and of what they left for later.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Reviews {
    #[serde(default)]
    roles: Vec<String>,
    #[serde(default)]
    task: String,
    /// The task whose plan takes the rows of what reviews left for later; the one of the request where none is named.
    #[serde(default)]
    later: Option<TaskId>,
    #[serde(default)]
    printed: ReviewLength,
    #[serde(default)]
    round: Vec<AskedRound>,
    /// The importances of `routing.toml` whose paths need none of these rounds.
    #[serde(default)]
    skip_rounds: Vec<String>,
    #[serde(default)]
    kept_back: Vec<ClosedPaths>,
    #[serde(default)]
    theirs: Option<Theirs>,
}

/// The requests of people that make a review task by themselves, as `reviews.toml` says under `[theirs]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theirs {
    /// The accounts on GitHub in whose repositories they do.
    pub organisations: Vec<String>,
    /// From when on: one that was ready for review before makes none by itself.
    pub since: At,
}

impl Theirs {
    /// Whether a request of `repo` may make one.
    pub fn covers(&self, repo: &Repo) -> bool {
        self.organisations.iter().any(|account| repo.is_of(account))
    }
}

/// What no coworker reads on a request before the owner says so, as `reviews.toml` lists it under `[[kept_back]]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosedPaths {
    /// The repository.
    pub repo: Repo,
    /// The files whose findings stay with us.
    pub paths: Globs,
    /// The owner's decision that closes them.
    pub decision: DecisionId,
}

/// One more round of a review, as `reviews.toml` lists it under `[[round]]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskedRound {
    /// What its reviewer is asked.
    pub text: String,
    /// What the review has to hold for it, and it comes after the rounds that need nothing; none for one of these.
    #[serde(default)]
    pub needs: Option<RoundNeeds>,
    /// The roles that it is for; empty for each one without a round of its own.
    #[serde(default)]
    roles: Vec<String>,
}

/// What a round of a review is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoundNeeds {
    /// The findings: without one there is nothing to ask.
    Findings,
}

impl AskedRound {
    fn is_of(&self, role: &str) -> bool {
        self.roles.iter().any(|one| one == role)
    }
}

/// How long the text of a review is that one member reads, as `reviews.toml` sets it under `[printed]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReviewLength {
    /// The most tokens that it takes.
    tokens: u32,
    /// How many tokens 1,000 characters of code take, by which the others are counted.
    tokens_per_1000_characters: NonZeroU32,
    /// Up to which step up the call stack callers stand whole.
    callers_whole: WholeSteps,
    /// Whether the head of each changed file stands beside the change, with a line for each item that it leaves as it is.
    outline: bool,
}

/// Up to which step up the call stack the callers of a change stand whole, with the types that they name; those above are told
/// by their places. In the settings it is a number, 0 for none and 1 for the direct callers, or `"all"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "WrittenSteps")]
pub enum WholeSteps {
    /// Up to this one.
    UpTo(usize),
    /// Each of them.
    All,
}

impl WholeSteps {
    /// Whether the callers `step` steps up, the direct ones at 1, stand whole.
    pub fn takes(self, step: usize) -> bool {
        match self {
            WholeSteps::UpTo(last) => step <= last,
            WholeSteps::All => true,
        }
    }
}

/// A text that names no steps.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{0:?} is no level of callers: it is 0 for their places alone, 1 for the direct callers whole, 2 and so on, or all"
)]
pub struct WholeStepsError(String);

/// As it is typed.
impl fmt::Display for WholeSteps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WholeSteps::UpTo(last) => last.fmt(f),
            WholeSteps::All => f.write_str("all"),
        }
    }
}

impl FromStr for WholeSteps {
    type Err = WholeStepsError;

    fn from_str(text: &str) -> Result<WholeSteps, WholeStepsError> {
        match text {
            "all" => Ok(WholeSteps::All),
            _ => {
                let last = text.parse().map_err(|_| WholeStepsError(text.to_owned()))?;
                Ok(WholeSteps::UpTo(last))
            }
        }
    }
}

/// [`WholeSteps`] as the settings write them.
#[derive(Deserialize)]
#[serde(untagged, expecting = "a number of steps, 0 for none, or \"all\"")]
enum WrittenSteps {
    UpTo(usize),
    Word(AllSteps),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum AllSteps {
    All,
}

impl From<WrittenSteps> for WholeSteps {
    fn from(written: WrittenSteps) -> WholeSteps {
        match written {
            WrittenSteps::UpTo(last) => WholeSteps::UpTo(last),
            WrittenSteps::Word(AllSteps::All) => WholeSteps::All,
        }
    }
}

impl Default for ReviewLength {
    fn default() -> ReviewLength {
        ReviewLength {
            tokens: 150_000,
            tokens_per_1000_characters: const { NonZeroU32::new(400).unwrap() },
            callers_whole: WholeSteps::UpTo(1),
            outline: false,
        }
    }
}

impl Switches for ReviewLength {
    fn switches(&self) -> Positions {
        let ReviewLength {
            tokens: _,
            tokens_per_1000_characters: _,
            callers_whole: _,
            outline,
        } = *self;
        vec![("printed.outline".to_owned(), outline.into())]
    }
}

impl ReviewLength {
    /// Up to which step up the call stack callers stand whole.
    pub fn callers_whole(self) -> WholeSteps {
        self.callers_whole
    }

    /// Whether the outline of each changed file stands beside the change.
    pub fn outline(self) -> bool {
        self.outline
    }

    /// The most bytes of a review.
    pub fn bytes(self) -> usize {
        let bytes = u64::from(self.tokens) * 1000
            / u64::from(self.tokens_per_1000_characters.get());
        usize::try_from(bytes).unwrap_or(usize::MAX)
    }

    /// About how many tokens a text of `bytes` takes.
    pub fn tokens_in(self, bytes: usize) -> u64 {
        let rate = u64::from(self.tokens_per_1000_characters.get());
        u64::try_from(bytes)
            .unwrap_or(u64::MAX)
            .saturating_mul(rate)
            / 1000
    }
}
