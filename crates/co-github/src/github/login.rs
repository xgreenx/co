//! Who wrote something on GitHub: the owner, the App, an agent signing under the owner's login, or someone else.

use std::{
    fmt,
    hash::{
        Hash,
        Hasher,
    },
    sync::LazyLock,
};

use co_core::pattern;
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};

pub use co_core::company::{
    APP_LOGIN,
    BOT_LOGIN,
    LOGINS,
    OWNER_LOGIN,
};

/// A first line that starts "Changes requested". It stays a text: GitHub refuses the state to the author of a request, so a
/// person has no other way to ask for changes on their own.
static CHANGES_LINE: LazyLock<Regex> = pattern!(r"(?i)^[#*>_\s-]*changes requested");
/// The first line of what an agent posted as the owner in a company without an App: "<verb> by the <position> agent:". It
/// stays a text, since GitHub shows the owner's login alone there. A person's line that only mentions an agent is none.
static AGENT_LINE: LazyLock<Regex> =
    pattern!(r"^[A-Z][\w-]*(?: [\w-]+)* by the [a-z][a-z-]* agent:");

/// A GitHub login. `app/acme` and `acme[bot]` are one app's, and equal; `acme` is a person's, whose name holds neither
/// a slash nor a bracket. It prints and stores as it was spelled.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Login(String);

impl Login {
    /// How `gh` starts an app's login.
    const APP: &str = "app/";
    /// How the REST API ends it.
    const BOT: &str = "[bot]";

    /// How the address ends that GitHub gives an account for its commits; its number, a `+` and its login stand before.
    const ADDRESS: &str = "@users.noreply.github.com";

    /// The account that GitHub gave the address `mail` for its commits; none for any other address.
    pub fn of_address(mail: &str) -> Option<Self> {
        let account = mail.strip_suffix(Self::ADDRESS)?;
        let login = account.split_once('+').map_or(account, |(_, login)| login);
        Some(Self(login.to_owned()))
    }

    /// The login of a deleted account.
    pub fn ghost() -> Self {
        Self("ghost".into())
    }

    /// Its spelling as an app's, for an answer that names an app `acme` and says beside it that it is one.
    pub(crate) fn of_app(self) -> Self {
        match Self::account(&self.0) {
            (_, true) => self,
            (_, false) => Self(self.0 + Self::BOT),
        }
    }

    /// The name without case, and whether the spelling is an app's.
    fn account(login: &str) -> (String, bool) {
        let lower = login.to_lowercase();
        let name = lower
            .strip_prefix(Self::APP)
            .or_else(|| lower.strip_suffix(Self::BOT));
        (name.unwrap_or(&lower).to_owned(), name.is_some())
    }

    /// Whether `other` names the same account.
    pub fn same(&self, other: &str) -> bool {
        Self::account(&self.0) == Self::account(other)
    }

    /// Whether GitHub named no account.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether it is the owner's; never where the company names no login of theirs.
    pub fn is_owner(&self) -> bool {
        OWNER_LOGIN.get().is_some_and(|owner| self.same(owner))
    }

    /// Whether it is the App's; never without an App.
    pub fn is_app(&self) -> bool {
        APP_LOGIN.get().is_some_and(|app| self.same(app))
    }

    /// Whether a PR it opened is the company's, whose code is trusted: the App's, or the owner's, from which agents open some
    /// repos' PRs.
    pub fn opened_by_us(&self) -> bool {
        self.is_app() || self.is_owner()
    }

    /// Whether the company looks after a PR it opened as its own: the App's, the owner's, or that of an account which the
    /// settings list. It says nothing of trust, which [`Self::opened_by_us`] tells.
    pub fn looked_after(&self) -> bool {
        self.opened_by_us() || LOGINS.iter().any(|login| self.same(login))
    }

    /// How a search of GitHub names it: an app's as `app/acme`.
    pub fn searched(&self) -> String {
        match Self::account(&self.0) {
            (name, true) => format!("{}{name}", Self::APP),
            (_, false) => self.0.clone(),
        }
    }

    /// Whether it is an app's, such as Dependabot's, by the spelling GitHub gives a bot.
    pub fn is_bot(&self) -> bool {
        Self::account(&self.0).1
    }

    /// Whether a PR it opened comes from outside the company: a person whose PRs it does not look after.
    pub fn opened_outside(&self, bot: bool) -> bool {
        !bot && !self.looked_after()
    }
}

impl PartialEq for Login {
    fn eq(&self, other: &Self) -> bool {
        self.same(&other.0)
    }
}

impl Eq for Login {}

impl Hash for Login {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Self::account(&self.0).hash(state);
    }
}

impl fmt::Display for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Login {
    fn from(login: &str) -> Self {
        Self(login.to_owned())
    }
}

/// The first line of a post, which carries an agent's signature and reads as a verdict or not.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FirstLine<'a>(&'a str);

impl<'a> FirstLine<'a> {
    /// The first line of `body`.
    pub(crate) fn of(body: &'a str) -> Self {
        Self(body.split('\n').next().unwrap_or_default())
    }

    /// Whether an agent signed with it what `author` posted: under the owner's login, in a company without an App.
    pub(crate) fn signs(self, author: &Login) -> bool {
        APP_LOGIN.get().is_none() && author.is_owner() && AGENT_LINE.is_match(self.0)
    }

    /// Whether it starts "Changes requested".
    pub(crate) fn requests_changes(self) -> bool {
        CHANGES_LINE.is_match(self.0)
    }
}
