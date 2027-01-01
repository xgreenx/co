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
    /// The servers that gave no tools, each with what it answered.
    #[serde(default)]
    failed_mcp_servers: Vec<Failed>,
}

/// A server that a session did not reach.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Failed {
    name: String,
    error: Option<String>,
    /// Some failures have this alone.
    error_code: Option<String>,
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
    /// The entries that list tools, the last first; none of a transcript removed before the read.
    fn listings(&self) -> io::Result<impl Iterator<Item = io::Result<Delta>>> {
        let entries = match File::open(self.path()).if_there()? {
            Some(file) => {
                let end = file.metadata()?.len();
                Some(Backwards::<Entry>::before(file, end, &[LISTED])?)
            }
            None => None,
        };
        Ok(entries
            .into_iter()
            .flatten()
            .filter_map(|entry| match entry {
                Ok(Entry {
                    attachment: Attachment::DeferredToolsDelta(delta),
                }) => Some(Ok(delta)),
                Ok(_) => None,
                Err(error) => Some(Err(error)),
            }))
    }

    /// Whether the session has a tool whose name starts with `prefix`, by the last entry that says so. None where no
    /// entry lists tools, and of a transcript removed before the read.
    pub fn has_tool(&self, prefix: &str) -> io::Result<Option<bool>> {
        let mut listed = None;
        for delta in self.listings()? {
            if let Some(has) = delta?.has(prefix) {
                return Ok(Some(has));
            }
            listed = Some(false);
        }
        Ok(listed)
    }

    /// What `server` answered when the session last failed to reach it, or the failure's code where it has no words. None
    /// where no entry says it since the session last had the server's tools.
    pub fn failure_of(&self, server: &str) -> io::Result<Option<String>> {
        let prefix = format!("mcp__{server}__");
        for delta in self.listings()? {
            let delta = delta?;
            let came = delta.has(&prefix) == Some(true);
            let mut failures = delta.failed_mcp_servers.into_iter();
            if let Some(failed) = failures.find(|failed| failed.name == server) {
                return Ok(failed.error.or(failed.error_code));
            }
            if came {
                break;
            }
        }
        Ok(None)
    }
}
