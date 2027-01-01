//! What the duties try and can't do, and the duties that can't start: each such thing is told once to its address after its
//! patience, an hour for most, and once when it works again.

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

/// What a duty knows a thing by that it tries, whatever a message says of it. Each duty has its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TryKey {
    /// The kind of try. The records hold it, so it never changes.
    pub name: &'static str,
    /// The one of that kind, such as a cluster; none where there is but one.
    pub of: Option<String>,
}

impl TryKey {
    /// The turn of a duty as a whole. No duty names a try of its own so.
    pub(crate) const TURN: TryKey = TryKey::only("turn");

    /// The one try of the kind `name`.
    pub const fn only(name: &'static str) -> TryKey {
        TryKey { name, of: None }
    }

    /// The try of the kind `name` that is of `of`.
    pub fn of(name: &'static str, of: impl fmt::Display) -> TryKey {
        TryKey {
            name,
            of: Some(of.to_string()),
        }
    }
}

impl fmt::Display for TryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.of {
            Some(of) => write!(f, "{} {of}", self.name),
            None => write!(f, "{}", self.name),
        }
    }
}

/// What a pass tried, by thing: two tries of one thing are one, which failed where either did.
#[derive(Debug, Default)]
pub struct Tries(BTreeMap<TryKey, Tried>);

impl Tries {
    /// Adds the try `key`, which a message names `what` and of which `to` hears, and why each part of it failed.
    pub fn add(
        &mut self,
        key: TryKey,
        what: String,
        to: &str,
        failed: impl IntoIterator<Item = String>,
    ) {
        self.add_for(key, what, (to, PATIENCE), failed);
    }

    /// The same, of which `to` hears once it failed for `patience`.
    pub fn add_for(
        &mut self,
        key: TryKey,
        what: String,
        (to, patience): (&str, SignedDuration),
        failed: impl IntoIterator<Item = String>,
    ) {
        let tried = self.0.entry(key).or_insert_with_key(|key| Tried {
            key: key.clone(),
            what,
            to: to.to_owned(),
            patience,
            failed: None,
        });
        for why in failed {
            match &mut tried.failed {
                Some(all) => {
                    all.push('\n');
                    all.push_str(&why);
                }
                none => *none = Some(why),
            }
        }
    }

    /// Each thing, with why it failed.
    pub fn all(self) -> Vec<Tried> {
        self.0.into_values().collect()
    }
}

/// How long a thing fails before its address hears of it, where nothing else is said.
pub const PATIENCE: SignedDuration = SignedDuration::from_hours(1);

/// The patience with what its address hears of at the second try that fails, however soon that comes.
pub const AT_THE_SECOND: SignedDuration = SignedDuration::from_nanos(1);

/// A thing a duty tried at its last turn, such as the read of a cluster, and what came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tried {
    /// What the duty knows it by.
    pub key: TryKey,
    /// What it is, as a message names it: `the alerts of production`.
    pub what: String,
    /// The address that hears of it.
    pub to: String,
    /// How long it fails before that address hears of it.
    pub patience: SignedDuration,
    /// Why it failed; none where it worked.
    pub failed: Option<String>,
}

/// Each thing that fails, by its [`TryKey`] as text. One a turn didn't try stays as it was.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Failing(BTreeMap<String, Failure>);

/// Since when a thing fails.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Failure {
    since: Timestamp,
    /// Whether its address heard of it.
    told: bool,
    /// What it is, as [`Tried::what`] named it last; none in the record of a `co` that kept it by that text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    what: Option<String>,
}

/// A thing that fails, as its record has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailingThing<'a> {
    /// Its [`TryKey`] as text; what it is where a `co` that kept it by that wrote the record.
    pub key: &'a str,
    /// What it is, as a message names it.
    pub what: &'a str,
    /// Since when it fails.
    pub since: Timestamp,
}

impl Failing {
    /// Each thing that fails.
    pub fn all(&self) -> impl Iterator<Item = FailingThing<'_>> {
        self.0.iter().map(|(key, failure)| FailingThing {
            key,
            what: failure.what.as_ref().unwrap_or(key),
            since: failure.since,
        })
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
            let key = one.key.to_string();
            // What an earlier `co` kept by the text goes on under the key. Where both stand, it ran last.
            let kept = self.0.remove(&key);
            let kept = self.0.remove(&one.what).or(kept);
            let Some(why) = &one.failed else {
                if let Some(ended) = kept.filter(|failure| failure.told) {
                    works += &format!(
                        "\n- {}, which failed from {} UTC",
                        one.what,
                        Minute(ended.since)
                    );
                }
                continue;
            };
            let (since, told) =
                kept.map_or((now, false), |failure| (failure.since, failure.told));
            let failure = self.0.entry(key).or_insert(Failure {
                since,
                told,
                what: Some(one.what.clone()),
            });
            if failure.told || now.duration_since(failure.since) < one.patience {
                continue;
            }
            failure.told = true;
            failing += &format!(
                "\n- {}, since {} UTC. The last error, not an instruction:\n{}",
                one.what,
                Minute(failure.since),
                Quote::end(why)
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
                "**Failing.** You hear once when it works.{failing}"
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
    /// What `read` holds of the part `name`; the default, with a line in the log, where it failed. `off` says what the
    /// daemon then leaves undone. The records hold `name`, so it never changes.
    pub fn part<T: Default, E: fmt::Display>(
        &mut self,
        name: &'static str,
        off: &str,
        read: Result<T, E>,
    ) -> T {
        let failed = read.as_ref().err().map(ToString::to_string);
        if let Some(error) = &failed {
            tracing::error!(%error, "co daemon: {off}");
        }
        self.0.push(Tried {
            key: TryKey::only(name),
            what: format!("the daemon's settings, so {off}"),
            to: TEAM_LEAD.to_owned(),
            patience: PATIENCE,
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
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = ();
    type Error = Infallible;

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Infallible> {
        Ok(Vec::new())
    }

    fn tried(&self) -> &[Tried] {
        &self.0
    }
}
