//! Who runs a process, as the records of its machine tell it.

use super::StartedPrograms;
use co_core::{
    LauncherRoots,
    Proc,
    SessionRecords,
};

/// Who runs a process: the member whose program somebody started above it, else the Claude Code session above it, else
/// the harness member whose launcher it descends from.
#[derive(Clone)]
pub struct Callers {
    /// The records Claude Code keeps of its running claudes.
    pub records: SessionRecords,
    /// The harness members' launchers.
    pub launchers: LauncherRoots,
    /// The programs started as members of the store; none where no store stands.
    pub started: Option<StartedPrograms>,
}

impl Callers {
    /// The session id and Claude session id of `chain`'s caller: the started program's ([`StartedPrograms::session`]),
    /// with the conversation of a claude in it, else the outermost Claude Code process's
    /// ([`SessionRecords::claude_session`]), else the session of the harness member whose launcher is an ancestor
    /// ([`LauncherRoots::session`]), which runs no Claude conversation.
    pub fn session(&self, chain: &[Proc]) -> Option<(String, Option<String>)> {
        let claude = self.records.claude_session(chain);
        if let Some(id) = self
            .started
            .as_ref()
            .and_then(|started| started.session(chain))
        {
            return Some((id, claude.and_then(|(_, conversation)| conversation)));
        }
        claude.or_else(|| self.launchers.session(chain).map(|id| (id, None)))
    }
}
