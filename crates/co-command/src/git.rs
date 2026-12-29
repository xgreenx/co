//! The git settings every company session runs with, which `.claude/settings.json` gives Claude Code as variables:
//! GitHub's credentials come from the App's helper alone, and an ssh remote of GitHub turns into https. Beside them, the
//! shim that stands before git.

mod call;
mod push;
mod shim;
mod ssh;

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fmt,
};

use co_core::{
    Env,
    company::{
        CHECKOUT,
        PUBLIC_REPOSITORIES,
    },
};
use co_store::publish::{
    CONFIG_COUNT,
    CONFIG_KEY,
    CONFIG_VALUE,
};

pub use call::{
    GitCall,
    SignIn,
};
pub use push::{
    Pinned,
    PushWords,
    Sent,
    Would,
};
pub use shim::{
    GitShim,
    GitShimError,
};
pub use ssh::{
    Places,
    Projects,
    SshAddress,
    SshCheck,
    SshError,
    SshOrigins,
};

/// The variable that stops git asking at a terminal.
const TERMINAL_PROMPT: (&str, &str) = ("GIT_TERMINAL_PROMPT", "0");
/// The prefix every variable of these settings carries.
const CONFIG: &str = "GIT_CONFIG_";

/// git's config, as the variables a session runs with.
#[derive(Clone, Copy, Debug)]
pub struct GitSettings {
    /// Each setting's key and value, in the order git reads them.
    pub config: &'static [(&'static str, GitValue)],
}

/// The value of a git setting.
#[derive(Clone, Copy, Debug)]
pub enum GitValue {
    /// The text itself.
    Text(&'static str),
    /// The command of the App's credential helper in the main checkout.
    AppHelper,
    /// The file of [`PublicClones`] in the main checkout.
    PublicClones,
}

impl fmt::Display for GitValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitValue::Text(text) => f.write_str(text),
            GitValue::AppHelper => {
                write!(f, "!\"$HOME/{CHECKOUT}/bin/gh-app\" git-credential")
            }
            GitValue::PublicClones => {
                write!(f, "~/{CHECKOUT}/build/git-hooks/public.config")
            }
        }
    }
}

/// git's config for the company's checkout and the clones of the repositories strangers read. The checkout and its worktrees
/// include the company's own file, `build/git-hooks/company/config`; each clone includes the file that holds the address its
/// commits carry and its hooks. A clone is known by its remote, in every spelling GitHub takes: any case, and more slashes
/// than one.
#[derive(Clone, Copy, Debug)]
pub struct PublicClones;

impl PublicClones {
    /// The pattern of git's that `name` matches in any case: `[aA][dD][aA]/[cC][oO]`.
    fn in_any_case(name: &str) -> String {
        name.chars()
            .map(|c| match c.is_ascii_alphabetic() {
                true => format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase()),
                false => c.to_string(),
            })
            .collect()
    }

    /// The file of a company whose checkout and public repositories these are.
    pub fn of(checkout: &str, public: &[&str]) -> String {
        let mut text =
            "# Written by `co hook clones` from `checkout` and `public` in company.toml.\n"
                .to_owned();
        text += "# The checkout and its worktrees\n";
        // git names a worktree by its folder below the checkout's own.
        for folder in [".git", ".git/worktrees/"] {
            text += &format!(
                "[includeIf \"gitdir:~/{checkout}/{folder}\"]\n\tpath = \
                 ~/{checkout}/build/git-hooks/company/config\n"
            );
        }
        for repo in public {
            text += &format!("# {repo}\n");
            let slashes = repo.replace('/', "/**/");
            for before in ["**/", "*:"] {
                for after in ["", "/**", ".git", ".git/**"] {
                    let name = PublicClones::in_any_case(&format!("{slashes}{after}"));
                    text += &format!(
                        "[includeIf \"hasconfig:remote.*.url:{before}{name}\"]\n\tpath = \
                         ~/{checkout}/build/git-hooks/program/config\n"
                    );
                }
            }
        }
        text
    }
}

impl fmt::Display for PublicClones {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&PublicClones::of(&CHECKOUT, &PUBLIC_REPOSITORIES))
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
    /// The company's: no helper but the App's for github.com, which needs the repository's path, no ssh, and in its
    /// checkout and a clone of a repository strangers read the settings [`PublicClones`] names.
    pub const SESSION: GitSettings = GitSettings {
        config: &[
            ("credential.helper", GitValue::Text("")),
            ("credential.https://github.com.helper", GitValue::AppHelper),
            (
                "credential.https://github.com.useHttpPath",
                GitValue::Text("true"),
            ),
            (
                "url.https://github.com/.insteadOf",
                GitValue::Text("git@github.com:"),
            ),
            (
                "url.https://github.com/.insteadOf",
                GitValue::Text("ssh://git@github.com/"),
            ),
            ("protocol.ssh.allow", GitValue::Text("never")),
            ("include.path", GitValue::PublicClones),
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
            env.insert(format!("{CONFIG_KEY}{n}"), (*key).to_owned());
            env.insert(format!("{CONFIG_VALUE}{n}"), value.to_string());
        }
        env
    }

    /// The first variable, by name, that `env` gives otherwise than these settings: one they set that `env` lacks or
    /// gives another value, or a `GIT_CONFIG_` variable they do not set.
    pub fn first_difference(&self, env: &Env) -> Option<Difference> {
        let wanted = self.env();
        let given = |name: &str| {
            env.0
                .get(OsStr::new(name))
                .map(|v| v.to_string_lossy().into_owned())
        };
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
            Some(value) => write!(
                f,
                "{}: set .claude/settings.json's env entry to {value:?}",
                self.name
            ),
            None => write!(
                f,
                "{}: remove it from .claude/settings.json's env",
                self.name
            ),
        }
    }
}
