//! How much of one hook's output reaches the session.

use serde::{
    Deserialize,
    Serialize,
};

/// The room left in a text, in the UTF-16 units Claude Code counts a hook's output in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HookRoom(usize);

impl HookRoom {
    /// The characters of one hook's output Claude Code 2.1.353 hands the session; of a longer output the session
    /// reads the first 2 KB and the name of a file.
    pub const KEPT: usize = 10_000;

    /// One hook's whole output.
    pub fn hook() -> HookRoom {
        HookRoom(HookRoom::KEPT)
    }

    /// The room of a text that may have `units`.
    pub fn of(units: usize) -> HookRoom {
        HookRoom(units)
    }

    /// The room of a text that nobody reads.
    pub fn none() -> HookRoom {
        HookRoom(0)
    }

    /// The room of a text no hook prints.
    pub fn endless() -> HookRoom {
        HookRoom(usize::MAX)
    }

    /// How many units are left.
    pub fn left(self) -> usize {
        self.0
    }

    /// Whether `text` fits, taking its room when it does.
    pub fn take(&mut self, text: &str) -> bool {
        let left = self.0.checked_sub(text.encode_utf16().count());
        self.0 = left.unwrap_or(self.0);
        left.is_some()
    }

    /// One of `among` equal shares of the room left; all of it for none.
    pub fn share(self, among: usize) -> HookRoom {
        HookRoom(self.0 / among.max(1))
    }

    /// The room left but for `kept` characters; none where it has no more than these.
    pub fn less(self, kept: usize) -> HookRoom {
        HookRoom(self.0.saturating_sub(kept))
    }

    /// Half of the room left.
    pub fn half(self) -> HookRoom {
        HookRoom(self.0 / 2)
    }
}
