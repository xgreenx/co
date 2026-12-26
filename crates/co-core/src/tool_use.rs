//! A tool call's id.

use serde::{
    Deserialize,
    Serialize,
};

/// Claude Code's id of a tool call, `toolu_…`, as the hook's input and the transcript's call and result carry it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ToolUseId(pub String);

impl ToolUseId {
    /// Whether a mod made the call: Claude Code gives its calls ids of their own.
    pub fn is_mods(&self) -> bool {
        self.0.starts_with("toolu_plugin_")
    }
}
