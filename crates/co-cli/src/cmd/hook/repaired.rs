//! A Bash call whose line zsh would misread, or whose `git grep` would search no file of the folder it names, put right
//! before it runs, and one that starts a container without a label, given the task's: for the members `build/shell.toml`
//! serves, with each change written down.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use co_command::lock::Lock;
use co_core::{At, Build, ConfigError, Home, Refusal, ToolUseId};
use co_docker::Labels;
use co_watch::listed::FirstFew;
use serde::{Deserialize, Serialize};

use crate::Company;
use crate::cmd::hook::labelled::{Taker, Unlabelled};
use crate::cmd::hook::lines::Lines;
use crate::cmd::hook::misread::{Form, Misread, Repair};
use crate::cmd::hook::post::{Conversation, Kept};
use crate::cmd::hook::starred::Starred;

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

    /// Whether the lines of `member`, one of the staff or the manager, are put right.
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
    /// Where each line put right is written down under `home`, one JSON line each.
    pub fn log(home: &Home) -> PathBuf {
        home.state().join("lines-repaired.jsonl")
    }

    /// `call`'s line put right and written down, with what the member reads of it: each kind of misreading once a
    /// conversation, so a line whose every kind was told runs put right in silence. None when zsh and `git grep` read it
    /// as it is meant and each container it starts has a label or its caller no open row, or the settings leave the caller
    /// out.
    pub(crate) fn of(company: &Company<'_>, call: &Call<'_>) -> Result<Option<(Repaired, Option<String>)>, Refusal> {
        let settings = ShellToml::of(company.build())?;
        if !settings.on {
            return Ok(None);
        }
        let misread = Misread::of(call.line);
        let right = misread.put_right(call.line);
        let starred = Starred::of(&right);
        let right = starred.put_right(&right);
        let bare = settings.container.as_ref().map(|labels| Unlabelled::of(&right, labels));
        let bare = bare.filter(|bare| !bare.is_empty());
        if misread.repairs().is_empty() && starred.is_empty() && bare.is_none() {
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
        let mut told = Vec::new();
        if !starred.is_empty() {
            told.push(starred.told());
        }
        let mut ran = right.clone();
        if let Some(bare) = bare
            && let Some(task) = Taker(&member).task(store)?
        {
            ran = bare.labelled(&right, &task);
            told.push(bare.told(&task));
        }
        if ran == call.line {
            return Ok(None);
        }
        let repaired = Repaired {
            at: At::from(company.now()),
            member,
            conversation: call.conversation.map(str::to_owned),
            call: call.id.cloned(),
            written: call.line.to_owned(),
            ran,
        };
        let path = Repaired::log(company.home()?);
        Kept(&path)
            .append(&repaired)
            .map_err(|e| Refusal::new(format!("{}: {e}", path.display())))?;
        let untold = Repaired::untold(company.home()?, call.conversation, misread.repairs());
        if !untold.is_empty() {
            told.insert(0, Repaired::told(&untold));
        }
        Ok(Some((repaired, (!told.is_empty()).then(|| told.join(" ")))))
    }

    /// The places of `repairs` whose kind `conversation` was not told yet, each kind marked as told from now on. A
    /// conversation without a usable id, or whose mark does not write, is told every kind.
    fn untold<'r>(home: &Home, conversation: Option<&str>, repairs: &'r [Repair]) -> Vec<&'r Repair> {
        let Some(conversation) = conversation.and_then(|id| id.parse::<Conversation>().ok()) else {
            return repairs.iter().collect();
        };
        let lines = Lines::of(home);
        let forms: BTreeSet<Form> = repairs.iter().map(|repair| repair.form).collect();
        let new: BTreeSet<Form> = forms
            .into_iter()
            .filter(|form| {
                lines.mark(&conversation, form.mark()).unwrap_or_else(|error| {
                    tracing::warn!(%error, "co hook: the mark of a misreading told did not write");
                    true
                })
            })
            .collect();
        repairs.iter().filter(|repair| new.contains(&repair.form)).collect()
    }

    /// What the member reads of `repairs`: each place once, as it ran and as the line spells it.
    fn told(repairs: &[&Repair]) -> String {
        let mut places: Vec<String> = Vec::new();
        for Repair { written, ran, .. } in repairs.iter().copied() {
            let place = format!("`{ran}` for `{written}`");
            if !places.contains(&place) {
                places.push(place);
            }
        }
        format!(
            "zsh would have misread this command, so it ran with {}. The rest ran as you wrote it.",
            FirstFew::<NAMED>::of(places)
        )
    }
}
