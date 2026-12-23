//! Compiles the company's settings in: the file `CO_SETTINGS` names becomes the constants of
//! `co_core::company`. The folder `CO_BUILD` names is the one `Build::compiled` reads.

use std::env;
use std::error::Error;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

use serde::Deserialize;
use toml::value::Datetime;

/// A value of the settings that holds text.
#[derive(Deserialize)]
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
#[derive(Deserialize)]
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Company {
    repository: Text,
    program: Text,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    name: Text,
    login: Text,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claude {
    program: Text,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Launchd {
    prefix: Text,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Board {
    accounts: Vec<Text>,
    fixtures: Vec<Text>,
    #[serde(default = "Board::blocking")]
    blocking: Text,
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

impl Settings {
    /// The constants, as Rust source.
    fn source(&self) -> Result<String, std::fmt::Error> {
        let mut out = String::new();
        writeln!(
            out,
            "/// Whether these are the sample's settings and no company's.\npub const SAMPLE: bool = {};",
            self.sample
        )?;
        let app = &self.app.login.0;
        let texts = [
            (
                "REPOSITORY",
                "The company's own repository, as `owner/name`.",
                self.company.repository.0.clone(),
            ),
            (
                "PROGRAM_REPOSITORY",
                "The repository that holds co's own code, as `owner/name`.",
                self.company.program.0.clone(),
            ),
            ("OWNER", "The owner, as co prints it.", self.owner.name.0.clone()),
            (
                "OWNER_NAME_WORD",
                "The owner's name in lower case, which older rows hold for [`OWNER_WORD`].",
                self.owner.name.0.to_lowercase(),
            ),
            (
                "PANEL",
                "The owner's members panel, as a message's sender.",
                format!("{}-panel", self.owner.name.0.to_lowercase()),
            ),
            ("OWNER_LOGIN", "The owner's GitHub login.", self.owner.login.0.clone()),
            (
                "APP_LOGIN",
                "The App's login as `gh pr view` gives it.",
                format!("app/{app}"),
            ),
            (
                "BOT_LOGIN",
                "The App's login as the REST API gives it.",
                format!("{app}[bot]"),
            ),
            (
                "APP_SINCE",
                "Since when agents post as the App and not under the owner's login.",
                self.app.since.0.clone(),
            ),
            (
                "CHECKOUT",
                "The company's main checkout, under the home folder.",
                self.folders.checkout.0.clone(),
            ),
            (
                "WORK",
                "The members' work folders, under the home folder.",
                self.folders.work.0.clone(),
            ),
            (
                "CLAUDE_PROGRAM",
                "The program co starts as Claude Code: a name on the PATH, or a path under the home folder.",
                self.claude.program.0.clone(),
            ),
            (
                "LAUNCHD_PREFIX",
                "What the label of each launchd job starts with.",
                self.launchd.prefix.0.clone(),
            ),
            (
                "BLOCKING_LABEL",
                "The label of the issues the board lists as blocking.",
                self.board.blocking.0.clone(),
            ),
            (
                "DAILY_ALERT",
                "The title of the daily alert summary.",
                self.alerts.daily.0.clone(),
            ),
            (
                "USAGE_HISTORY_TASK",
                "The task whose folder holds the counted history of token use.",
                self.usage.history_task.0.clone(),
            ),
        ];
        for (name, doc, value) in texts {
            writeln!(out, "/// {doc}\npub const {name}: &str = {value:?};")?;
        }
        let lists = [
            (
                "BOARD_ACCOUNTS",
                "The GitHub accounts whose repositories the board reads.",
                &self.board.accounts,
            ),
            (
                "BOARD_FIXTURES",
                "Their repositories that only tests use, which the board leaves out.",
                &self.board.fixtures,
            ),
        ];
        for (name, doc, values) in lists {
            let values: Vec<&str> = values.iter().map(|value| value.0.as_str()).collect();
            writeln!(out, "/// {doc}\npub const {name}: &[&str] = &{values:?};")?;
        }
        Ok(out)
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-env-changed=CO_SETTINGS");
    let file = env::var_os("CO_SETTINGS").ok_or(
        "CO_SETTINGS names no settings file: run cargo in build/rust, whose .cargo/config.toml names the sample",
    )?;
    let file = PathBuf::from(file);
    println!("cargo::rerun-if-changed={}", file.display());
    let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let settings: Settings = toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    println!("cargo::rerun-if-env-changed=CO_BUILD");
    let build = env::var_os("CO_BUILD")
        .map(PathBuf::from)
        .ok_or("CO_BUILD names no folder of tables: run cargo in build/rust, whose .cargo/config.toml names one")?;
    let build = fs::canonicalize(&build).map_err(|e| format!("{}: {e}", build.display()))?;
    println!("cargo::rustc-env=CO_BUILD={}", build.display());
    let out = env::var_os("OUT_DIR").ok_or("no OUT_DIR")?;
    fs::write(PathBuf::from(out).join("company.rs"), settings.source()?)?;
    Ok(())
}
