//! Whether an open request still takes a join in, asked before its checks and once more right before its push goes out.

use std::ffi::OsStr;

use co_core::{
    Env,
    PullRequestRef,
    Refusal,
    daemon::ask,
};
use co_github::GitHub as _;
use co_run::{
    JoinedInto,
    OnlyWhile,
};
use co_watch::crowded::ThroughRoute;

use crate::{
    Company,
    cmd::msg::ANSWER,
};

/// Tells the shim of git which request a push joins commits into.
const JOINS: &str = "CO_JOINS";

/// The request that a join goes into.
#[derive(Clone, Copy)]
pub(crate) struct Taking<'a, 'e> {
    pub(crate) company: &'a Company<'e>,
    pub(crate) request: &'a PullRequestRef,
}

impl Taking<'_, '_> {
    /// `env` for the push of a join into the request of `joins`.
    pub(super) fn tells(env: &Env, joins: &JoinedInto) -> Result<Env, Refusal> {
        let told = serde_json::to_string(joins).map_err(Refusal::of)?;
        let mut env = env.clone();
        env.0.insert(JOINS.into(), told.into());
        Ok(env)
    }

    /// What [`Taking::tells`] wrote into `env`; none for a push that is no join's.
    pub(crate) fn told(env: &Env) -> Result<Option<JoinedInto>, Refusal> {
        let told = env.0.get(OsStr::new(JOINS));
        let told = told.map(|told| serde_json::from_slice(told.as_encoded_bytes()));
        told.transpose()
            .map_err(|why| Refusal::new(format!("nothing was sent: {JOINS}: {why}")))
    }

    /// Why a join waits for its merge, which comes within minutes. It saves time alone: where the daemon does not tell, the
    /// join goes on.
    pub(super) fn merges_soon(&self) -> Option<String> {
        let url = self.request;
        let told = self
            .company
            .daemon()
            .and_then(|daemon| Ok(ask::<ThroughRoute>(daemon, url, ANSWER)?));
        let through = told.unwrap_or_else(|why| {
            tracing::debug!(%why, "co pr join: how far the request is was not told");
            None
        })?;
        Some(format!(
            "{url} merges within minutes, and a join starts {through} anew. Ask for a place of your own with `gh pr create`: \
             one comes free once it merged. To join all the same, add --anew"
        ))
    }

    /// Why nothing goes into it now, where it takes commits in `only` so, and what the member does next; none where it does.
    pub(crate) fn refuses(&self, only: OnlyWhile) -> Result<Option<String>, Refusal> {
        let url = self.request;
        let github = self.company.github()?.with_reserve();
        let open = github.open_pulls(&url.repo)?;
        let Some(now) = open.into_iter().find(|one| one.pr == *url) else {
            return Ok(Some(format!(
                "{url} is open no more. Open a request of your own with `gh pr create`, where this branch has none"
            )));
        };
        Ok(match only {
            OnlyWhile::Draft if !now.draft => Some(format!(
                "{url} turned ready while your commits were checked, and it keeps those that its author marked ready. Open a \
                 request of your own with `gh pr create`, where this branch has none, or ask its author whether yours go in"
            )),
            OnlyWhile::Unhurried => self.merges_soon(),
            OnlyWhile::Draft | OnlyWhile::Open => None,
        })
    }
}
