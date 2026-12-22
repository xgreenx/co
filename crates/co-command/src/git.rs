//! The git settings every company session runs with, which `.claude/settings.json` gives Claude Code as variables:
//! GitHub's credentials come from the App's helper alone, and an ssh remote of GitHub turns into https.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt;

use co_core::Env;
use co_core::company::{CHECKOUT, PROGRAM_REPOSITORY};

/// The variable that stops git asking at a terminal.
const TERMINAL_PROMPT: (&str, &str) = ("GIT_TERMINAL_PROMPT", "0");
/// The variables that set git's config, as git reads them: the count, then each key and value by its number.
const CONFIG_COUNT: &str = "GIT_CONFIG_COUNT";
const CONFIG_KEY: &str = "GIT_CONFIG_KEY_";
const CONFIG_VALUE: &str = "GIT_CONFIG_VALUE_";
/// The prefix every variable of these settings carries.
const CONFIG: &str = "GIT_CONFIG_";

/// git's config, as the variables a session runs with.
#[derive(Clone, Copy, Debug)]
pub struct GitSettings {
    /// Each setting's key and value, in the order git reads them.
    pub config: &'static [(GitKey, GitValue)],
}

/// The name of a git setting.
#[derive(Clone, Copy, Debug)]
pub enum GitKey {
    /// The name itself.
    Name(&'static str),
    /// The file included in a clone with a remote at the repository of co's own code: what stands before
    /// `owner/name` in the remote's address, and after it.
    ProgramClone(&'static str, &'static str),
}

impl fmt::Display for GitKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitKey::Name(name) => f.write_str(name),
            GitKey::ProgramClone(before, after) => {
                write!(
                    f,
                    "includeIf.hasconfig:remote.*.url:{before}{PROGRAM_REPOSITORY}{after}.path"
                )
            }
        }
    }
}

/// The value of a git setting.
#[derive(Clone, Copy, Debug)]
pub enum GitValue {
    /// The text itself.
    Text(&'static str),
    /// The command of the App's credential helper in the main checkout.
    AppHelper,
    /// The settings of a clone of co's own repository, in the main checkout: the address its commits carry and its
    /// hooks.
    ProgramConfig,
}

impl fmt::Display for GitValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitValue::Text(text) => f.write_str(text),
            GitValue::AppHelper => write!(f, "!\"$HOME/{CHECKOUT}/bin/gh-app\" git-credential"),
            GitValue::ProgramConfig => write!(f, "~/{CHECKOUT}/build/git-hooks/program/config"),
        }
    }
}

/// The first variable a session's environment gives otherwise than [`GitSettings::env`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The variable.
    pub name: String,
    /// Its value in the settings; none when they set no such variable.
    pub wanted: Option<String>,
}

impl GitSettings {
    /// The company's: no helper but the App's for github.com, which needs the repository's path, no ssh, and in a clone
    /// of co's own repository, which is public, its settings there.
    pub const SESSION: GitSettings = GitSettings {
        config: &[
            (GitKey::Name("credential.helper"), GitValue::Text("")),
            (
                GitKey::Name("credential.https://github.com.helper"),
                GitValue::AppHelper,
            ),
            (
                GitKey::Name("credential.https://github.com.useHttpPath"),
                GitValue::Text("true"),
            ),
            (
                GitKey::Name("url.https://github.com/.insteadOf"),
                GitValue::Text("git@github.com:"),
            ),
            (
                GitKey::Name("url.https://github.com/.insteadOf"),
                GitValue::Text("ssh://git@github.com/"),
            ),
            (GitKey::Name("protocol.ssh.allow"), GitValue::Text("never")),
            (GitKey::ProgramClone("**/", ""), GitValue::ProgramConfig),
            (GitKey::ProgramClone("**/", ".git"), GitValue::ProgramConfig),
            (GitKey::ProgramClone("git@github.com:", "*"), GitValue::ProgramConfig),
        ],
    };

    /// The settings as variables, `GIT_TERMINAL_PROMPT` with them.
    pub fn env(&self) -> BTreeMap<String, String> {
        let (prompt, off) = TERMINAL_PROMPT;
        let mut env = BTreeMap::from([
            (prompt.to_owned(), off.to_owned()),
            (CONFIG_COUNT.to_owned(), self.config.len().to_string()),
        ]);
        for (n, (key, value)) in self.config.iter().enumerate() {
            env.insert(format!("{CONFIG_KEY}{n}"), key.to_string());
            env.insert(format!("{CONFIG_VALUE}{n}"), value.to_string());
        }
        env
    }

    /// The first variable, by name, that `env` gives otherwise than these settings: one they set that `env` lacks or
    /// gives another value, or a `GIT_CONFIG_` variable they do not set.
    pub fn first_difference(&self, env: &Env) -> Option<Difference> {
        let wanted = self.env();
        let given = |name: &str| env.0.get(OsStr::new(name)).map(|v| v.to_string_lossy().into_owned());
        let extra = env
            .0
            .keys()
            .filter_map(|name| name.to_str())
            .filter(|name| name.starts_with(CONFIG) && !wanted.contains_key(*name))
            .map(|name| Difference {
                name: name.to_owned(),
                wanted: None,
            });
        let differs = wanted
            .iter()
            .filter(|(name, value)| given(name).as_ref() != Some(*value))
            .map(|(name, value)| Difference {
                name: name.clone(),
                wanted: Some(value.clone()),
            });
        differs.chain(extra).min_by(|a, b| a.name.cmp(&b.name))
    }
}

/// The variable and the `.claude/settings.json` entry that fixes it.
impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.wanted {
            Some(value) => write!(f, "{}: set .claude/settings.json's env entry to {value:?}", self.name),
            None => write!(f, "{}: remove it from .claude/settings.json's env", self.name),
        }
    }
}
