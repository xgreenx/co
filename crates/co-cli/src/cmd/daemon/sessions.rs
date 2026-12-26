//! Sessions of the company's AWS accounts, handed out to the members' calls of `aws`.

use co_command::aws::{AwsAccounts, AwsError, Session, SessionRoute, Sessions, Wanted};
use co_core::daemon::{Caller, Handler, Reply, Route as _};
use co_core::{Build, Clock, CommandRunner, Refusal};
use serde_json::value::RawValue;

use super::installed::Installed;

/// Hands out a session through the installed `co` alone, and to a member alone.
pub struct AwsSessions<R, C> {
    /// What signs in; none for a daemon over a copy of the store.
    pub sessions: Option<Sessions<R, C>>,
    /// Names the accounts, read at each ask.
    pub build: Build,
    /// Which callers may have one.
    pub installed: Installed,
}

impl<R: CommandRunner, C: Clock> AwsSessions<R, C> {
    /// The session `wanted`, for the member that the kernel's record of the caller leads to.
    fn session(&self, caller: &Caller, wanted: &Wanted) -> Result<Session, Refusal> {
        self.installed.asker(caller)?;
        let member = self.installed.identify.asking(caller)?.name.to_string();
        let Some(sessions) = &self.sessions else {
            return Err(Refusal::new(
                "a daemon over a copy of the store hands out no session of AWS",
            ));
        };
        let accounts = AwsAccounts::of(&self.build).and_then(|accounts| accounts.ok_or(AwsError::NoAccounts));
        let session = accounts.and_then(|accounts| sessions.session(&accounts, &member, &wanted.profile));
        // Who asked for what, never the session.
        match &session {
            Ok(_) => tracing::info!(%member, profile = %wanted.profile, "co daemon: a session of AWS is handed out"),
            Err(error) => {
                tracing::warn!(%member, profile = %wanted.profile, %error, "co daemon: a session of AWS is refused");
            }
        }
        Ok(session?)
    }
}

impl<R, C> Handler for AwsSessions<R, C>
where
    R: CommandRunner + Send + Sync,
    C: Clock + Send + Sync,
{
    fn routes(&self) -> &'static [&'static str] {
        &[SessionRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        SessionRoute::reply(ask, |wanted| self.session(caller, &wanted))
    }
}
