//! The company this co serves: the settings in its build folder's `company.toml`, read once, when a command first asks for
//! one. No flag or variable changes them.

use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::Deserialize;
use toml::value::Datetime;

use crate::config::ConfigError;

/// The settings file, in the build folder.
const FILE: &str = "company.toml";
/// The build folder cargo names for its own builds, whose program stands in no company's checkout; empty in a build for
/// every company.
const CARGO: &str = env!("CO_BUILD");
/// The settings of the folder [`folder`] names.
static SETTINGS: LazyLock<Result<Settings, ConfigError>> = LazyLock::new(|| Settings::read(&folder()));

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

/// The build folder of the company this program serves: `build` beside the folder it stands in, as in a checkout whose
/// `bin` holds it, else the one cargo built it with.
pub(crate) fn folder() -> PathBuf {
    let beside = env::current_exe()
        .and_then(fs::canonicalize)
        .ok()
        .and_then(|program| Some(program.parent()?.parent()?.join("build")));
    match beside {
        Some(beside) if CARGO.is_empty() || beside.join(FILE).is_file() => beside,
        _ => PathBuf::from(CARGO),
    }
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
    /// Why the company's settings cannot be read; a program asks before it uses the first of them.
    pub fn check() -> Result<(), &'static ConfigError> {
        SETTINGS.as_ref().map(drop)
    }

    /// Whether these are the sample's settings and no company's.
    pub fn sample() -> bool {
        Settings::here().sample
    }

    fn here() -> &'static Settings {
        SETTINGS.as_ref().expect("a program asks `Settings::check` first")
    }

    fn read(folder: &Path) -> Result<Settings, ConfigError> {
        let path = folder.join(FILE);
        let name = path.display().to_string();
        let text = fs::read_to_string(&path).map_err(|source| ConfigError::Read {
            name: name.clone(),
            source,
        })?;
        let document: Document = toml::from_str(&text).map_err(|source| ConfigError::Toml {
            name,
            source: Box::new(source),
        })?;
        Ok(document.into())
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
