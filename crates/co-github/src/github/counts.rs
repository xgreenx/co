//! The calls that went to GitHub, counted by payer and route, and what GitHub says is left of each limit.

use std::collections::BTreeMap;
use std::fmt;
use std::mem;
use std::sync::{Arc, Mutex};

use co_core::Whole as _;
use serde::Deserialize;

use crate::github::Result;
use crate::github::api::Api;
use crate::github::error::GitHubError;
use crate::github::gh::Gh;
use crate::github::process::Run as _;

/// The calls since they were last taken. Its clones share them. A list read through all its pages is one call.
#[derive(Clone, Debug, Default)]
pub struct Counts(Arc<Mutex<BTreeMap<Payer, BTreeMap<Route, Times>>>>);

impl Counts {
    /// Counts `gh <args>`, for `payer`, which ended as `answer`.
    pub(crate) fn note<T>(&self, payer: Payer, args: &[&str], answer: &Result<T>) {
        let mut counts = self.0.lock().whole();
        let times = counts.entry(payer).or_default().entry(Route::of(args)).or_default();
        times.calls += 1;
        times.refused += u64::from(answer.as_ref().is_err_and(GitHubError::limited));
    }

    /// The calls so far, by payer and route; the count begins again.
    pub fn take(&self) -> BTreeMap<Payer, BTreeMap<Route, Times>> {
        mem::take(&mut *self.0.lock().whole())
    }
}

/// How often a route was asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Times {
    /// Every call.
    pub calls: u64,
    /// Those that GitHub refused for a rate limit.
    pub refused: u64,
}

/// Whose limit a call takes from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Payer {
    /// The App's, on this account.
    App(String),
    /// That of the login `gh` holds.
    Holder,
}

impl Payer {
    /// The App on `account`, whose name GitHub reads in any case; none for the login `gh` holds.
    pub(crate) fn of(account: Option<&str>) -> Payer {
        account.map_or(Payer::Holder, |account| Payer::App(account.to_lowercase()))
    }

    /// Whose limit a write at `route` takes from, signed with `token`: the App's on the account of the repository
    /// there. GraphQL's route names none, so its few writes count for the login `gh` holds.
    pub(crate) fn writes(route: &str, token: Option<&str>) -> Payer {
        let account = route.strip_prefix("repos/").and_then(|repo| repo.split('/').next());
        Payer::of(account.filter(|_| token.is_some()))
    }
}

impl fmt::Display for Payer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Payer::App(account) => write!(f, "the App on {account}"),
            Payer::Holder => f.write_str("the login gh holds"),
        }
    }
}

/// What a call asks, without what differs from one item to the next: `pulls/N/files`, `graphql Head`, `search prs`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Route(String);

impl Route {
    /// The route of `gh <args>`.
    fn of(args: &[&str]) -> Route {
        Route(match args {
            ["api", "graphql", .., query] => format!("graphql {}", Route::query(query)),
            ["api", "-X", method, path, ..] => format!("{method} {}", Route::path(path)),
            ["api", "--paginate" | "-H", rest @ ..] => rest.last().map(|path| Route::path(path)).unwrap_or_default(),
            ["api", path, ..] => Route::path(path),
            [command, what, ..] => format!("{command} {what}"),
            args => args.join(" "),
        })
    }

    /// The name of the first fragment, query or mutation in `query=<text>`.
    fn query(field: &str) -> &str {
        let text = field.strip_prefix("query=").unwrap_or(field);
        let named = text.lines().find_map(|line| {
            let kinds = ["fragment ", "query ", "mutation "];
            kinds.iter().find_map(|kind| line.strip_prefix(kind))
        });
        let name = named.and_then(|rest| rest.split(|c: char| !c.is_ascii_alphanumeric()).next());
        name.filter(|name| !name.is_empty()).unwrap_or("unnamed")
    }

    /// The path below the repository, a number as `N` and a commit as `SHA`, without the names of branches, tags and
    /// compared commits.
    fn path(path: &str) -> String {
        let path = path.split('?').next().unwrap_or_default();
        let path = match path.strip_prefix("repos/") {
            Some(repo) => repo.splitn(3, '/').nth(2).unwrap_or("repository"),
            None => path,
        };
        let mut kept: Vec<&str> = Vec::new();
        for part in path.split('/') {
            if let ["compare"] | ["commits", "heads" | "tags"] | ["rules", "branches"] = kept.as_slice() {
                break;
            }
            kept.push(match part {
                number if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => "N",
                sha if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) => "SHA",
                word => word,
            });
        }
        kept.join("/")
    }
}

impl fmt::Display for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What GitHub says of one limit.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub struct Limit {
    /// How many calls, or points of GraphQL, it allows in its time.
    pub limit: u64,
    /// How many of them are used.
    pub used: u64,
}

/// What GitHub says of a login's limits.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub struct Limits {
    /// The REST API's, by the hour.
    #[serde(rename = "core")]
    pub rest: Limit,
    /// GraphQL's, by the hour.
    pub graphql: Limit,
    /// The search's, by the minute.
    pub search: Limit,
}

/// GitHub's answer at `rate_limit`.
#[derive(Deserialize)]
struct RateLimit {
    resources: Limits,
}

impl Gh {
    /// The same, counting its calls in `counts`.
    pub fn counted_in(self, counts: Counts) -> Self {
        Self {
            api: Api { counts, ..self.api },
            ..self
        }
    }

    /// What GitHub says of the limits of `payer`; none where the App gives no token for it. The question takes from no
    /// limit, so it is neither counted nor held by a pause.
    pub fn limits(&self, payer: &Payer) -> Result<Option<Limits>> {
        let env = match payer {
            Payer::Holder => self.api.tool.env.clone(),
            Payer::App(account) => match self.api.app(account) {
                Some(app) => self.api.tool.env.clone().with_token(&app.token),
                None => return Ok(None),
            },
        };
        let command = self.api.tool.command(&["api", "rate_limit"]).env(env);
        let answer: RateLimit = Api::read("rate_limit", &command.answer(&self.api.tool.process)?)?;
        Ok(Some(answer.resources))
    }
}
