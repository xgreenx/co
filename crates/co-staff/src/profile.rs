//! The session profile a woken member's claude starts with: no built-in tool its role does not use, no MCP server but
//! those of `wake.toml` and of its role, its role's effort, and its own work folder as the one directory beside its
//! checkout. Every call of the session re-reads what it loads, so an unused tool's schema or a server's instructions
//! cost tokens on each call.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use co_core::{Build, Home, RoleSettings};
use co_store::roster::{Member, Roster, RosterError};
use co_store::store::Store;

use crate::servers::WakeServers;

/// The folder of review results in the work folder, where no member of its name works.
const PASSES: &str = "review-pass";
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

/// A member's name and its role's settings, which decide its session's flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    name: String,
    settings: RoleSettings,
}

impl Profile {
    /// The profile of a member of a name, whose role has `settings`.
    pub fn new(name: impl Into<String>, settings: RoleSettings) -> Profile {
        Profile {
            name: name.into(),
            settings,
        }
    }

    /// The profile of a standing member. Its role's settings are read in `build` anew, so a change of them holds from
    /// the next wake; where they do not read, or lack the role, the member wakes with the defaults.
    pub fn of(member: &Member, build: &Build) -> Profile {
        let (name, role) = (member.name.as_str(), member.role.as_str());
        let settings = match build.role_settings() {
            Ok(roles) => roles.get(role).copied().unwrap_or_else(|| {
                tracing::warn!(
                    member = name,
                    role,
                    "roles.toml has no such role: the default settings hold"
                );
                RoleSettings::default()
            }),
            Err(error) => {
                tracing::warn!(member = name, role, %error, "the roles do not read: the default settings hold");
                RoleSettings::default()
            }
        };
        Profile::new(name, settings)
    }

    /// The flags of the wake of the member whose session is `session`, as `store`'s staff has it and `build` sets its
    /// role; none for a session the staff does not hold.
    pub fn flags(
        store: &Store,
        session: &str,
        build: &Build,
        home: &Home,
        servers: &WakeServers,
    ) -> Result<Vec<OsString>, RosterError> {
        let roster = Roster::of(store)?;
        Ok(roster
            .by_session(session)
            .map(|member| Profile::of(member, build).argv(home, servers))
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
        let reserved = [home.watcher(), home.work().join(PASSES)]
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
    /// role that asks for them, `servers` for every role, and the work folder as an added directory when it exists. Each
    /// list is one `=` token: these options take several values, and a prompt after a spaced list would be read as one
    /// more.
    pub fn argv(&self, home: &Home, servers: &WakeServers) -> Vec<OsString> {
        let mut flags = vec![OsString::from(format!("--disallowedTools={}", UNUSED_TOOLS.join(",")))];
        // A resumed claude does not take the effort its conversation ran at.
        flags.extend(["--effort".to_owned(), self.settings.effort.to_string()].map(OsString::from));
        if !self.settings.user_servers {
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
