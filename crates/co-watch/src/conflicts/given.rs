//! Which open requests a merge would give a conflict, for whoever is about to merge.

use std::fmt;

use co_core::{
    PullRequestRef,
    Refusal,
    Sha,
    daemon::Route,
};
use co_github::{
    Gh,
    MergeMethod,
    Merging,
    Mirrors,
};
use co_messages::answer::{
    Answer,
    Asking,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Conflicts,
    ConflictsTold,
    Untried,
};
use crate::duty::Records;

/// `watch.given`: what a merge would do to the other open requests.
pub struct GivenRoute;

impl Route for GivenRoute {
    const NAME: &'static str = "watch.given";
    type Ask = Landed;
    type Answer = Given;
    const WRITES: bool = false;
}

/// A merge that is about to happen.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Landed {
    /// The pull request.
    pub pr: PullRequestRef,
    /// The head that merges.
    pub head: Sha,
    /// How it merges.
    pub how: MergeMethod,
}

/// The open requests a merge would give a conflict.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Given {
    /// Those that merge into the base now and would no more.
    pub conflicts: Vec<PullRequestRef>,
    /// Those that were not tried.
    pub untried: Vec<PullRequestRef>,
}

impl fmt::Display for Given {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (said, requests) in [
            ("this merge gives a conflict to", &self.conflicts),
            ("whether it gives one is not known of", &self.untried),
        ] {
            if !requests.is_empty() {
                let named: Vec<String> =
                    requests.iter().map(ToString::to_string).collect();
                writeln!(f, "{said} {}", named.join(", "))?;
            }
        }
        Ok(())
    }
}

/// The daemon's answer to [`GivenRoute`], from what the duty keeps and its copies hold; it fetches nothing.
pub struct Givens {
    /// The duties' records.
    pub records: Records,
    /// The copies the duty fetches.
    pub mirrors: Mirrors,
}

impl Answer<GivenRoute> for Givens {
    fn answer(&self, _: &Asking, landed: Landed) -> Result<Given, Refusal> {
        let told = self.records.told::<Conflicts<Gh>>()?;
        told.given(&self.mirrors, &landed).map_err(Refusal::from)
    }
}

impl ConflictsTold {
    /// What `landed` would do to the requests into the same base, tried in `mirrors`.
    pub fn given(&self, mirrors: &Mirrors, landed: &Landed) -> Result<Given, Untried> {
        let Landed { pr, head, how } = landed;
        let mut given = Given::default();
        let Some(base) = self.0.get(pr).map(|request| &request.base) else {
            return Err(Untried::NotFollowed(pr.clone()));
        };
        let others = self.0.iter().filter(|(other, request)| {
            *other != pr
                && other.repo == pr.repo
                && request.base == *base
                && request.conflict.is_none()
        });
        let mirror = mirrors.of(&pr.repo);
        let Some(after) = mirror.merged(&mirror.base(base)?, head, *how)? else {
            return Ok(given);
        };
        let others: Vec<_> = others.collect();
        let pairs: Vec<(&Sha, &Sha)> = others
            .iter()
            .map(|(_, request)| (&after, &request.head))
            .collect();
        for ((other, _), merging) in others.iter().zip(mirror.merges(&pairs)?) {
            match merging {
                Ok(Merging::Clean(_)) => {}
                Ok(Merging::Conflicts { .. }) => given.conflicts.push((*other).clone()),
                Err(error) => {
                    tracing::warn!(%error, pr = %other, "co daemon: a request's merge after another was not tried");
                    given.untried.push((*other).clone());
                }
            }
        }
        Ok(given)
    }
}
