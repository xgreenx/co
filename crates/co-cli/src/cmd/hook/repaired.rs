//! A Bash call that starts a container without a label, given the task's before it runs: for the members
//! `build/shell.toml` serves, with each change written down.

use std::{
    collections::BTreeMap,
    path::PathBuf,
};

use co_command::lock::Lock;
use co_core::{
    At,
    Build,
    ConfigError,
    Home,
    Refusal,
    ToolUseId,
};
use co_docker::Labels;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Company,
    cmd::{
        docker::Taker,
        hook::{
            labelled::Unlabelled,
            post::Kept,
        },
    },
};

/// The table in the build folder.
pub const FILE: &str = "shell.toml";

/// `build/shell.toml`: whose containers get a label, and whether a Bash line that names a closed path is refused. Without
/// the file, none is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellToml {
    /// Whether any container does.
    #[serde(default)]
    on: bool,
    /// The members, by name; without the list, every standing member and the manager.
    #[serde(default)]
    members: Option<Vec<String>>,
    /// Whether a line that names a path `.claude/settings.json` closes is refused.
    #[serde(default)]
    pub(crate) closed: bool,
    /// Whether a command whose check crashes is refused.
    #[serde(default)]
    pub(crate) refuse_crashed: bool,
    /// What a member does instead of using a path that a rule closes, by the rule as `.claude/settings.json` spells it.
    #[serde(default)]
    pub(crate) instead: BTreeMap<String, String>,
    /// The labels of a member's containers; without them none gets one.
    #[serde(default)]
    pub(crate) container: Option<Labels>,
    /// The lock of macOS that a member's commands start under; without it none does.
    #[serde(default)]
    pub(crate) lock: Option<Lock>,
}

impl ShellToml {
    /// The table in `build`, read live, so a change holds from the next command on.
    pub fn of(build: &Build) -> Result<ShellToml, ConfigError> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }

    /// Whether the containers of `member`, one of the staff or the manager, get one.
    fn serves(&self, member: &str) -> bool {
        self.members
            .as_ref()
            .is_none_or(|named| named.iter().any(|name| name == member))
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

/// One line changed, as the log at [`Repaired::log`] holds it.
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
    /// Where each changed line is written down under `home`, one JSON line each.
    pub fn log(home: &Home) -> PathBuf {
        home.state().join("lines-repaired.jsonl")
    }

    /// `call`'s line with a label on each container and written down, with what the member reads of it; none when each has
    /// one, its caller has no open row, or the settings leave the caller out.
    pub(crate) fn of(
        company: &Company<'_>,
        call: &Call<'_>,
    ) -> Result<Option<(Repaired, String)>, Refusal> {
        let settings = ShellToml::of(company.build())?;
        if !settings.on {
            return Ok(None);
        }
        let Some(labels) = &settings.container else {
            return Ok(None);
        };
        let bare = Unlabelled::of(call.line, labels);
        if bare.is_empty() {
            return Ok(None);
        }
        let store = company.reader()?;
        // The staff is one file; only for a session that is not on it are the tasks read, which name the manager.
        let member = match company.staff_member(store) {
            Some(member) => Some(member.name),
            None => company.manager(store)?,
        };
        let Some(member) = member.filter(|name| settings.serves(name)) else {
            return Ok(None);
        };
        let Some(task) = Taker(&member).task(store)? else {
            return Ok(None);
        };
        let repaired = Repaired {
            at: At::from(company.now()),
            member,
            conversation: call.conversation.map(str::to_owned),
            call: call.id.cloned(),
            written: call.line.to_owned(),
            ran: bare.labelled(call.line, &task),
        };
        let path = Repaired::log(company.home()?);
        Kept(&path)
            .append(&repaired)
            .map_err(|e| Refusal::new(format!("{}: {e}", path.display())))?;
        Ok(Some((repaired, bare.told(&task))))
    }
}
