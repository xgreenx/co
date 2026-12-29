//! The App's tokens as the daemon hands them out: a program of the company asks for one by its repository and what the
//! call does there, and sees neither the App's key nor another's token.

use std::{
    fmt,
    path::PathBuf,
    time::Duration,
};

use co_core::daemon::{
    Daemon,
    Route,
    Unanswered,
    ask,
};
use co_github::CountedCall;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Age,
    AppError,
    LONGEST,
    Mint,
    Scope,
};

/// How long a call waits for a token: longer than the daemon takes at most.
const ANSWER: Duration = LONGEST.saturating_add(Duration::from_secs(5));

/// A token on its way. It prints as `…`, so no log and no error holds it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("…")
    }
}

/// `gh.token`: a token of the App, for a member's call of git or gh.
pub struct TokenRoute;

impl Route for TokenRoute {
    const NAME: &'static str = "gh.token";
    type Ask = Wanted;
    type Answer = Handed;
    /// A second token does no harm.
    const WRITES: bool = false;
}

/// Which token a call wants.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wanted {
    /// One for `repo`, `owner/name`, alone.
    Repo {
        /// The repository.
        repo: String,
        /// What it may do there.
        scope: Scope,
        /// What the call asks with it, where it is one of gh.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<CountedCall>,
    },
    /// One that reads every repository of `account` and writes nothing.
    Account {
        /// The account.
        account: String,
        /// Which of them.
        age: Age,
        /// What the call asks with it, where it is one of gh.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<CountedCall>,
    },
}

/// `gh.forget`: GitHub refused a token, so it is kept no longer.
pub struct ForgetRoute;

impl Route for ForgetRoute {
    const NAME: &'static str = "gh.forget";
    type Ask = Refused;
    type Answer = ();
    /// Forgetting it twice changes nothing.
    const WRITES: bool = false;
}

/// A token that GitHub refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    /// The repository it is for, `owner/name`.
    pub repo: String,
    /// The token.
    pub token: Secret,
}

/// The daemon's answer to a call that wants a token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Handed {
    /// The token.
    Token(Secret),
    /// The App is not installed on the repository's account.
    NotInstalled {
        /// The account.
        owner: String,
        /// Those it is installed on.
        installed: Vec<String>,
    },
    /// The company has no key of the App at this path.
    NoKey(PathBuf),
    /// GitHub gave the daemon no answer, so another try may bring a token.
    Unanswered(String),
    /// Any other reason why there is none.
    None(String),
}

impl From<Result<String, AppError>> for Handed {
    fn from(minted: Result<String, AppError>) -> Handed {
        match minted {
            Ok(token) => Handed::Token(Secret(token)),
            Err(AppError::NotInstalled { owner, installed }) => {
                Handed::NotInstalled { owner, installed }
            }
            Err(AppError::NoKey(key)) => Handed::NoKey(key),
            Err(AppError::NotHanded(why)) => Handed::None(why),
            Err(error) if error.unanswered() => Handed::Unanswered(error.to_string()),
            Err(error) => Handed::None(error.to_string()),
        }
    }
}

impl From<Handed> for Result<String, AppError> {
    fn from(handed: Handed) -> Result<String, AppError> {
        Err(match handed {
            Handed::Token(Secret(token)) => return Ok(token),
            Handed::NotInstalled { owner, installed } => {
                AppError::NotInstalled { owner, installed }
            }
            Handed::NoKey(key) => AppError::NoKey(key),
            Handed::Unanswered(why) => AppError::Unanswered(why),
            Handed::None(why) => AppError::NotHanded(why),
        })
    }
}

/// The App for a program of the company: the daemon hands it each token. Where no daemon answers, as in a
/// trial, it mints with the key itself, if it may read that.
#[derive(Clone, Debug)]
pub struct ByDaemon<D, M> {
    /// The daemon; none where the program knows no socket of it.
    pub daemon: Option<D>,
    /// What mints beside the key.
    pub own: M,
    /// What the one call of gh asks that the tokens are for, which the daemon counts for its member; none for any other
    /// use of them.
    pub call: Option<CountedCall>,
}

impl<D: Daemon, M: Mint> ByDaemon<D, M> {
    /// The daemon's answer to `wanted`, else what `own` does without it.
    fn or_own<R: Route, T>(
        &self,
        wanted: &R::Ask,
        answered: impl FnOnce(R::Answer) -> Result<T, AppError>,
        own: impl FnOnce(&M) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        let asked = match &self.daemon {
            Some(daemon) => ask::<R>(daemon, wanted, ANSWER),
            None => Err(Unanswered::NotRunning),
        };
        match asked {
            Ok(answer) => answered(answer),
            Err(why) => own(&self.own).map_err(|error| match error {
                // The key is closed to this program, so the daemon's word is the one that helps.
                AppError::KeyUnread { .. } | AppError::Sign { .. } => {
                    AppError::NotHanded(why.to_string())
                }
                error => error,
            }),
        }
    }
}

impl<D: Daemon, M: Mint> Mint for ByDaemon<D, M> {
    fn token(&self, repo: &str, scope: Scope) -> Result<String, AppError> {
        let wanted = Wanted::Repo {
            repo: repo.to_owned(),
            scope,
            call: self.call.clone(),
        };
        self.or_own::<TokenRoute, _>(&wanted, Result::from, |own| own.token(repo, scope))
    }

    fn reading(&self, account: &str, age: Age) -> Result<String, AppError> {
        let wanted = Wanted::Account {
            account: account.to_owned(),
            age,
            call: self.call.clone(),
        };
        self.or_own::<TokenRoute, _>(&wanted, Result::from, |own| {
            own.reading(account, age)
        })
    }

    fn forget(&self, repo: &str, token: &str) -> Result<(), AppError> {
        let refused = Refused {
            repo: repo.to_owned(),
            token: Secret(token.to_owned()),
        };
        self.or_own::<ForgetRoute, _>(&refused, Ok, |own| own.forget(repo, token))
    }
}
