//! Who wrote something on GitHub: the owner, the App, an agent signing under the owner's login, or someone else.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

pub use co_core::company::{APP_LOGIN, BOT_LOGIN, OWNER_LOGIN};

/// A first line that starts "Changes requested".
static CHANGES_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[#*>_\s-]*changes requested").expect("a valid pattern"));
/// The first line of a review an agent posted as the owner, in the forms agents post: an approval's basis, "<verb> by
/// the <position> agent:" at the start, or the `co pr` summary line. A person's line that only mentions an agent is
/// none.
static AGENT_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:Approve at [0-9a-f]{7,40}: automatic review by the [a-z][a-z, -]* agents?\b.*",
        r"|[A-Z][\w-]*(?: [\w-]+)* by the [a-z][a-z-]* agent:.*",
        r"|Approved at [0-9a-f]{7,40} by the [a-z][a-z, -]* agents?\.)$"
    ))
    .expect("a valid pattern")
});

/// A GitHub login in any of its spellings: `app/acme`, `acme[bot]` and the GraphQL `acme` are
/// one account, and equal. It prints and stores as GitHub spelled it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Login(String);

impl Login {
    /// The login of a deleted account.
    pub fn ghost() -> Self {
        Self("ghost".into())
    }

    /// The App's login.
    pub fn app() -> Self {
        Self(APP_LOGIN.text().into())
    }

    /// The login without case, `app/` or `[bot]`.
    fn bare(login: &str) -> String {
        let lower = login.to_lowercase();
        let lower = lower.strip_prefix("app/").unwrap_or(&lower);
        lower.strip_suffix("[bot]").unwrap_or(lower).to_owned()
    }

    /// Whether `other` names the same account.
    pub fn same(&self, other: &str) -> bool {
        Self::bare(&self.0) == Self::bare(other)
    }

    /// Whether GitHub named no account.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether it is the owner's.
    pub fn is_owner(&self) -> bool {
        self.same(OWNER_LOGIN.text())
    }

    /// Whether it is the App's.
    pub fn is_app(&self) -> bool {
        self.same(APP_LOGIN.text())
    }

    /// Whether a PR it opened is the company's: the App's, or the owner's, from which agents open some repos' PRs.
    pub fn opened_by_us(&self) -> bool {
        self.is_app() || self.is_owner()
    }

    /// Whether a PR it opened comes from outside the company: a person other than the owner.
    pub fn opened_outside(&self, bot: bool) -> bool {
        !bot && !self.is_owner()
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
        Self::bare(&self.0).hash(state);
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
pub struct FirstLine<'a>(&'a str);

impl<'a> FirstLine<'a> {
    /// The first line of `body`.
    pub fn of(body: &'a str) -> Self {
        Self(body.split('\n').next().unwrap_or_default())
    }

    /// Whether it carries an agent's signature, as agents sign what they post under the owner's login.
    pub fn signed_by_agent(self) -> bool {
        AGENT_LINE.is_match(self.0.trim())
    }

    /// Whether it starts "Changes requested".
    pub fn requests_changes(self) -> bool {
        CHANGES_LINE.is_match(self.0)
    }
}
