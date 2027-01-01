//! The safeguard stops duty: each pass reads the members' transcripts past where the last pass stopped, and tells who
//! runs each member's open rows of an answer Claude Code's safeguards refused, once per refused message. A note names
//! the member, the time, the models and the rows, never the question.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    path::PathBuf,
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    MANAGER,
    Minute,
};
use co_messages::messages::record::Wake;
use co_session::{
    refusal::{
        After,
        Refusals,
        Stop,
    },
    transcript::Transcript,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    Tell,
};

/// How long after a pass the next one reads the transcripts.
const EVERY: Duration = Duration::from_secs(60);
/// The manager's rule every note carries.
const RULE: &str =
    "The question is not sent again, nor given to another member in other words.";

/// An open plan row a member owns, and who runs its task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The task's id.
    pub task: String,
    /// The row's id.
    pub row: String,
    /// The task's team lead, else its manager.
    pub lead: String,
}

/// Where a pass finds the members it reads and who hears of their stops.
pub trait Staffed {
    /// Each member's name and current transcript; a member whose session wrote none is left out.
    fn transcripts(&self) -> Vec<(String, Transcript)>;

    /// The open rows `member` owns in the open tasks' plans.
    fn rows(&self, member: &str) -> Vec<Row>;
}

/// The safeguard stops duty over the members `staff` names.
pub struct Safeguards<S> {
    /// The members, their transcripts and their rows.
    pub staff: S,
}

/// What the safeguard stops duty keeps between passes.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SafeguardsTold {
    /// When the last pass ran; none before the first, which records every stop as told and tells none.
    #[serde(default)]
    pub passed: Option<SystemTime>,
    /// Each current transcript's place and the refusal waiting on its outcome, by path.
    #[serde(default)]
    pub read: BTreeMap<PathBuf, Refusals>,
    /// The ids of the refused messages recorded as told.
    #[serde(default)]
    pub told: BTreeSet<String>,
}

impl<S: Staffed> Safeguards<S> {
    /// The notes of `member`'s stop: one to each lead of its open rows, the manager in place of the member itself, and
    /// to the manager alone when it owns none.
    fn notes(&self, member: &str, stop: &Stop) -> Vec<Tell> {
        let rows = self.staff.rows(member);
        let at = Timestamp::try_from(stop.refusal.at)
            .map_or_else(|_| "?".to_owned(), |at| format!("{} UTC", Minute(at)));
        let model = &stop.refusal.model;
        let after = match &stop.after {
            After::Switched(to) => {
                format!("Claude Code went on with {to} in place of {model}")
            }
            After::Unanswered => {
                format!("{model}'s retry was refused too, and the turn ended unanswered")
            }
        };
        let owned = if rows.is_empty() {
            "no open rows".to_owned()
        } else {
            let named: Vec<String> = rows
                .iter()
                .map(|row| format!("{} {}", row.task, row.row))
                .collect();
            format!("open rows: {}", named.join(", "))
        };
        let text = format!(
            "{member}: Claude Code's safeguards refused an answer of {model} at {at} ({owned}); {after}. {RULE}"
        );
        let mut to: BTreeSet<&str> = rows.iter().map(|row| row.lead.as_str()).collect();
        if to.remove(member) || to.is_empty() {
            to.insert(MANAGER);
        }
        to.into_iter()
            .map(|address| Tell::notice(address, text.clone(), Wake::Now))
            .collect()
    }
}

impl<S: Staffed + Send + 'static> Duty for Safeguards<S> {
    const NAME: &'static str = "safeguards";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = SafeguardsTold;
    type Error = Infallible;

    /// Reads each current transcript past its place. A stop is news after the first pass, unless its id was told; in a
    /// transcript met with no place, only a stop dated at or after the last pass is, so a restarted conversation's
    /// copied lines tell nothing again. A transcript that does not read keeps its place for the next pass.
    fn pass(
        &mut self,
        told: &mut SafeguardsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        let last = told.passed;
        let mut read = BTreeMap::new();
        let mut tells = Vec::new();
        for (member, transcript) in self.staff.transcripts() {
            let path = transcript.path().to_owned();
            let kept = told.read.remove(&path);
            let fresh = kept.is_none();
            let refused = match transcript.refused(kept.clone().unwrap_or_default()) {
                Ok(refused) => refused,
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "co daemon: a transcript's refusals do not read");
                    if let Some(kept) = kept {
                        read.insert(path, kept);
                    }
                    continue;
                }
            };
            for stop in refused.stops {
                let news = last.is_some_and(|last| !fresh || stop.refusal.at >= last);
                if told.told.insert(stop.refusal.id.clone()) && news {
                    tells.extend(self.notes(&member, &stop));
                }
            }
            read.insert(path, refused.kept);
        }
        told.read = read;
        told.passed = Some(SystemTime::from(now));
        Ok(tells)
    }
}
