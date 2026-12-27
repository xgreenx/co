//! Who runs a process, as the records of its machine tell it.

use co_core::{
    LauncherRoots,
    Proc,
    SessionRecords,
};

/// Who runs a process: the Claude Code session above it, else the harness member whose launcher it descends from.
#[derive(Clone)]
pub struct Callers {
    /// The records Claude Code keeps of its running claudes.
    pub records: SessionRecords,
    /// The harness members' launchers.
    pub launchers: LauncherRoots,
}

impl Callers {
    /// The session id and Claude session id of `chain`'s caller: the outermost Claude Code process's
    /// ([`SessionRecords::claude_session`]), else the session of the harness member whose launcher is an ancestor
    /// ([`LauncherRoots::session`]), which runs no Claude conversation.
    pub fn session(&self, chain: &[Proc]) -> Option<(String, Option<String>)> {
        self.records
            .claude_session(chain)
            .or_else(|| self.launchers.session(chain).map(|id| (id, None)))
    }
}
