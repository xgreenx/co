//! What the daemon asked of GitHub in the last minute, by login and route, beside what GitHub says is left: a line in its
//! log for each login that was asked for something.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use co_github::{Counts, Gh, Limit, Limits, Payer, Route, Times};
use jiff::Timestamp;

use crate::duty::{Duty, Tell};

/// How often the calls are written down.
const EVERY: Duration = Duration::from_secs(60);

/// The duty over `counts`.
pub struct GitHubCalls {
    /// The calls of the daemon's readers.
    pub counts: Counts,
    /// What asks GitHub for the limits.
    pub github: Arc<Gh>,
}

impl Duty for GitHubCalls {
    const NAME: &'static str = "github-calls";
    type Told = ();
    type Error = Infallible;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Infallible> {
        for (payer, routes) in self.counts.take() {
            let limits = self.github.limits(&payer).unwrap_or_else(|error| {
                tracing::warn!(%payer, %error, "GitHub's limits did not read");
                None
            });
            let asked = Asked { payer, routes, limits };
            tracing::info!("{asked}");
        }
        Ok(Vec::new())
    }
}

/// What one login was asked for: `GitHub calls of the App on acme: 7, 1 refused; graphql Head 5, pulls/N 2; used: …`.
struct Asked {
    payer: Payer,
    routes: BTreeMap<Route, Times>,
    /// None where GitHub did not say.
    limits: Option<Limits>,
}

impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let calls: u64 = self.routes.values().map(|times| times.calls).sum();
        let refused: u64 = self.routes.values().map(|times| times.refused).sum();
        write!(f, "GitHub calls of {}: {calls}, {refused} refused;", self.payer)?;
        let mut routes: Vec<_> = self.routes.iter().collect();
        routes.sort_by_key(|(_, times)| Reverse(times.calls));
        for (at, (route, times)) in routes.into_iter().enumerate() {
            let comma = if at == 0 { "" } else { "," };
            write!(f, "{comma} {route} {}", times.calls)?;
        }
        let Some(limits) = self.limits else { return Ok(()) };
        let used = |limit: Limit| format!("{} of {}", limit.used, limit.limit);
        write!(
            f,
            "; used this hour: graphql {}, rest {}",
            used(limits.graphql),
            used(limits.rest)
        )
    }
}
