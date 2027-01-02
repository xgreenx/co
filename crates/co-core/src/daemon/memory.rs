//! `daemon.memory`: what the daemon keeps in memory now, counted only when this route asks it. Each counted table
//! tells its kind, how many entries it holds, how many of those belong to an open request, the bytes it holds and the
//! bytes of its largest single entry, both an estimate each table makes of the buffers it owns. The answer also carries
//! the daemon's whole footprint, so the bytes no table names stand out as `HeldMemory::unnamed`. No text of a
//! conversation leaves the daemon: only counts and byte totals do.

use std::{
    cmp::Reverse,
    fmt,
};

use serde::{
    Deserialize,
    Serialize,
};

use crate::daemon::Route;

/// `daemon.memory`: what the daemon keeps in memory, counted on demand.
pub struct MemoryRoute;

impl Route for MemoryRoute {
    const NAME: &'static str = "daemon.memory";
    type Ask = ();
    type Answer = HeldMemory;
    const WRITES: bool = false;
}

/// What the daemon keeps in memory now: its whole footprint and the tables that counted themselves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldMemory {
    /// The bytes the whole daemon process holds, as `footprint` counts it; none where it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint: Option<u64>,
    /// The counted tables, the one that holds the most bytes first. Only some of what the daemon keeps is counted yet.
    pub tables: Vec<MemoryTable>,
}

impl HeldMemory {
    /// The footprint and the tables `counted` reported, each counting only itself, the one holding the most bytes
    /// first.
    pub fn of(footprint: Option<u64>, counted: &[&dyn CountsMemory]) -> HeldMemory {
        let mut tables: Vec<MemoryTable> =
            counted.iter().flat_map(|one| one.held()).collect();
        tables.sort_by_key(|table| Reverse(table.bytes));
        HeldMemory { footprint, tables }
    }

    /// The footprint bytes that no counted table names: the footprint less the counted tables' bytes. None without a
    /// footprint. It holds everything no table counts yet, and the overhead the tables leave out (the fixed size of
    /// each entry, the allocator's slack and the process's own image).
    pub fn unnamed(&self) -> Option<u64> {
        let counted: u64 = self.tables.iter().map(|table| table.bytes as u64).sum();
        self.footprint
            .map(|footprint| footprint.saturating_sub(counted))
    }
}

/// What one counted table holds now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryTable {
    /// Which table this counts.
    pub kind: MemoryKind,
    /// How many entries it holds.
    pub entries: usize,
    /// How many of `entries` belong to a request that is open, or whose state is not told yet; none for a table that
    /// is not kept by request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<usize>,
    /// The bytes it holds now, the estimate its table makes of the buffers it owns (the contents of its strings and
    /// vectors), not the fixed size of the entries themselves.
    pub bytes: usize,
    /// The bytes of its largest single entry, by the same estimate; none for an empty table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub largest: Option<usize>,
}

/// Which kept table a [`MemoryTable`] counts. Only the file diffs are counted yet; a reader of a newer daemon that
/// counts more reads a kind it does not know as [`MemoryKind::Other`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    /// The file diffs the standings keep for the open requests, whose patch text holds most of their bytes.
    GitHubFiles,
    /// A kind this build does not know, counted by a newer daemon.
    #[serde(other)]
    Other,
}

impl fmt::Display for MemoryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let said = match self {
            MemoryKind::GitHubFiles => "github file diffs",
            MemoryKind::Other => "other",
        };
        f.write_str(said)
    }
}

/// A table the daemon keeps in memory that counts itself on demand. It holds its own lock no longer than this count,
/// and reads no text of a conversation.
pub trait CountsMemory {
    /// What it holds now: one [`MemoryTable`], or several where it keeps several kinds of entry. An empty list for a
    /// table that holds nothing.
    fn held(&self) -> Vec<MemoryTable>;
}
