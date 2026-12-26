//! A build, or a look at the disk, while the disk is nearly full.

use std::sync::LazyLock;

use co_core::pattern;
use co_sys::FreeSpace as _;
use regex::Regex;

use crate::cmd::hook::triggers::called::Call;

/// A command that fills the disk or shows its space, where a command stands.
static MINDS: LazyLock<Regex> = pattern!(
    r"(?mx)(?:^|[;&|(]|--)\s*(?:\w+=\S+\s+)*(?:
        cargo\s+(?:\+\S+\s+)?(?:build|b|test|t|clippy|check|c|run|r|bench|nextest)
      | forge\s+(?:build|test|coverage)
      | df
    )(?:\s|$)"
);

impl Call {
    /// Whether it builds, or looks at the disk's space.
    pub(crate) fn minds_the_disk(&self) -> bool {
        MINDS.is_match(self.line())
    }

    /// The free bytes of the disk it ran on; none when they do not read.
    pub(crate) fn free(&self) -> Option<u64> {
        self.disk.as_deref()?.free_space().ok()
    }
}
