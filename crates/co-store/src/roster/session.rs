//! The session running co, as a member id.

use std::ffi::OsStr;
use std::sync::Arc;

use co_core::{Env, HOST_SESSION, Home, LauncherRoots, Pid, Refusal, SessionRecords, System};
use co_session::session::SessionId;
use thiserror::Error;

/// The variable Claude Code gives its commands: the conversation's id.
const CLAUDE: &str = "CLAUDE_CODE_SESSION_ID";
/// The prefix of a desktop session's id.
const LOCAL: &str = "local_";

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

impl From<SessionError> for Refusal {
    fn from(error: SessionError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

impl Session {
    /// The forms [`Session::is_id`] takes, for a refusal to name.
    pub const ID_FORMS: &str = "a local_… id from the desktop app or a headless Claude session's id";

    /// Whether `value` is a session id: a desktop session's `local_…` id, its first character a lowercase letter or
    /// digit and the rest those or `-`, or a headless claude's lowercase uuid.
    pub fn is_id(value: &str) -> bool {
        match value.strip_prefix(LOCAL) {
            Some(rest) => {
                rest.bytes().next().is_some_and(|b| b != b'-')
                    && rest
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            }
            None => value.parse::<SessionId>().is_ok(),
        }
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
        let claude = named(CLAUDE).or_else(|| claude.filter(|claude| !claude.is_empty()).map(str::to_owned));
        let id = named(HOST_SESSION)
            .or_else(|| claude.clone())
            .ok_or(SessionError::Unnamed)?;
        Ok(Session { id, claude })
    }

    /// The session of the Claude Code process above this one, else of the harness member whose launcher runs it,
    /// read from the kernel, launchd and the records under `home`, so a command cannot pose as another member by
    /// setting its variables (issue 32).
    pub fn of_process(home: &Home) -> Result<Session, SessionError> {
        let callers =
            SessionRecords(home.claude_sessions()).with_launchers(LauncherRoots::of(home, Arc::new(System::default())));
        let (id, claude) = callers.session(&Pid::own().ancestors()).ok_or(SessionError::NoClaude)?;
        Ok(Session { id, claude })
    }
}
