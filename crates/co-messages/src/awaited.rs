//! The owner's list on the wire: what waits on the owner now. A manager adds an item and takes it off; a pull request's
//! merge, close or approval by the owner takes off the item that names it, and so does a workflow run's approval or
//! end. Every member reads the list, and a manager follows it.

use std::fmt;
use std::time::Duration;

use co_core::daemon::Route;
use co_core::{At, PullRequestRef, Refusal, RunRef};
use serde::{Deserialize, Serialize};

use crate::messages::record::Awaited;
pub use crate::messages::record::Recommend;

/// The version of the list's JSON line.
const VERSION: u8 = 1;

/// One item of the owner's list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// Its number, never used twice.
    pub n: u32,
    /// What the owner is asked to do.
    pub what: String,
    /// What the manager recommends.
    pub recommend: Recommend,
    /// What ends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// When it was added.
    pub since: At,
}

/// What ends an item by itself. On the wire it is its link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Link {
    /// A pull request: its merge, close or approval by the owner.
    PullRequest(PullRequestRef),
    /// A workflow run: its approval when it waits for one, else its end.
    Run(RunRef),
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Link::PullRequest(pr) => pr.fmt(f),
            Link::Run(run) => run.fmt(f),
        }
    }
}

impl From<&Awaited> for Item {
    fn from(item: &Awaited) -> Item {
        Item {
            n: item.n,
            what: item.what.clone(),
            recommend: item.recommend,
            link: match (&item.link, &item.run) {
                (Some(pr), _) => Some(Link::PullRequest(pr.clone())),
                (None, Some(run)) => Some(Link::Run(run.link.clone())),
                (None, None) => None,
            },
            since: item.at,
        }
    }
}

/// The owner's list as one JSON line: its version, then its items in the order added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// The line's version.
    pub v: u8,
    /// The items.
    pub items: Vec<Item>,
}

impl From<Vec<Item>> for Line {
    fn from(items: Vec<Item>) -> Line {
        Line { v: VERSION, items }
    }
}

impl Line {
    /// The line, its newline included.
    pub fn to_json(&self) -> Result<String, Refusal> {
        let line =
            serde_json::to_string(self).map_err(|e| Refusal::new(format!("the list does not write as JSON: {e}")))?;
        Ok(line + "\n")
    }
}

/// `wait.add`: a manager puts an item on the owner's list; the daemon refuses anyone else.
pub struct AddRoute;

impl Route for AddRoute {
    const NAME: &'static str = "wait.add";
    type Ask = Add;
    type Answer = Item;
}

/// An item to add.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Add {
    /// What the owner is asked to do, in one line.
    pub what: String,
    /// What the manager recommends.
    pub recommend: Recommend,
    /// What ends it.
    pub link: Option<Link>,
}

/// `wait.done`: a manager takes the item with this number off the owner's list, whichever manager added it.
pub struct DoneRoute;

impl Route for DoneRoute {
    const NAME: &'static str = "wait.done";
    type Ask = u32;
    type Answer = Item;
}

/// `wait.list`: the owner's list, for any member.
pub struct ListRoute;

impl Route for ListRoute {
    const NAME: &'static str = "wait.list";
    type Ask = ();
    type Answer = Vec<Item>;
    const WRITES: bool = false;
}

/// `wait.follow`: the owner's list once it differs from the one the caller holds, for a manager.
pub struct FollowRoute;

impl FollowRoute {
    /// The longest one ask waits, so a caller that went away holds the daemon's thread no longer.
    pub const POLL: Duration = Duration::from_secs(60);
}

impl Route for FollowRoute {
    const NAME: &'static str = "wait.follow";
    type Ask = Follow;
    type Answer = Followed;
    const WRITES: bool = false;
}

/// One `wait.follow` poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Follow {
    /// The [`Followed::List`] the caller holds, by its `changes`; none before its first.
    pub known: Option<u64>,
    /// How long it may wait, at most [`FollowRoute::POLL`].
    pub poll: Duration,
}

/// What a `wait.follow` poll found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Followed {
    /// The list as it stands, which the caller does not hold.
    List {
        /// How often it changed since the log's start, the next poll's `known`.
        changes: u64,
        /// Its items, in the order added.
        items: Vec<Item>,
    },
    /// The poll ended with no change.
    Unchanged,
    /// The caller is no manager.
    NotManager,
}
