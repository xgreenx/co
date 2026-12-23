//! A Bash call whose line zsh would misread, put right before it runs: for the members `build/shell.toml` names, with
//! each change written down.

use std::collections::BTreeMap;
use std::io;

use co_core::{At, Build, Clock as _, ConfigError, Refusal, SystemClock, ToolUseId};
use serde::{Deserialize, Serialize};

use crate::Company;
use crate::cmd::hook::misread::{Misread, Repair};
use crate::cmd::hook::post::Kept;

/// The table in the build folder.
pub const FILE: &str = "shell.toml";

/// How many of a line's changes the member reads.
const NAMED: usize = 5;

/// `build/shell.toml`: whose Bash lines are put right, and whether one that names a closed path is refused. Without the
/// file, none is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellToml {
    /// Whether any line is.
    #[serde(default)]
    on: bool,
    /// The members, by name.
    #[serde(default)]
    members: Vec<String>,
    /// Whether a line that names a path `.claude/settings.json` closes is refused.
    #[serde(default)]
    pub(crate) closed: bool,
    /// What a member does instead of using a path that a rule closes, by the rule as `.claude/settings.json` spells it.
    #[serde(default)]
    pub(crate) instead: BTreeMap<String, String>,
}

impl ShellToml {
    /// The table in `build`, read live, so a change holds from the next command on.
    pub fn of(build: &Build) -> Result<ShellToml, ConfigError> {
        let text = match build.text(FILE) {
            Err(ConfigError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(ShellToml::default());
            }
            read => read?,
        };
        toml::from_str(&text).map_err(|source| ConfigError::Toml {
            name: FILE.to_owned(),
            source: Box::new(source),
        })
    }
}

/// A Bash call before it runs.
pub(crate) struct Call<'c> {
    /// The line as the member wrote it.
    pub(crate) line: &'c str,
    /// The Claude conversation.
    pub(crate) conversation: Option<&'c str>,
    /// The tool call.
    pub(crate) id: Option<&'c ToolUseId>,
}

/// One line put right, as the log at [`co_core::Home::lines_repaired`] holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repaired {
    /// When.
    pub at: At,
    /// Whose line it is.
    pub member: String,
    /// The Claude conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    /// The tool call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<ToolUseId>,
    /// The line as the member wrote it.
    pub written: String,
    /// The line as it runs.
    pub ran: String,
}

impl Repaired {
    /// `call`'s line put right and written down, with what the member reads of it; none when zsh reads it as it is
    /// meant, or the settings name no such member.
    pub(crate) fn of(company: &Company<'_>, call: &Call<'_>) -> Result<Option<(Repaired, String)>, Refusal> {
        let settings = ShellToml::of(company.build())?;
        if !settings.on {
            return Ok(None);
        }
        let misread = Misread::of(call.line);
        if misread.repairs().is_empty() {
            return Ok(None);
        }
        let Some(member) = company.staff_member(company.reader()?) else {
            return Ok(None);
        };
        if !settings.members.contains(&member.name) {
            return Ok(None);
        }
        let repaired = Repaired {
            at: At::from(SystemClock.now()),
            member: member.name,
            conversation: call.conversation.map(str::to_owned),
            call: call.id.cloned(),
            written: call.line.to_owned(),
            ran: misread.put_right(call.line),
        };
        let path = company.home()?.lines_repaired();
        Kept(&path)
            .append(&repaired)
            .map_err(|e| Refusal::new(format!("{}: {e}", path.display())))?;
        Ok(Some((repaired, Repaired::told(misread.repairs()))))
    }

    /// What the member reads of `repairs`: each place once, as it ran and as the line spells it.
    fn told(repairs: &[Repair]) -> String {
        let mut places: Vec<String> = Vec::new();
        for Repair { written, ran, .. } in repairs {
            let place = format!("`{ran}` for `{written}`");
            if !places.contains(&place) {
                places.push(place);
            }
        }
        let more = match places.len().saturating_sub(NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        places.truncate(NAMED);
        format!(
            "zsh would have misread this command, so it ran with {}{more}. The rest ran as you wrote it.",
            places.join(", ")
        )
    }
}
