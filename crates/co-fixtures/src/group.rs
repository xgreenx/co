//! A process group that grows while it is killed.

/// Shell for the leader of a group that ignores SIGTERM and forks as fast as it can. Each child lives for a minute and holds
/// what the leader has open, so a pipe of theirs ends only once nobody of the group is left.
pub const FORKS: &str =
    "trap '' TERM; n=0; while [ $n -lt 200 ]; do sleep 60 & n=$((n + 1)); done; wait";

/// How often a test kills such a group: macOS misses a child in about one of four single kills.
pub const KILLS: usize = 30;
