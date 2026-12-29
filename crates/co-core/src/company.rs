//! The company this co serves. It reads the settings once, at its start, from `<program>.toml` beside it. Without that
//! file it serves the company it was built with; the sample only where cargo built it. No flag, variable or current folder
//! names other settings.

use std::{
    collections::BTreeMap,
    env,
    fmt::{
        self,
        Debug,
        Display,
        Formatter,
    },
    fs,
    io,
    ops::Deref,
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
};

use serde::{
    Deserialize,
    Deserializer,
};
use thiserror::Error;
use toml::{
    de::Error as TomlError,
    value::Datetime,
};

use self::place::Rows;
pub use self::{
    place::{
        Either,
        Place,
    },
    session::NoVariable,
};
use crate::{
    DefaultBranch,
    IfThere as _,
    NamedBy,
    Repo,
    text::Hex as _,
};

mod place;
mod session;

/// The settings this program was built with.
const BUILT_IN: &str = include_str!(env!("CO_SETTINGS"));
/// The folder of tables that belongs to them.
const BUILT_IN_TABLES: &str = env!("CO_BUILD");
/// The company this program serves.
static HERE: LazyLock<Result<Here, SettingsError>> = LazyLock::new(|| {
    let program = running().map_err(SettingsError::Program)?;
    Here::of(&program)
});

/// The program that runs, by the path no link stands in.
pub(crate) fn running() -> io::Result<PathBuf> {
    env::current_exe().and_then(fs::canonicalize)
}

/// The company's own repository, as `owner/name`: on GitHub where the settings name one there ([`remote`]), else
/// `this.computer/` and the name of the main checkout's folder, which nobody can hold there.
pub static REPOSITORY: Setting = Setting(|settings| &settings.repository);
/// What a company's main branch is called where its settings name none: `co init` calls it so.
pub const USUAL_MAIN: &str = "main";
/// The main branch of that repository.
pub static MAIN: Setting = Setting(|settings| &settings.main);
/// The same in a checkout of it, and at origin itself, by its full name.
pub static LOCAL_MAIN: Setting = Setting(|settings| &settings.local_main);
/// The same of origin as last fetched, by its full name: git reads `origin/<its name>` as a tag or a local branch first.
pub static ORIGIN_MAIN: Setting = Setting(|settings| &settings.origin_main);
/// The repository that holds co's own code, as `owner/name`.
pub static PROGRAM_REPOSITORY: Setting = Setting(|settings| &settings.program_repository);
/// The repositories strangers read, as `owner/name`: that of co's own code, but for the company's own, and those the
/// settings add.
pub static PUBLIC_REPOSITORIES: SettingList =
    SettingList(|settings| &settings.public_repositories);
/// The owner, as co prints it.
pub static OWNER: Setting = Setting(|settings| &settings.owner);
/// The owner's name in lower case, which older rows hold for [`OWNER_WORD`].
pub static OWNER_NAME_WORD: Setting = Setting(|settings| &settings.owner_name_word);
/// The owner's members panel, as a message's sender.
pub static PANEL: Setting = Setting(|settings| &settings.panel);
/// The owner's GitHub login; none in a company that names none: nothing on GitHub is the owner's word there.
pub static OWNER_LOGIN: Part = Part(|settings| settings.owner_login.as_deref());
/// The App's login as `gh pr view` gives it; none without an App.
pub static APP_LOGIN: Part = Part(|settings| settings.app_login.as_deref());
/// The App's login as the REST API gives it; none without an App.
pub static BOT_LOGIN: Part = Part(|settings| settings.bot_login.as_deref());
/// Since when agents post as the App and not under the owner's login; none without an App.
pub static APP_SINCE: Part = Part(|settings| settings.app_since.as_deref());
/// The company's other accounts on GitHub, a person's as `acme`, an app's as `acme[bot]`.
pub static LOGINS: SettingList = SettingList(|settings| &settings.logins);
/// The company's main checkout, under the home folder.
pub static CHECKOUT: Setting = Setting(|settings| &settings.checkout);
/// The members' work folders, under the home folder.
pub static WORK: Setting = Setting(|settings| &settings.work);
/// The program co starts as Claude Code: a name on the PATH, or a path under the home folder.
pub static CLAUDE_PROGRAM: Setting = Setting(|settings| &settings.claude_program);
/// The model a woken member's session runs on.
pub static WAKE_MODEL: Setting = Setting(|settings| &settings.wake_model);
/// The model of a helper that reads, sums up and looks things up.
pub static READ_MODEL: Setting = Setting(|settings| &settings.read_model);
/// The model of a helper for a plain search.
pub static SEARCH_MODEL: Setting = Setting(|settings| &settings.search_model);
/// The model of the judge of a reply.
pub static JUDGE_MODEL: Setting = Setting(|settings| &settings.judge_model);
/// What the label of each launchd job starts with.
pub static LAUNCHD_PREFIX: Setting = Setting(|settings| &settings.launchd_prefix);
/// The label of the issues the board lists as blocking.
pub static BLOCKING_LABEL: Setting = Setting(|settings| &settings.blocking_label);
/// The title of the daily alert summary.
pub static DAILY_ALERT: Setting = Setting(|settings| &settings.daily_alert);
/// The task whose folder holds the counted history of token use.
pub static USAGE_HISTORY_TASK: Setting = Setting(|settings| &settings.usage_history_task);
/// The GitHub accounts whose repositories the board reads.
pub static BOARD_ACCOUNTS: SettingList = SettingList(|settings| &settings.board_accounts);
/// Their repositories that only tests use, which the board leaves out.
pub static BOARD_FIXTURES: SettingList = SettingList(|settings| &settings.board_fixtures);

/// The owner in approvals.toml, in routing.toml and as a blocker's addressee.
pub const OWNER_WORD: &str = "owner";

/// Why a program does not know the company it serves.
#[derive(Debug, Error)]
pub enum SettingsError {
    /// Its own path is unknown.
    #[error("this program's own path is unknown: {0}")]
    Program(#[source] io::Error),
    /// No settings file beside the program.
    #[error("no settings yet: no file {} beside {}", .0.file_name().unwrap_or_default().display(), .0.with_extension("").display())]
    Missing(PathBuf),
    /// The file beside it cannot be read.
    #[error("{} is unreadable: {source}", .file.display())]
    Unread {
        /// The file.
        file: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The settings are no company's: a key is unknown, one is missing, or a value has the wrong form.
    #[error("{} does not read: {source}", .file.display())]
    Unparsed {
        /// The file.
        file: PathBuf,
        /// Why.
        source: Box<TomlError>,
    },
    /// A variable of `[claude] env` is none that a company sets. The error of the file's reader would show its line, and
    /// so the value.
    #[error("{} does not read: {source}", .file.display())]
    Variable {
        /// The file.
        file: PathBuf,
        /// Why.
        source: NoVariable,
    },
    /// A `[[repository]]` has the name of the company's own repository.
    #[error("{} does not read: `[[repository]]` names {repo}, the company's own repository", .file.display())]
    Taken {
        /// The file.
        file: PathBuf,
        /// The name.
        repo: Repo,
    },
    /// The file beside it holds the sample's settings, whose owner is no word of a company's store.
    #[error("{} holds the sample's settings and no company's", .0.display())]
    Sample(PathBuf),
}

/// What a program knows of the company it serves.
#[derive(Debug)]
struct Here {
    settings: Settings,
    /// The folder of its tables.
    tables: PathBuf,
    /// The build its name holds.
    build: Option<String>,
}

impl Here {
    /// The company of `program`, a path without links.
    fn of(program: &Path) -> Result<Here, SettingsError> {
        let build = Here::build(program);
        let file = Settings::beside(program);
        let (settings, tables) = match fs::read_to_string(&file).if_there() {
            Ok(Some(text)) => {
                let settings = Settings::read(&file, &text)?;
                if settings.sample {
                    return Err(SettingsError::Sample(file));
                }
                let folder = program.parent().and_then(Path::parent).unwrap_or(program);
                (settings, folder.join("build"))
            }
            Ok(None) => {
                let settings = Settings::read(Path::new(env!("CO_SETTINGS")), BUILT_IN)?;
                // A developer's or a test's program lies where cargo put it, or its copy has a note of that place, which
                // may be cleared by now.
                let output = Path::new(env!("CO_OUTPUT"));
                let as_built = fs::canonicalize(output)
                    .is_ok_and(|output| program.starts_with(output))
                    || fs::read_to_string(Settings::made_note(program))
                        .is_ok_and(|made| Path::new(&made).starts_with(output));
                if settings.sample && !as_built {
                    return Err(SettingsError::Missing(file));
                }
                (settings, PathBuf::from(BUILT_IN_TABLES))
            }
            Err(source) => return Err(SettingsError::Unread { file, source }),
        };
        Ok(Here {
            settings,
            tables,
            build,
        })
    }

    /// The build in the name of a program that `co update` installed, `co-<build>`.
    fn build(program: &Path) -> Option<String> {
        let build = program.file_name()?.to_str()?.strip_prefix("co-")?;
        ((40..=64).contains(&build.len()) && build.is_hex()).then(|| build.to_owned())
    }

    fn get() -> &'static Here {
        match &*HERE {
            Ok(here) => here,
            Err(e) => {
                unreachable!("`Settings::check` refuses such a program at its start: {e}")
            }
        }
    }
}

/// Whether the settings name the company's repository on GitHub. Without one its main branch and its task store stand in the
/// main checkout alone, and nothing is fetched or pushed, whatever remotes git knows there.
pub fn remote() -> bool {
    Here::get().settings.remote
}

/// The company's main branch in the main checkout, by its full name: origin's as last fetched, else the checkout's own.
pub fn main_ref() -> &'static str {
    match remote() {
        true => &ORIGIN_MAIN,
        false => &LOCAL_MAIN,
    }
}

/// What a fetch of the company's main branch from its address is told to write.
pub fn main_fetched() -> String {
    format!("+{LOCAL_MAIN}:{ORIGIN_MAIN}")
}

impl Repo {
    /// The name of the default branch as the settings have it: of the company's own repository, and of each that stands on
    /// this computer; none for any other.
    pub fn settled_branch(&self) -> Option<&'static str> {
        let place = places().iter().find(|place| place.repo == *self);
        place
            .map(|place| place.main.as_str())
            .or_else(|| (self.as_str() == REPOSITORY).then_some(&*MAIN))
    }
}

/// The repositories whose reviewed changes co merges itself: the company's own where the settings name none on GitHub, and
/// each `[[repository]]`.
pub fn places() -> &'static [Place] {
    &Here::get().settings.places
}

/// The folder of the company's tables.
pub(crate) fn tables() -> &'static Path {
    &Here::get().tables
}

/// The build of this program; none for one that `co update` did not install.
pub(crate) fn build() -> Option<&'static str> {
    Here::get().build.as_deref()
}

/// The variables that a claude which signs in as the user starts with, as the settings write them.
pub fn claude_env() -> &'static BTreeMap<String, String> {
    &Here::get().settings.claude_env
}

/// The settings, each in the form co uses.
#[derive(Debug)]
pub struct Settings {
    sample: bool,
    /// Whether `repository` is one on GitHub.
    pub remote: bool,
    /// The company's own repository, as `owner/name` in small letters.
    pub repository: String,
    /// The main branch of `repository`.
    pub main: String,
    /// Whether a line names it; without one it is [`USUAL_MAIN`].
    pub names_main: bool,
    local_main: String,
    origin_main: String,
    /// The repositories that stand on this computer alone.
    pub places: Vec<Place>,
    /// The repository of co's own code, as `owner/name`.
    pub program_repository: String,
    /// The repositories that strangers read.
    pub public_repositories: Vec<&'static str>,
    owner: String,
    owner_name_word: String,
    panel: String,
    /// The owner's GitHub login; none where the settings name none.
    pub owner_login: Option<String>,
    app_login: Option<String>,
    bot_login: Option<String>,
    app_since: Option<String>,
    logins: Vec<&'static str>,
    /// The main checkout, below the home.
    pub checkout: String,
    /// The folder of the members' clones, below the home.
    pub work: String,
    /// The address the owner's commits carry in the clones of the repositories strangers read; none where the settings
    /// name none, as before co laid the clones' settings.
    pub email: Option<String>,
    claude_program: String,
    /// The variables of `env` under `[claude]`, as written.
    pub claude_env: BTreeMap<String, String>,
    wake_model: String,
    read_model: String,
    search_model: String,
    judge_model: String,
    launchd_prefix: String,
    blocking_label: String,
    daily_alert: String,
    usage_history_task: String,
    board_accounts: Vec<&'static str>,
    board_fixtures: Vec<&'static str>,
}

impl Settings {
    /// Each key of `models` under `[claude]`, with the model it names.
    pub fn models(&self) -> [(&'static str, &str); 4] {
        [
            ("wake", &self.wake_model),
            ("read", &self.read_model),
            ("search", &self.search_model),
            ("judge", &self.judge_model),
        ]
    }

    /// Reads the settings: why this program does not know its company, which a caller asks before it uses the first.
    pub fn check() -> Result<(), &'static SettingsError> {
        HERE.as_ref().map(drop)
    }

    /// Whether these are the sample's settings and no company's.
    pub fn sample() -> bool {
        Here::get().settings.sample
    }

    /// The file beside `program` that holds its settings.
    pub fn beside(program: &Path) -> PathBuf {
        program.with_added_extension("toml")
    }

    /// The note beside a copy of a built `program` that holds the path where cargo put it.
    pub fn made_note(program: &Path) -> PathBuf {
        program.with_added_extension("built")
    }

    /// The settings in `text`, which `file` holds.
    pub fn read(file: &Path, text: &str) -> Result<Settings, SettingsError> {
        let document: Document =
            toml::from_str(text).map_err(|source| SettingsError::Unparsed {
                file: file.to_owned(),
                source: Box::new(source),
            })?;
        for (name, value) in &document.claude.env {
            session::admits(name, value).map_err(|source| SettingsError::Variable {
                file: file.to_owned(),
                source,
            })?;
        }
        let own = &document.name();
        if let Some(taken) = document
            .repository
            .0
            .iter()
            .find(|one| one.repo.as_str().eq_ignore_ascii_case(own))
        {
            return Err(SettingsError::Taken {
                file: file.to_owned(),
                repo: taken.repo.clone(),
            });
        }
        Ok(document.into())
    }
}

impl From<Document> for Settings {
    fn from(file: Document) -> Settings {
        let word = file.owner.name.0.to_lowercase();
        let app = file.app.as_ref().map(|app| app.login.0.clone());
        // GitHub takes a name in any letters, and a [`Repo`] holds it in small ones.
        let repository = file.name().to_ascii_lowercase();
        let program = file.company.program;
        let mut public = file.company.public;
        let known = |repo: &Text| repo.0.eq_ignore_ascii_case(&program.0);
        let own = file.company.repository;
        let names_main = file.company.main.is_some();
        let main = file
            .company
            .main
            .map_or_else(|| USUAL_MAIN.to_owned(), |main| main.0);
        let full = |by| {
            let name = main.clone();
            DefaultBranch { name, by }.in_clone()
        };
        let (local_main, origin_main) = (full(NamedBy::Settings), full(NamedBy::GitHub));
        let alone = own.is_none().then(|| repository.parse().ok()).flatten();
        let alone = alone.map(|repo| Place {
            repo,
            checkout: file.folders.checkout.0.clone(),
            main: main.clone(),
        });
        if !own.as_ref().is_some_and(known) && !public.iter().any(known) {
            public.push(Text(program.0.clone()));
        }
        // Read once, these texts live as long as the program.
        let texts =
            |list: Vec<Text>| list.into_iter().map(|text| &*text.0.leak()).collect();
        Settings {
            sample: file.sample,
            remote: own.is_some(),
            repository,
            main,
            names_main,
            local_main,
            origin_main,
            places: alone.into_iter().chain(file.repository.0).collect(),
            program_repository: program.0.to_ascii_lowercase(),
            public_repositories: texts(public),
            owner: file.owner.name.0,
            panel: format!("{word}-panel"),
            owner_name_word: word,
            owner_login: file.owner.login.map(|login| login.0),
            app_login: app.as_ref().map(|app| format!("app/{app}")),
            bot_login: app.as_ref().map(|app| format!("{app}[bot]")),
            app_since: file.app.map(|app| app.since.0),
            logins: texts(file.company.logins),
            checkout: file.folders.checkout.0,
            work: file.folders.work.0,
            email: file.owner.email.map(|email| email.0),
            claude_program: file.claude.program.0,
            claude_env: file.claude.env,
            wake_model: file.claude.models.wake.0,
            read_model: file.claude.models.read.0,
            search_model: file.claude.models.search.0,
            judge_model: file.claude.models.judge.0,
            launchd_prefix: file.launchd.prefix.0,
            blocking_label: file.board.blocking.0,
            daily_alert: file.alerts.daily.0,
            usage_history_task: file.usage.history_task.0,
            board_accounts: texts(file.board.accounts),
            board_fixtures: texts(file.board.fixtures),
        }
    }
}

/// One text of the settings: it reads, compares and prints as that text.
pub struct Setting(fn(&Settings) -> &str);

impl Deref for Setting {
    type Target = str;

    fn deref(&self) -> &str {
        (self.0)(&Here::get().settings)
    }
}

impl Display for Setting {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(&**self, f)
    }
}

impl Debug for Setting {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(&**self, f)
    }
}

impl PartialEq<Setting> for str {
    fn eq(&self, setting: &Setting) -> bool {
        *self == **setting
    }
}

impl PartialEq<Setting> for &str {
    fn eq(&self, setting: &Setting) -> bool {
        **self == **setting
    }
}

impl PartialEq<Setting> for String {
    fn eq(&self, setting: &Setting) -> bool {
        **self == **setting
    }
}

/// One text of the settings that belongs to a part of the company: none where the settings leave its table out, and the
/// part is not there.
pub struct Part(fn(&Settings) -> Option<&str>);

impl Part {
    /// Its text; none where the part is not there.
    pub fn get(&self) -> Option<&'static str> {
        (self.0)(&Here::get().settings)
    }
}

impl PartialEq<Part> for str {
    fn eq(&self, part: &Part) -> bool {
        part.get() == Some(self)
    }
}

impl PartialEq<Part> for &str {
    fn eq(&self, part: &Part) -> bool {
        part.get() == Some(*self)
    }
}

impl PartialEq<Part> for String {
    fn eq(&self, part: &Part) -> bool {
        part.get() == Some(self.as_str())
    }
}

/// One list of the settings.
pub struct SettingList(fn(&Settings) -> &[&'static str]);

impl Deref for SettingList {
    type Target = [&'static str];

    fn deref(&self) -> &[&'static str] {
        (self.0)(&Here::get().settings)
    }
}

/// A value of the settings that holds text.
#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Text(String);

/// A text that is no value of a setting.
#[derive(Debug, Error)]
#[error("a setting is empty or has space around it")]
struct NoText;

impl TryFrom<String> for Text {
    type Error = NoText;

    fn try_from(text: String) -> Result<Text, NoText> {
        match text.trim() == text && !text.is_empty() {
            true => Ok(Text(text)),
            false => Err(NoText),
        }
    }
}

/// A moment of the settings, to the second, in the form co writes a time.
#[derive(Deserialize)]
#[serde(try_from = "Datetime")]
struct Since(String);

/// A date or a time that is no moment of a setting.
#[derive(Debug, Error)]
#[error(
    "a moment is a date, a time to the second and an offset, such as 2026-01-31T00:00:00Z"
)]
struct NoMoment;

impl TryFrom<Datetime> for Since {
    type Error = NoMoment;

    fn try_from(moment: Datetime) -> Result<Since, NoMoment> {
        match (moment.date, moment.time, moment.offset) {
            (Some(_), Some(time), Some(_)) if time.nanosecond == 0 => {
                Ok(Since(moment.to_string().replace('Z', "+00:00")))
            }
            _ => Err(NoMoment),
        }
    }
}

/// The settings file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(default)]
    sample: bool,
    company: Company,
    /// The projects that stand on this computer alone.
    #[serde(default)]
    repository: Rows,
    owner: Owner,
    /// The GitHub App that agents post as; none where they post under the owner's login.
    app: Option<App>,
    folders: Folders,
    claude: Claude,
    /// The names of the launchd jobs that keep co's programs running; a name of its own where it is left out.
    #[serde(default)]
    launchd: Launchd,
    /// The board of the owner's repositories; an empty one where it is left out.
    #[serde(default)]
    board: Board,
    alerts: Alerts,
    usage: Usage,
}

impl Document {
    /// The name of the company's own repository.
    fn name(&self) -> String {
        let named = self.company.repository.as_ref();
        named.map_or_else(|| self.folders.local(), |own| own.0.clone())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Company {
    /// None in a company without a repository on GitHub.
    #[serde(default)]
    repository: Option<Text>,
    /// Its main branch, [`USUAL_MAIN`] where it is left out.
    #[serde(default)]
    main: Option<Text>,
    program: Text,
    #[serde(default)]
    public: Vec<Text>,
    /// Whose requests are looked after as the company's own, beside the owner's and the App's.
    #[serde(default)]
    logins: Vec<Text>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    name: Text,
    /// None in a company whose owner has no account at GitHub.
    #[serde(default)]
    login: Option<Text>,
    #[serde(default)]
    email: Option<Text>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    login: Text,
    since: Since,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Folders {
    checkout: Text,
    work: Text,
}

impl Folders {
    /// The name of a company's repository that stands on no server: `this.computer/company` for the checkout
    /// `work/company`. No login at GitHub holds a dot, so no request, event or merge there is ever this repository's. It
    /// comes from the settings alone, so that a folder moved on the disk renames nothing.
    fn local(&self) -> String {
        let last = self.checkout.0.rsplit('/').find(|part| !part.is_empty());
        Place::named(last.unwrap_or_default())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claude {
    program: Text,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    models: Models,
}

/// The model of each kind of claude that co starts: `models` under `[claude]`, each key with its default.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Models {
    /// A member's session that co wakes.
    wake: Text,
    /// A helper that reads, sums up and looks things up.
    read: Text,
    /// A helper for a plain search.
    search: Text,
    /// The judge of a reply.
    judge: Text,
}

impl Default for Models {
    fn default() -> Models {
        let text = |model: &str| Text(model.to_owned());
        Models {
            wake: text("claude-opus-5-6"),
            read: text("claude-sonnet-5-5"),
            search: text("claude-haiku-5-5"),
            judge: text("claude-opus-5-6"),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Launchd {
    prefix: Text,
}

impl Default for Launchd {
    /// The jobs' names where the settings give none: no job runs under them until one is installed.
    fn default() -> Launchd {
        Launchd {
            prefix: Text("co".to_owned()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Board {
    #[serde(default)]
    accounts: Vec<Text>,
    #[serde(default)]
    fixtures: Vec<Text>,
    #[serde(default = "Board::blocking")]
    blocking: Text,
}

impl Default for Board {
    fn default() -> Board {
        Board {
            accounts: Vec::new(),
            fixtures: Vec::new(),
            blocking: Board::blocking(),
        }
    }
}

impl Board {
    /// The label where the settings name none.
    fn blocking() -> Text {
        Text("blocking".to_owned())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Alerts {
    daily: Text,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Usage {
    history_task: Text,
}

/// A stored role or owner, with [`OWNER_NAME_WORD`] read as [`OWNER_WORD`].
pub(crate) fn read_role_or_owner<'de, D: Deserializer<'de>>(
    from: D,
) -> Result<String, D::Error> {
    let word = String::deserialize(from)?;
    Ok(match word == OWNER_NAME_WORD {
        true => OWNER_WORD.to_owned(),
        false => word,
    })
}
