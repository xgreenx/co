//! The company's ranked list of open tasks: the manager's order of the feature tasks and of the
//! tooling tasks, and the rank each open task shows from them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use co_core::{At, PythonJson, Refusal, json_lines};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::store::{Store, StoreError};
use crate::task::{Listing, Tasks};

/// The folder of the ranks log.
pub const FOLDER: &str = "ranks";

/// A kind of open task the manager orders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A feature task.
    Feature,
    /// A tooling task.
    Tooling,
}

impl Kind {
    /// Every kind.
    const ALL: [Kind; 2] = [Kind::Feature, Kind::Tooling];

    /// The kind that is not this one.
    fn other(self) -> Kind {
        match self {
            Kind::Feature => Kind::Tooling,
            Kind::Tooling => Kind::Feature,
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Kind::Feature => "feature",
            Kind::Tooling => "tooling",
        })
    }
}

impl FromStr for Kind {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Kind, Refusal> {
        Kind::ALL
            .into_iter()
            .find(|kind| kind.to_string() == text)
            .ok_or_else(|| Refusal::new(format!("no kind {text:?}; kinds: feature, tooling")))
    }
}

/// The place an open task shows in the company's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Rank {
    /// The first open feature: 1.
    First,
    /// A tooling task, by its place among the open ones: 2.1, 2.2, …
    Tooling(usize),
    /// Each later open feature, by the number it shows: 3, 4, …
    Later(usize),
}

impl fmt::Display for Rank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rank::First => f.write_str("1"),
            Rank::Tooling(place) => write!(f, "2.{place}"),
            Rank::Later(shown) => write!(f, "{shown}"),
        }
    }
}

/// A text that names no rank.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("no rank {0:?}: 1, 2.N or N")]
pub struct RankTextError(String);

impl FromStr for Rank {
    type Err = RankTextError;

    fn from_str(text: &str) -> Result<Rank, RankTextError> {
        let error = || RankTextError(text.to_owned());
        if text == "1" {
            return Ok(Rank::First);
        }
        match text.split_once('.') {
            Some(("2", place)) => place.parse().map(Rank::Tooling).map_err(|_| error()),
            Some(_) => Err(error()),
            None => text.parse().map(Rank::Later).map_err(|_| error()),
        }
    }
}

impl TryFrom<String> for Rank {
    type Error = RankTextError;

    fn try_from(text: String) -> Result<Rank, RankTextError> {
        text.parse()
    }
}

impl From<Rank> for String {
    fn from(rank: Rank) -> String {
        rank.to_string()
    }
}

/// Why the ranks log reads as no order, or an order is not written.
#[derive(Debug, Error)]
pub enum RankError {
    /// The order is refused.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// A line of the log reads as no order.
    #[error("{FOLDER}/events.jsonl line {line}: {source}")]
    Line {
        /// Its number, from 1.
        line: usize,
        /// Why.
        source: serde_json::Error,
    },
    /// An order writes as no line.
    #[error("an order writes as no line: {0}")]
    Unwritten(#[source] serde_json::Error),
    /// The store could not be read or written.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<RankError> for Refusal {
    fn from(error: RankError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// The version of the ranks log's lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
struct Version;

impl TryFrom<u32> for Version {
    type Error = String;

    fn try_from(v: u32) -> Result<Version, String> {
        match v {
            1 => Ok(Version),
            v => Err(format!("version {v}, where co reads version 1")),
        }
    }
}

impl From<Version> for u32 {
    fn from(_: Version) -> u32 {
        1
    }
}

/// The one kind of line the ranks log holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Ranked {
    /// The manager's whole order of one kind.
    Ranked,
}

/// A line of the ranks log: the manager's whole order of one kind, first to last, and when it was written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    v: Version,
    kind: Ranked,
    /// When it was written.
    pub at: At,
    /// The kind it orders.
    pub of: Kind,
    /// Its task ids, first to last.
    pub tasks: Vec<String>,
}

impl Order {
    /// The order of `of` the manager wrote at `at`.
    pub fn new(at: At, of: Kind, tasks: Vec<String>) -> Order {
        Order {
            v: Version,
            kind: Ranked::Ranked,
            at,
            of,
            tasks,
        }
    }

    /// The order as its line, without the line end, in the ranks log's layout.
    pub fn line(&self) -> Result<String, serde_json::Error> {
        PythonJson { ascii: true }.write(self)
    }
}

impl FromStr for Order {
    type Err = serde_json::Error;

    fn from_str(line: &str) -> Result<Order, serde_json::Error> {
        serde_json::from_str(line)
    }
}

/// What a reader takes of a ranks-log line: an order's kind and task ids. Its version and time go unread, and a line of
/// another kind is passed over.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Entry {
    /// An order, of the kind it names as written.
    Ranked {
        /// The kind it orders, which may be none co knows.
        of: String,
        /// Its task ids, first to last.
        tasks: Vec<String>,
    },
    /// A line of another kind.
    #[serde(other)]
    Other,
}

/// The newest order the manager wrote for each kind, its task ids first to last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ranks {
    orders: BTreeMap<Kind, Vec<String>>,
}

impl FromStr for Ranks {
    type Err = RankError;

    /// The orders the ranks log `text` holds, each kind's newest line standing. A line that is no JSON object with a
    /// kind is refused; an order of a kind co does not rank is passed over.
    fn from_str(text: &str) -> Result<Ranks, RankError> {
        let mut orders = BTreeMap::new();
        for (number, line) in json_lines(text).into_iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let entry = serde_json::from_str(line).map_err(|source| RankError::Line {
                line: number + 1,
                source,
            })?;
            if let Entry::Ranked { of, tasks } = entry
                && let Ok(of) = of.parse::<Kind>()
            {
                orders.insert(of, tasks);
            }
        }
        Ok(Ranks { orders })
    }
}

impl Ranks {
    /// The orders in `store`'s ranks log.
    pub fn of(store: &Store) -> Result<Ranks, RankError> {
        store.read_log(FOLDER)?.parse()
    }

    /// The manager's order of `kind`, first to last; empty when there is none.
    pub fn order(&self, kind: Kind) -> &[String] {
        self.orders.get(&kind).map_or(&[], Vec::as_slice)
    }

    /// Each ranked open task's rank: the first open feature is 1, the tooling tasks 2.1, 2.2, … in their order, and
    /// the other open features 3, 4, …. A closed task drops out, so when feature 1 closes the next feature is 1 and
    /// tooling stays 2.
    pub fn shown(&self, open: &BTreeSet<String>) -> BTreeMap<String, Rank> {
        let ordered = |kind| self.order(kind).iter().filter(|id| open.contains(*id));
        let tooling = ordered(Kind::Tooling)
            .zip(1..)
            .map(|(id, place)| (id.clone(), Rank::Tooling(place)));
        let features = ordered(Kind::Feature).zip(0..).map(|(id, place)| match place {
            0 => (id.clone(), Rank::First),
            place => (id.clone(), Rank::Later(place + 2)),
        });
        tooling.chain(features).collect()
    }

    /// `ids` in rank order: the ranked open tasks first, then the rest by id.
    pub fn ordered<'i>(&self, open: &BTreeSet<String>, ids: impl IntoIterator<Item = &'i str>) -> Vec<&'i str> {
        let shown = self.shown(open);
        let mut ordered: Vec<&str> = ids.into_iter().collect();
        ordered.sort_by_key(|id| (!shown.contains_key(*id), shown.get(*id).copied(), *id));
        ordered
    }

    /// These orders with `kind`'s replaced by `ids`, and the lines that write the change: `kind`'s, and the other
    /// kind's without `ids` where it held one of them, so a task moved to `kind` leaves its old one in the same write.
    fn with(&self, kind: Kind, ids: &[String], at: At) -> Result<(Ranks, Vec<String>), RankError> {
        let held = self.order(kind.other());
        let kept: Vec<String> = held.iter().filter(|id| !ids.contains(id)).cloned().collect();
        let mut changed = vec![(kind, ids.to_vec())];
        if kept.len() != held.len() {
            changed.push((kind.other(), kept));
        }
        let mut ranks = self.clone();
        let mut lines = Vec::new();
        for (of, tasks) in changed {
            lines.push(Order::new(at, of, tasks.clone()).line().map_err(RankError::Unwritten)?);
            ranks.orders.insert(of, tasks);
        }
        Ok((ranks, lines))
    }
}

impl Listing {
    /// Refuses `ids` as the order of `kind` when the list is empty or repeats an id, or names a task this listing
    /// does not hold or holds closed.
    fn rankable(&self, kind: Kind, ids: &[String]) -> Result<(), Refusal> {
        let open = self.open();
        let known: BTreeSet<&str> = self.tasks.iter().map(|task| task.id.as_str()).collect();
        let named = |ids: Vec<&str>| ids.join(", ");
        if ids.is_empty() {
            return Err(Refusal::new(format!(
                "name the {kind} tasks in their order, first to last"
            )));
        }
        let repeated: BTreeSet<&str> = ids
            .iter()
            .filter(|id| ids.iter().filter(|other| other == id).count() > 1)
            .map(String::as_str)
            .collect();
        if !repeated.is_empty() {
            return Err(Refusal::new(format!(
                "{} named twice; each task holds one place",
                named(repeated.into_iter().collect())
            )));
        }
        let unknown: Vec<&str> = ids
            .iter()
            .map(String::as_str)
            .filter(|id| !known.contains(id))
            .collect();
        if !unknown.is_empty() {
            return Err(Refusal::new(format!("no task {}", named(unknown))));
        }
        let closed: Vec<&str> = ids
            .iter()
            .map(String::as_str)
            .filter(|id| !open.contains(*id))
            .collect();
        if !closed.is_empty() {
            return Err(Refusal::new(format!(
                "{} closed; only open tasks are ranked",
                named(closed)
            )));
        }
        Ok(())
    }
}

impl Store {
    /// Writes the manager's whole order of `kind`, first to last, at `now`, and returns the ranks after it. A task is
    /// one kind or the other, so an id the other kind's order holds leaves it in the same write. An empty or repeated
    /// list, an id with no task and a closed task are refused, as the tasks stand under the write's lock.
    pub fn rank(&self, kind: Kind, ids: &[String], now: At) -> Result<Ranks, RankError> {
        self.write(|write| {
            write.tasks()?.rankable(kind, ids)?;
            let (ranks, lines) = write.read_log(FOLDER)?.parse::<Ranks>()?.with(kind, ids, now)?;
            write.add_lines(FOLDER, &lines, &format!("rank {kind}"))?;
            Ok(ranks)
        })
    }
}
