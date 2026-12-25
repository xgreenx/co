//! Who wrote something on GitHub, as GraphQL and the REST API name them.

use serde::Deserialize;

use crate::github::login::Login;
use crate::github::pull_request::Association;

/// What GitHub makes of an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
enum AuthorKind {
    /// `Bot`: an App's account.
    Bot,
    /// Any other, such as `User` or `Organization`.
    #[serde(other)]
    Person,
}

/// An author, a bot or not.
#[derive(Debug, Deserialize)]
#[serde(from = "AuthorRaw")]
pub(crate) struct Author {
    pub(crate) login: Login,
    bot: bool,
    /// GitHub's number of the account, which the REST API gives.
    pub(crate) id: Option<u64>,
}

/// An author with its kind, which GraphQL names `__typename` and the REST API `type`.
#[derive(Debug, Deserialize)]
struct AuthorRaw {
    login: Login,
    #[serde(rename = "__typename", alias = "type")]
    kind: AuthorKind,
    #[serde(default)]
    id: Option<u64>,
}

impl From<AuthorRaw> for Author {
    /// GraphQL names an app without the mark of one, so its type gives it.
    fn from(AuthorRaw { login, kind, id }: AuthorRaw) -> Self {
        let bot = kind == AuthorKind::Bot;
        Self {
            login: if bot { login.of_app() } else { login },
            bot,
            id,
        }
    }
}

impl Author {
    /// The ghost's, for a deleted account.
    pub(crate) fn ghost() -> Self {
        Self {
            login: Login::ghost(),
            bot: false,
            id: None,
        }
    }

    pub(crate) fn bot(&self) -> bool {
        self.bot
    }

    /// Whether the App sees how `author` stands to a repository: a tie it names holds, and no bot has one.
    pub(crate) fn tied(author: Option<&Author>, association: Association) -> bool {
        association.inside() || author.is_none_or(Author::bot)
    }
}

/// An account by login alone: a commit's user, whose login marks an app, or who merged.
#[derive(Debug, Deserialize)]
pub(crate) struct Named {
    pub(crate) login: Login,
}
