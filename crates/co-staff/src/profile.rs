//! The session profile a woken member's claude starts with: no built-in tool its role does not use, no MCP server but
//! those of `wake.toml` and of its role, its role's effort, and its own work folder as the one directory beside its
//! checkout. Every call of the session re-reads what it loads, so an unused tool's schema or a server's instructions
//! cost tokens on each call.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use co_core::{Home, WakeServers};
use co_store::roster::{Member, Roster, RosterError};
use co_store::store::Store;

/// Built-in tools no card uses: artifacts and designs, schedules and pushes to the owner's devices, notebooks, LSP,
/// the Skill tool (cards read a skill with cat), plugin and skill searches, and questions or plans for a person a wake
/// turn does not have.
pub const UNUSED_TOOLS: [&str; 23] = [
    "Artifact",
    "ArtifactComments",
    "ArtifactData",
    "DesignSync",
    "CronCreate",
    "CronDelete",
    "CronList",
    "ScheduleWakeup",
    "RemoteTrigger",
    "PushNotification",
    "SendUserFile",
    "NotebookEdit",
    "LSP",
    "Skill",
    "SearchPlugins",
    "SuggestPluginInstall",
    "SuggestSkills",
    "ListPlugins",
    "ListSkills",
    "SearchSkills",
    "AskUserQuestion",
    "EnterPlanMode",
    "ExitPlanMode",
];

/// The roles whose card calls an MCP server: on-call answers the alerting service, and the process contractor reads
/// sessions through the app's session tools. Every other role's session loads those of `wake.toml` alone.
pub const MCP_ROLES: [&str; 2] = ["on-call", "process-contractor"];

/// The roles that work at high effort, every other role at medium. A resumed claude does not take the effort
/// its conversation ran at.
pub const HIGH_EFFORT: [&str; 4] = ["team-lead", "reviewer", "architect", "security-auditor"];

/// A member's name and role, which decide its session's flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    name: String,
    role: String,
}

impl Profile {
    /// The profile of a member of a name and a role.
    pub fn new(name: impl Into<String>, role: impl Into<String>) -> Profile {
        Profile {
            name: name.into(),
            role: role.into(),
        }
    }

    /// The profile of a standing member.
    pub fn of(member: &Member) -> Profile {
        Profile::new(&member.name, &member.role)
    }

    /// The flags of the wake of the member whose session is `session`, as `store`'s staff has it; none for a session
    /// the staff does not hold.
    pub fn flags(
        store: &Store,
        session: &str,
        home: &Home,
        servers: &WakeServers,
    ) -> Result<Vec<OsString>, RosterError> {
        let roster = Roster::of(store)?;
        Ok(roster
            .by_session(session)
            .map(|member| Profile::of(member).argv(home, servers))
            .unwrap_or_default())
    }

    /// The member's own work folder under `home`, its clones inside it; none for a name that is no plain segment
    /// (`[a-z0-9]+(-[a-z0-9]+)*`), one of the company's own folders there, or a folder that is a link, which could
    /// point at a parent.
    pub fn folder(&self, home: &Home) -> Option<PathBuf> {
        let plain = self
            .name
            .split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
        let reserved = [home.watcher(), home.review_pass()]
            .iter()
            .any(|folder| folder.file_name().is_some_and(|name| *name == *self.name));
        if !plain || reserved {
            return None;
        }
        let folder = home.work().join(&self.name);
        // The link itself, never its target: a linked folder is refused.
        let own = fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir());
        own.then_some(folder)
    }

    /// The flags `claude` starts with: the unused tools refused, the role's effort, the user's MCP servers only for a
    /// role that calls one, `servers` for every role, and the work folder as an added directory when it exists. Each
    /// list is one `=` token: these options take several values, and a prompt after a spaced list would be read as one
    /// more.
    pub fn argv(&self, home: &Home, servers: &WakeServers) -> Vec<OsString> {
        let mut flags = vec![OsString::from(format!("--disallowedTools={}", UNUSED_TOOLS.join(",")))];
        let high = HIGH_EFFORT.contains(&self.role.as_str());
        flags.extend(["--effort", if high { "high" } else { "medium" }].map(OsString::from));
        if !MCP_ROLES.contains(&self.role.as_str()) {
            flags.push(OsString::from("--strict-mcp-config"));
        }
        if !servers.is_empty() {
            flags.push(OsString::from(format!("--mcp-config={servers}")));
        }
        if let Some(folder) = self.folder(home) {
            let mut flag = OsString::from("--add-dir=");
            flag.push(folder);
            flags.push(flag);
        }
        flags
    }
}
