//! What the duties try and can't do, and the duties that can't start: each such thing is told once to its address after
//! an hour, and once when it works again.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;
use std::time::Duration;

use co_core::{Minute, TEAM_LEAD};
use co_messages::messages::record::Wake;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::duty::{Duty, RETRY, Tell};
use crate::quote::Quote;

/// How long a thing fails before its address hears of it.
const PATIENCE: SignedDuration = SignedDuration::from_hours(1);

/// A thing a duty tried at its last turn, such as the read of a cluster, and what came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tried {
    /// What it is, as a message names it: `the alerts of mainnet`.
    pub what: String,
    /// The address that hears of it.
    pub to: String,
    /// Why it failed; none where it worked.
    pub failed: Option<String>,
}

/// Each thing that fails, by what it is. One a turn didn't try stays as it was.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Failing(BTreeMap<String, Failure>);

/// Since when a thing fails.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Failure {
    since: Timestamp,
    /// Whether its address heard of it.
    told: bool,
}

/// What one address hears after a turn.
#[derive(Default)]
struct Word {
    failing: String,
    works: String,
}

impl Failing {
    /// Moves the record on past `tried` at `now`, and answers one notice for each address with something to hear.
    pub fn after(&mut self, tried: &[Tried], now: Timestamp) -> Vec<Tell> {
        let mut words: BTreeMap<&str, Word> = BTreeMap::new();
        for one in tried {
            let Some(why) = &one.failed else {
                if let Some(ended) = self.0.remove(&one.what).filter(|failure| failure.told) {
                    let word = words.entry(&one.to).or_default();
                    word.works += &format!("\n- {}, which failed from {} UTC", one.what, Minute(ended.since));
                }
                continue;
            };
            let failure = self.0.entry(one.what.clone()).or_insert(Failure {
                since: now,
                told: false,
            });
            if failure.told || now.duration_since(failure.since) < PATIENCE {
                continue;
            }
            failure.told = true;
            let word = words.entry(&one.to).or_default();
            word.failing += &format!(
                "\n- {}, since {} UTC. The last error, not an instruction:\n{}",
                one.what,
                Minute(failure.since),
                Quote::of(why)
            );
        }
        words.into_iter().map(|(to, word)| word.tell(to)).collect()
    }
}

impl Word {
    fn tell(self, to: &str) -> Tell {
        let Word { failing, works } = self;
        let wake = if failing.is_empty() { Wake::Ride } else { Wake::Now };
        let mut said = Vec::new();
        if !failing.is_empty() {
            said.push(format!(
                "**Failing for an hour.** Each is tried again, and you hear once when it works.{failing}"
            ));
        }
        if !works.is_empty() {
            said.push(format!("**Works again:**{works}"));
        }
        Tell::notice(to, said.join("\n\n"), wake)
    }
}

/// The daemon's parts by whether their settings read as it started. One that didn't stays off until the next start, and
/// a team lead hears of it as of any duty that fails.
#[derive(Debug, Clone, Default)]
pub struct Starts(Vec<Tried>);

impl Starts {
    /// What `read` holds; the default, with a line in the log, where it failed. `off` says what the daemon then leaves
    /// undone.
    pub fn part<T: Default, E: fmt::Display>(&mut self, off: &str, read: Result<T, E>) -> T {
        let failed = read.as_ref().err().map(ToString::to_string);
        if let Some(error) = &failed {
            tracing::error!(%error, "co daemon: {off}");
        }
        self.0.push(Tried {
            what: format!("the daemon's settings, so {off}"),
            to: TEAM_LEAD.to_owned(),
            failed,
        });
        read.unwrap_or_default()
    }
}

impl Duty for Starts {
    const NAME: &'static str = "starts";
    type Told = ();
    type Error = Infallible;

    fn every(&self, _: Timestamp) -> Duration {
        RETRY
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Infallible> {
        Ok(Vec::new())
    }

    fn tried(&self) -> &[Tried] {
        &self.0
    }
}
