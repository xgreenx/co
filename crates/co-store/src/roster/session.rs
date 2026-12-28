//! The session running co, as a member id.

use std::{
    ffi::OsStr,
    sync::Arc,
};

use co_core::{
    CompanySession,
    Env,
    HOST_SESSION,
    Home,
    LauncherRoots,
    Pid,
    Refuses,
    SessionRecords,
    System,
    WATCHER,
    company::OWNER_WORD,
};
use thiserror::Error;

use super::{
    StartedPrograms,
    callers::Callers,
};

/// The variable Claude Code gives its commands: the conversation's id.
const CLAUDE: &str = "CLAUDE_CODE_SESSION_ID";

/// The session running co: the desktop app's `local_…` id when there is one, else Claude's session id, and that
/// conversation's id when known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// The member id.
    pub id: String,
    /// The Claude conversation's id.
    pub claude: Option<String>,
}

/// No session runs this co.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SessionError {
    /// Neither the environment nor the caller names one.
    #[error("no session id: run inside a Claude Code session")]
    Unnamed,
    /// No Claude Code process runs above this one, and no harness member's launcher.
    #[error("no Claude Code process above this one: run inside a Claude Code session")]
    NoClaude,
}

impl Refuses for SessionError {}

impl Session {
    /// The variables that name a session.
    pub const VARIABLES: [&str; 2] = [HOST_SESSION, CLAUDE];

    /// The forms [`Session::is_id`] takes, for a refusal to name.
    pub const ID_FORMS: &str =
        "a local_… id from the desktop app or a headless Claude session's id";

    /// The one under which the daemon writes what no member did.
    pub fn watcher() -> Session {
        Session {
            id: WATCHER.to_owned(),
            claude: None,
        }
    }

    /// The one under which the daemon writes what the owner did in a terminal of their own.
    pub fn owner() -> Session {
        Session {
            id: OWNER_WORD.to_owned(),
            claude: None,
        }
    }

    /// Whether `value` is a session id: a desktop session's `local_…` id, its first character a lowercase letter or
    /// digit and the rest those or `-`, or a headless claude's lowercase uuid.
    pub fn is_id(value: &str) -> bool {
        value.parse::<CompanySession>().is_ok()
    }

    /// The form [`Session::is_name`] takes, for a refusal to name.
    pub const NAME_FORM: &str = "lowercase letters, digits and dashes, as in the sidebar";

    /// Whether `value` is spelt as a session's name in the sidebar: lowercase letters, digits and dashes, opening with
    /// a letter or digit.
    pub fn is_name(value: &str) -> bool {
        let spelt = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        value.starts_with(spelt) && value.chars().all(|c| spelt(c) || c == '-')
    }

    /// The session `env` names: its host id, else its conversation's or `claude`; an empty one names none.
    pub fn from_env(env: &Env, claude: Option<&str>) -> Result<Session, SessionError> {
        let named = |key: &str| {
            env.0
                .get(OsStr::new(key))
                .and_then(|value| value.to_str())
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let claude = named(CLAUDE).or_else(|| {
            claude
                .filter(|claude| !claude.is_empty())
                .map(str::to_owned)
        });
        let id = named(HOST_SESSION)
            .or_else(|| claude.clone())
            .ok_or(SessionError::Unnamed)?;
        Ok(Session { id, claude })
    }

    /// The session of the member whose program somebody started above this one, else of the Claude Code process above it,
    /// else of the harness member whose launcher runs it, read from the kernel, launchd, `started` and the records under
    /// `home`, so a command cannot pose as another member by
    /// setting its variables (issue 32).
    pub fn of_process(
        home: &Home,
        started: Option<StartedPrograms>,
    ) -> Result<Session, SessionError> {
        let callers = Callers {
            records: SessionRecords(home.claude_sessions()),
            launchers: LauncherRoots::of(home, Arc::new(System::default())),
            started,
        };
        let (id, claude) = callers
            .session(&Pid::own().ancestors())
            .ok_or(SessionError::NoClaude)?;
        Ok(Session { id, claude })
    }
}
