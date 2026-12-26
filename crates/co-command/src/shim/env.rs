//! The environment the shim runs gh with.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;

use co_core::Env;

/// What gh would hand the token to, or send it with: a pager, an editor, a browser, a forced terminal, another host,
/// another folder of settings.
/// GH_PAGER, GH_EDITOR and GH_BROWSER, set from [`GH_INERT`], win over gh's own config too.
const GH_SPAWNS: [&str; 11] = [
    "PAGER",
    "GH_FORCE_TTY",
    "BROWSER",
    "EDITOR",
    "VISUAL",
    "GIT_EDITOR",
    "GH_HOST",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GH_CONFIG_DIR",
    "XDG_CONFIG_HOME",
];

/// The variable the shim counts its own nesting in: each gh it runs sees one more.
pub const NESTED: &str = "CO_GH_SHIM_NESTED";

/// A folder without settings, for a gh that may not open the owner's: it ends at a `hosts.yml` that it cannot read, with a
/// token in its environment too.
const NO_SETTINGS: &str = "/var/empty";

/// The settings that leave gh nothing to hand a token to.
const GH_INERT: [(&str, &str); 4] = [
    ("GH_PAGER", "cat"),
    ("GH_EDITOR", "false"),
    ("GH_BROWSER", "false"),
    ("GH_PROMPT_DISABLED", "1"),
];

/// The environment the shim builds for gh from its own.
pub trait ShimEnv: Sized {
    /// gh's environment for a member's write: the App's token, or none so gh uses the owner's login, nothing gh would
    /// hand it to, and the shim's nesting one deeper.
    fn for_gh(self, token: Option<&str>) -> Env;

    /// Whether the owner's login, in the home this environment names, is closed to this process.
    fn login_closed(&self) -> bool;

    /// How many shims run this one inside them: a shell alias or an extension runs gh again under the shim.
    fn nested(&self) -> u32;

    /// The value of `name` when it is set and not empty, as Python's `env.get(name)` is true.
    fn set(&self, name: &str) -> Option<String>;
}

impl ShimEnv for Env {
    fn for_gh(mut self, token: Option<&str>) -> Env {
        let nested = self.nested().saturating_add(1);
        self = self.without_tokens();
        self.0
            .retain(|name, _| !GH_SPAWNS.iter().any(|n| name == OsStr::new(n)));
        self.0.extend(inert());
        if self.login_closed() {
            self.0.insert("GH_CONFIG_DIR".into(), NO_SETTINGS.into());
        }
        self.0
            .insert(OsString::from(NESTED), OsString::from(nested.to_string()));
        match token {
            Some(token) => self.with_token(token),
            None => self,
        }
    }

    fn login_closed(&self) -> bool {
        let login = self
            .set("HOME")
            .map(|home| Path::new(&home).join(".config/gh/hosts.yml"));
        login.is_some_and(|login| File::open(login).is_err_and(|error| error.kind() == ErrorKind::PermissionDenied))
    }

    fn nested(&self) -> u32 {
        self.set(NESTED).and_then(|n| n.parse().ok()).unwrap_or(0)
    }

    fn set(&self, name: &str) -> Option<String> {
        self.0
            .get(OsStr::new(name))
            .filter(|value| !value.is_empty())
            .map(|value| value.to_string_lossy().into_owned())
    }
}

/// gh's inert settings, as variables.
fn inert() -> impl Iterator<Item = (OsString, OsString)> {
    GH_INERT
        .into_iter()
        .map(|(name, value)| (OsString::from(name), OsString::from(value)))
}
