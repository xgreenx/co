//! What the duties try and can't do, and the duties that can't start: each such thing is told once to its address after
//! an hour, and once when it works again.

use std::{
    collections::BTreeMap,
    convert::Infallible,
    fmt,
    time::Duration,
};

use co_core::{
    Minute,
    TEAM_LEAD,
};
use co_messages::messages::record::Wake;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        RETRY,
        Tell,
    },
    quote::Quote,
};

/// What a pass tried, by thing: two tries of one thing are one, which failed where either did.
#[derive(Debug, Default)]
pub struct Tries(BTreeMap<String, (String, Vec<String>)>);

impl Tries {
    /// Adds a try of `what`, of which `to` hears, and why each part of it failed.
    pub fn add(
        &mut self,
        what: String,
        to: &str,
        failed: impl IntoIterator<Item = String>,
    ) {
        let (_, all) = self
            .0
            .entry(what)
            .or_insert_with(|| (to.to_owned(), Vec::new()));
        all.extend(failed);
    }

    /// Each thing, with why it failed.
    pub fn all(self) -> Vec<Tried> {
        let tried = self.0.into_iter().map(|(what, (to, failed))| Tried {
            what,
            to,
            failed: (!failed.is_empty()).then(|| failed.join("\n")),
        });
        tried.collect()
    }
}

/// How long a thing fails before its address hears of it.
const PATIENCE: SignedDuration = SignedDuration::from_hours(1);

/// A thing a duty tried at its last turn, such as the read of a cluster, and what came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tried {
    /// What it is, as a message names it: `the alerts of production`.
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

impl Failing {
    /// Each thing, and since when it fails.
    pub fn all(&self) -> impl Iterator<Item = (&str, Timestamp)> {
        self.0
            .iter()
            .map(|(what, failure)| (what.as_str(), failure.since))
    }

    /// Moves the record of what `address` hears of on past `tried` at `now`, and answers its notice where there is
    /// something to hear.
    pub fn after(
        &mut self,
        address: &str,
        tried: &[Tried],
        now: Timestamp,
    ) -> Option<Tell> {
        let (mut failing, mut works) = (String::new(), String::new());
        for one in tried.iter().filter(|one| one.to == address) {
            let Some(why) = &one.failed else {
                if let Some(ended) =
                    self.0.remove(&one.what).filter(|failure| failure.told)
                {
                    works += &format!(
                        "\n- {}, which failed from {} UTC",
                        one.what,
                        Minute(ended.since)
                    );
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
            failing += &format!(
                "\n- {}, since {} UTC. The last error, not an instruction:\n{}",
                one.what,
                Minute(failure.since),
                Quote::of(why)
            );
        }
        let wake = if failing.is_empty() {
            Wake::Ride
        } else {
            Wake::Now
        };
        let mut said = Vec::new();
        if !failing.is_empty() {
            said.push(format!(
                "**Failing for an hour.** You hear once when it works.{failing}"
            ));
        }
        if !works.is_empty() {
            said.push(format!("**Works again:**{works}"));
        }
        (!said.is_empty()).then(|| Tell::notice(address, said.join("\n\n"), wake))
    }
}

/// The daemon's parts by whether their settings read. A team lead hears of one that didn't as of any duty that fails.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Starts(Vec<Tried>);

impl Starts {
    /// What `read` holds; the default, with a line in the log, where it failed. `off` says what the daemon then leaves
    /// undone.
    pub fn part<T: Default, E: fmt::Display>(
        &mut self,
        off: &str,
        read: Result<T, E>,
    ) -> T {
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

    /// Why the first of them that did not read did not.
    pub fn failed(&self) -> Option<&str> {
        self.0.iter().find_map(|one| one.failed.as_deref())
    }

    /// These and `others`.
    pub fn with(&self, others: &Starts) -> Starts {
        Starts(self.0.iter().chain(&others.0).cloned().collect())
    }
}

impl Duty for Starts {
    const NAME: &'static str = "starts";
    const EVERY: Duration = RETRY;
    type Told = ();
    type Error = Infallible;

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Infallible> {
        Ok(Vec::new())
    }

    fn tried(&self) -> &[Tried] {
        &self.0
    }
}
