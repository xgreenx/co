//! The tools a session has, as its transcript lists them: Claude Code writes an entry whenever some come or go.

use std::{
    fs::File,
    io,
};

use co_core::IfThere as _;
use serde::Deserialize;

use crate::{
    backwards::Backwards,
    transcript::Transcript,
};

/// The kind of an entry that lists tools.
const LISTED: &[u8] = br#""deferred_tools_delta""#;

/// The fields read of an entry.
#[derive(Deserialize)]
struct Entry {
    attachment: Attachment,
}

/// What an entry holds: the tools that came and went, or another kind.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Attachment {
    DeferredToolsDelta(Delta),
    #[serde(other)]
    Other,
}

/// The tools an entry names.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delta {
    #[serde(default)]
    added_names: Vec<String>,
    #[serde(default)]
    readded_names: Vec<String>,
    #[serde(default)]
    removed_names: Vec<String>,
    /// Only the entry after a compaction has it, and that one lists every tool the session has.
    loaded_before_summary_names: Option<Vec<String>>,
}

impl Delta {
    /// Whether the session has a tool whose name starts with `prefix` after this entry; none where it doesn't say.
    fn has(&self, prefix: &str) -> Option<bool> {
        let named = |names: &[String]| names.iter().any(|name| name.starts_with(prefix));
        let whole = self.loaded_before_summary_names.as_deref();
        if named(&self.added_names)
            || named(&self.readded_names)
            || whole.is_some_and(named)
        {
            return Some(true);
        }
        (named(&self.removed_names) || whole.is_some()).then_some(false)
    }
}

impl Transcript {
    /// Whether the session has a tool whose name starts with `prefix`, by the last entry that says so. None where no
    /// entry lists tools, and of a transcript removed before the read.
    pub fn has_tool(&self, prefix: &str) -> io::Result<Option<bool>> {
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(None);
        };
        let end = file.metadata()?.len();
        let mut listed = None;
        for entry in Backwards::<Entry>::before(file, end, &[LISTED])? {
            let Attachment::DeferredToolsDelta(delta) = entry?.attachment else {
                continue;
            };
            if let Some(has) = delta.has(prefix) {
                return Ok(Some(has));
            }
            listed = Some(false);
        }
        Ok(listed)
    }
}
