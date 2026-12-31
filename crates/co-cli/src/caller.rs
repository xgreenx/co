//! Who runs a command: its session, the member it is and the role it holds.

use co_core::{
    Home,
    Pid,
    Proc,
    Refusal,
    SessionRecords,
};
use co_store::{
    roster::{
        Directory,
        Member,
        Roster,
        Session,
        SessionError,
        StartedPrograms,
    },
    store::ReadStore,
};
use co_sys::Process;

use crate::Company;

impl Company<'_> {
    /// The home the user database names, whatever `HOME` says.
    pub(crate) fn user_home() -> Result<Home, Refusal> {
        Home::of_user().map_err(|e| Refusal::new(format!("no home folder: {e}")))
    }

    /// The session running the command: the one the environment names beside a `CO_STORE` folder, else the
    /// Claude Code process above, which a command cannot pose as by setting its variables. Its record is read under
    /// the home the user database names, never `HOME`: a headless claude is named by its record, so a home the
    /// command chose would name any session.
    pub fn session(&self) -> Result<&Session, Refusal> {
        if let Some(session) = self.session.get() {
            return Ok(session);
        }
        let session = match self.copy()? {
            Some(_) => Session::from_env(self.env, None),
            None => {
                let user = Company::user_home()?;
                Session::of_process(&user, self.started())
            }
        }?;
        Ok(self.session.get_or_init(|| session))
    }

    /// The Claude conversation the command runs in: the one the environment names beside a `CO_STORE` folder, else
    /// the one the Claude Code process above runs, started, resumed or cleared, as `store`'s staff log knows it; none
    /// outside one.
    pub fn conversation(&self, store: &ReadStore) -> Result<Option<String>, Refusal> {
        if self.copy()?.is_some() {
            return Ok(self.session()?.claude.clone());
        }
        self.conversation_by(&Roster::of(store)?)
    }

    /// [`Company::conversation`] by a `roster` that was read already.
    pub(crate) fn conversation_by(
        &self,
        roster: &Roster,
    ) -> Result<Option<String>, Refusal> {
        if self.chat.is_some() || self.copy()?.is_some() {
            return Ok(self.session()?.claude.clone());
        }
        let records = Company::user_records()?;
        Ok(roster.conversation(&records, &Pid::own().ancestors()))
    }

    /// Whether the claude that runs the command was started inside another one; beside a `CO_STORE` folder, which the
    /// environment names the session of, never.
    pub(crate) fn nested(&self) -> Result<bool, Refusal> {
        if self.chat.is_some() || self.copy()?.is_some() {
            return Ok(false);
        }
        Proc::nested(&Pid::own().ancestors()).ok_or_else(|| {
            Refusal::new(
                "the environment that this session's claude started with does not read",
            )
        })
    }

    /// The programs started as members, as the store's daemon records them; none where no store stands, so none has a
    /// member.
    pub(crate) fn started(&self) -> Option<StartedPrograms> {
        let state = self
            .state_dir()
            .inspect_err(
                |error| tracing::debug!(%error, "co: no store names a started program"),
            )
            .ok()?;
        Some(StartedPrograms::of(&state))
    }

    /// Claude Code's records of its running sessions, under [`Company::user_home`].
    pub(crate) fn user_records() -> Result<SessionRecords, Refusal> {
        Ok(SessionRecords(Company::user_home()?.claude_sessions()))
    }

    /// The caller's name as the company's directory in `store` gives it, or its session id when it is no member.
    pub fn caller(&self, store: &ReadStore) -> Result<String, Refusal> {
        Ok(Directory::caller(store, self.session()?)?)
    }

    /// The member on `store`'s staff whose session runs the command; none, logged, where the session or the staff does
    /// not read.
    pub fn staff_member(&self, store: &ReadStore) -> Option<Member> {
        let session = self
            .session()
            .inspect_err(|error| tracing::warn!(%error, "co: no session names a member"))
            .ok()?;
        let roster = Roster::of(store)
            .inspect_err(|error| tracing::warn!(%error, "co: the roster did not read"))
            .ok()?;
        roster.by_session(&session.id).cloned()
    }

    /// Whether the manager or a team lead types the command, or somebody in a terminal outside every session. Beside a
    /// `CO_STORE` folder a Claude Code session is neither, nor is a program started as a member of another store.
    /// Of the processes that no session names, one that a sandbox of macOS holds is neither, whatever its environment
    /// says. This tells sandboxed ones alone.
    pub(crate) fn is_lead_or_terminal(&self) -> Result<bool, Refusal> {
        let user = Company::user_home()?;
        let session = match Session::of_process(&user, self.started()) {
            Ok(_) if self.copy_folder().is_some() => return Ok(false),
            Ok(session) => session,
            Err(SessionError::NoClaude) => {
                if self.is_member_s(&user)? {
                    return Ok(false);
                }
                match Session::from_env(self.env, None) {
                    Ok(session) => session,
                    Err(_) => return Ok(true),
                }
            }
            Err(error) => return Err(Refusal::of(error)),
        };
        Ok(Directory::leads(self.reader()?, &session)?)
    }

    /// Whether the command, which no session under `user` runs, is a member's all the same: a sandbox of macOS holds it, or a
    /// program that somebody started as a member runs above it.
    fn is_member_s(&self, user: &Home) -> Result<bool, Refusal> {
        if Process(Pid::own().0).sandboxed() {
            return Ok(true);
        }
        let own = self.reader().inspect_err(
            |error| tracing::debug!(%error, "co: no store is the command's own"),
        );
        let own = own.ok().map(|store| store.root());
        let chain = Pid::own().ancestors();
        StartedPrograms::any(&user.state(), own, &chain)
            .map_err(|e| Refusal::new(format!("cannot tell who runs as a member: {e}")))
    }

    /// The name of the manager whose command it is, outside every sandbox: the one whose session runs it, or, typed in a
    /// terminal outside every session, the one whose session the environment names, else the company's. None for a
    /// command of anybody else's. Beside a `CO_STORE` folder no running session is a manager's, since whoever made the
    /// folder says there who is one.
    pub(crate) fn unsandboxed_manager(&self) -> Result<Option<String>, Refusal> {
        if Process(Pid::own().0).sandboxed() {
            return Ok(None);
        }
        let user = Company::user_home()?;
        let session = match Session::of_process(&user, self.started()) {
            Ok(_) if self.copy_folder().is_some() => return Ok(None),
            Ok(session) => Some(session),
            Err(SessionError::NoClaude) if self.is_member_s(&user)? => return Ok(None),
            Err(SessionError::NoClaude) => Session::from_env(self.env, None).ok(),
            Err(error) => return Err(Refusal::of(error)),
        };
        let directory = Directory::load(self.reader()?)?;
        let manager = match &session {
            Some(session) => directory.manager_in(session),
            None => directory.manager(),
        };
        Ok(manager.map(|member| directory.label(member).to_owned()))
    }

    /// The name of the manager whose session runs the command, as `store`'s tasks and staff give it; none for anybody
    /// else, and logged where no session is known.
    pub(crate) fn manager(&self, store: &ReadStore) -> Result<Option<String>, Refusal> {
        let Ok(session) = self
            .session()
            .inspect_err(|error| tracing::warn!(%error, "co: no session names a member"))
        else {
            return Ok(None);
        };
        let directory = Directory::load(store)?;
        Ok(directory
            .manager_in(session)
            .map(|member| directory.label(member).to_owned()))
    }
}
