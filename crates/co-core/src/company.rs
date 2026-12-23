//! The company this co serves. A program built with `CO_SETTINGS` holds its settings; any other reads them from the file
//! that `co update` wrote beside it, once, before it runs a command. No variable, argument or current folder names them.

use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::Deserialize;
use toml::value::Datetime;

/// The settings this program was built with; empty in one built for every company.
const BUILT_IN: &str = include_str!(env!("CO_SETTINGS"));
/// The folder of tables that belongs to them.
const TABLES: &str = env!("CO_BUILD");
/// The length of the id in the name of a program `co update` installed, `co-<id>`.
const ID: usize = 64;
/// The company this program serves.
static HERE: LazyLock<Result<Here, SettingsError>> = LazyLock::new(Here::look);

/// The company's own repository, as `owner/name`.
pub const REPOSITORY: Setting = Setting(|settings| &settings.repository);
/// The repository that holds co's own code, as `owner/name`.
pub const PROGRAM_REPOSITORY: Setting = Setting(|settings| &settings.program_repository);
/// The owner, as co prints it.
pub const OWNER: Setting = Setting(|settings| &settings.owner);
/// The owner's members panel, as a message's sender.
pub const PANEL: Setting = Setting(|settings| &settings.panel);
/// The owner in stored rows, in approvals.toml and in arguments.
pub const OWNER_WORD: Setting = Setting(|settings| &settings.owner_word);
/// The owner's GitHub login.
pub const OWNER_LOGIN: Setting = Setting(|settings| &settings.owner_login);
/// The App's login as `gh pr view` gives it.
pub const APP_LOGIN: Setting = Setting(|settings| &settings.app_login);
/// The App's login as the REST API gives it.
pub const BOT_LOGIN: Setting = Setting(|settings| &settings.bot_login);
/// Since when agents post as the App and not under the owner's login.
pub const APP_SINCE: Setting = Setting(|settings| &settings.app_since);
/// The company's main checkout, under the home folder.
pub const CHECKOUT: Setting = Setting(|settings| &settings.checkout);
/// The members' work folders, under the home folder.
pub const WORK: Setting = Setting(|settings| &settings.work);
/// The program co starts as Claude Code: a name on the PATH, or a path under the home folder.
pub const CLAUDE_PROGRAM: Setting = Setting(|settings| &settings.claude_program);
/// What the label of each launchd job starts with.
pub const LAUNCHD_PREFIX: Setting = Setting(|settings| &settings.launchd_prefix);
/// The title of the daily alert summary.
pub const DAILY_ALERT: Setting = Setting(|settings| &settings.daily_alert);
/// The task whose folder holds the counted history of token use.
pub const USAGE_HISTORY_TASK: Setting = Setting(|settings| &settings.usage_history_task);
/// The GitHub accounts whose repositories the board reads.
pub const BOARD_ACCOUNTS: SettingList = SettingList(|settings| &settings.board_accounts);
/// Their repositories that only tests use, which the board leaves out.
pub const BOARD_FIXTURES: SettingList = SettingList(|settings| &settings.board_fixtures);

/// Why a program does not know its company.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// Its own path is unknown.
    #[error("this program's own path is unknown: {0}")]
    Program(#[source] io::Error),
    /// It holds no settings and no file beside it does.
    #[error("no settings beside this program: {} is unreadable: {source}; `co update` writes it", .file.display())]
    Unread {
        /// The file.
        file: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The settings do not parse.
    #[error("{} does not parse: {source}", .file.display())]
    Unparsed {
        /// The file.
        file: PathBuf,
        /// Why.
        source: Box<toml::de::Error>,
    },
    /// An installed program with the sample's settings, which would read a company's rows wrongly.
    #[error("{} holds the sample's settings, and no installed co serves the sample", .0.display())]
    Sample(PathBuf),
}

/// What a program knows of the company it serves.
struct Here {
    settings: Settings,
    /// The folder of its tables.
    build: PathBuf,
    /// The id in the program's name; none for one that `co update` did not install.
    id: Option<String>,
}

impl Here {
    fn look() -> Result<Here, SettingsError> {
        let program = env::current_exe()
            .and_then(fs::canonicalize)
            .map_err(SettingsError::Program)?;
        let id = program
            .file_name()
            .and_then(|name| name.to_str()?.strip_prefix("co-"))
            .filter(|id| id.len() == ID && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(str::to_owned);
        let (file, text, build) = match BUILT_IN.is_empty() {
            false => (env!("CO_SETTINGS").into(), BUILT_IN.to_owned(), PathBuf::from(TABLES)),
            true => {
                let file = Settings::beside(&program);
                let text = fs::read_to_string(&file).map_err(|source| SettingsError::Unread {
                    file: file.clone(),
                    source,
                })?;
                let folder = program.parent().and_then(Path::parent).unwrap_or(&program);
                (file, text, folder.join("build"))
            }
        };
        let document: Document = toml::from_str(&text).map_err(|source| SettingsError::Unparsed {
            file: file.clone(),
            source: Box::new(source),
        })?;
        if document.sample && id.is_some() {
            return Err(SettingsError::Sample(file));
        }
        Ok(Here {
            settings: document.into(),
            build,
            id,
        })
    }

    fn get() -> &'static Here {
        HERE.as_ref().expect("a program asks `Settings::check` first")
    }
}

/// The folder of the company's tables.
pub(crate) fn tables() -> &'static Path {
    &Here::get().build
}

/// The id of this program among those `co update` installed; none for another build.
pub(crate) fn id() -> Option<&'static str> {
    Here::get().id.as_deref()
}

/// The settings, each as co uses it.
#[derive(Debug)]
pub struct Settings {
    sample: bool,
    repository: String,
    program_repository: String,
    owner: String,
    panel: String,
    owner_word: String,
    owner_login: String,
    app_login: String,
    bot_login: String,
    app_since: String,
    checkout: String,
    work: String,
    claude_program: String,
    launchd_prefix: String,
    daily_alert: String,
    usage_history_task: String,
    board_accounts: Vec<&'static str>,
    board_fixtures: Vec<&'static str>,
}

impl Settings {
    /// Why this program does not know its company; one asks before it uses the first setting.
    pub fn check() -> Result<(), &'static SettingsError> {
        HERE.as_ref().map(drop)
    }

    /// The file that holds the settings of the installed program `program`.
    pub fn beside(program: &Path) -> PathBuf {
        let mut name = program.as_os_str().to_owned();
        name.push(".toml");
        name.into()
    }

    /// Whether these are the sample's settings and no company's.
    pub fn sample() -> bool {
        Settings::here().sample
    }

    fn here() -> &'static Settings {
        &Here::get().settings
    }
}

impl From<Document> for Settings {
    fn from(file: Document) -> Settings {
        let word = file.owner.name.0.to_lowercase();
        let app = &file.app.login.0;
        // Read once, the texts live as long as the program.
        let texts = |list: Vec<Text>| list.into_iter().map(|text| &*text.0.leak()).collect();
        Settings {
            sample: file.sample,
            repository: file.company.repository.0,
            program_repository: file.company.program.0,
            owner: file.owner.name.0,
            panel: format!("{word}-panel"),
            owner_word: word,
            owner_login: file.owner.login.0,
            app_login: format!("app/{app}"),
            bot_login: format!("{app}[bot]"),
            app_since: file.app.since.0,
            checkout: file.folders.checkout.0,
            work: file.folders.work.0,
            claude_program: file.claude.program.0,
            launchd_prefix: file.launchd.prefix.0,
            daily_alert: file.alerts.daily.0,
            usage_history_task: file.usage.history_task.0,
            board_accounts: texts(file.board.accounts),
            board_fixtures: texts(file.board.fixtures),
        }
    }
}

/// One text of the settings, printed as it stands there.
#[derive(Clone, Copy)]
pub struct Setting(fn(&Settings) -> &String);

impl Setting {
    /// The text.
    pub fn text(self) -> &'static str {
        (self.0)(Settings::here())
    }
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.text())
    }
}

impl fmt::Debug for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.text(), f)
    }
}

/// One list of the settings.
#[derive(Clone, Copy)]
pub struct SettingList(fn(&Settings) -> &Vec<&'static str>);

impl SettingList {
    /// The texts.
    pub fn texts(self) -> &'static [&'static str] {
        (self.0)(Settings::here())
    }
}

/// A value of the settings that holds text.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
struct Text(String);

impl TryFrom<String> for Text {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Text, &'static str> {
        match text.trim() == text && !text.is_empty() {
            true => Ok(Text(text)),
            false => Err("a setting is empty or has space around it"),
        }
    }
}

/// A moment of the settings, to the second, in the form co writes a time.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Datetime")]
struct Since(String);

impl TryFrom<Datetime> for Since {
    type Error = &'static str;

    fn try_from(moment: Datetime) -> Result<Since, &'static str> {
        match (moment.date, moment.time, moment.offset) {
            (Some(_), Some(time), Some(_)) if time.nanosecond == 0 => {
                Ok(Since(moment.to_string().replace('Z', "+00:00")))
            }
            _ => Err("a moment is a date, a time to the second and an offset, such as 2026-01-31T00:00:00Z"),
        }
    }
}

/// The settings file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(default)]
    sample: bool,
    company: Company,
    owner: Owner,
    app: App,
    folders: Folders,
    claude: Claude,
    launchd: Launchd,
    board: Board,
    alerts: Alerts,
    usage: Usage,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Company {
    repository: Text,
    program: Text,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    name: Text,
    login: Text,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    login: Text,
    since: Since,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Folders {
    checkout: Text,
    work: Text,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Claude {
    program: Text,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Launchd {
    prefix: Text,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Board {
    accounts: Vec<Text>,
    fixtures: Vec<Text>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Alerts {
    daily: Text,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Usage {
    history_task: Text,
}
