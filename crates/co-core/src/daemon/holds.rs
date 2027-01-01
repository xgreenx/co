//! `holds.read`: what the daemon keeps in memory now, each kept table counted only when this route asks it — its kind,
//! how many entries it holds, how many of those belong to an open request, the bytes it holds and the bytes of its
//! largest single entry, both an estimate each table makes of its own owned buffers. No text of a conversation leaves
//! the daemon: only counts and byte totals do.

use std::fmt;

use serde::{
    Deserialize,
    Serialize,
};

use crate::daemon::Route;

/// `holds.read`: what the daemon keeps in memory, counted on demand.
pub struct HoldsRoute;

impl Route for HoldsRoute {
    const NAME: &'static str = "holds.read";
    type Ask = ();
    type Answer = Holds;
    const WRITES: bool = false;
}

/// Every kept table the daemon counted, the one that holds the most bytes first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    /// The tables, most bytes first.
    pub tables: Vec<HeldTable>,
}

impl Holds {
    /// The tables `counted` reported, each counting only itself, sorted so the one that holds the most bytes stands
    /// first.
    pub fn of(counted: &[&dyn CountsHeld]) -> Holds {
        let mut tables: Vec<HeldTable> =
            counted.iter().flat_map(|one| one.held()).collect();
        tables.sort_by_key(|table| std::cmp::Reverse(table.bytes));
        Holds { tables }
    }
}

/// What one kept table holds now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldTable {
    /// Which table this counts.
    pub kind: HeldKind,
    /// How many entries it holds.
    pub entries: usize,
    /// How many of `entries` belong to an open request; none for a table that is not kept by request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<usize>,
    /// The bytes it holds now, the estimate its table makes of the buffers it owns (the contents of its strings and
    /// vectors), not the fixed size of the entries themselves.
    pub bytes: usize,
    /// The bytes of its largest single entry, by the same estimate; none for an empty table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub largest: Option<usize>,
}

/// Which kept table a [`HeldTable`] counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeldKind {
    /// What GitHub last told of each open request but for the file diffs: its checks, merge and push.
    GitHubStandings,
    /// The file diffs read of each request, whose patch text holds most of their bytes.
    GitHubFiles,
    /// What GitHub last told of the checks at each request's head.
    GitHubChecks,
    /// Which earlier verdicts count at each request's head.
    GitHubCarry,
    /// What can wait on the owner, by request.
    GitHubWaiting,
    /// The read-state of each transcript the daemon has judged.
    TranscriptReads,
    /// The folded message log.
    Mailroom,
}

impl fmt::Display for HeldKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let said = match self {
            HeldKind::GitHubStandings => "github standings",
            HeldKind::GitHubFiles => "github file diffs",
            HeldKind::GitHubChecks => "github checks",
            HeldKind::GitHubCarry => "github carried verdicts",
            HeldKind::GitHubWaiting => "github waiting",
            HeldKind::TranscriptReads => "transcript reads",
            HeldKind::Mailroom => "mailroom index",
        };
        f.write_str(said)
    }
}

/// A table the daemon keeps in memory that counts itself on demand. It holds its own lock no longer than this count,
/// and reads no text of a conversation.
pub trait CountsHeld {
    /// What it holds now: one [`HeldTable`], or several where it keeps several kinds of entry. An empty list for a
    /// table that holds nothing.
    fn held(&self) -> Vec<HeldTable>;
}
