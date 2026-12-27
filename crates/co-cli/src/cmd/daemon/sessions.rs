//! Sessions of the company's AWS accounts, handed out to the members' calls of `aws`.

use std::path::PathBuf;

use co_command::aws::{
    AwsAccounts,
    AwsError,
    FILE,
    Session,
    SessionRoute,
    Sessions,
    Wanted,
};
use co_core::{
    Clock,
    CommandRunner,
    Env,
    Refusal,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
    },
};
use serde_json::value::RawValue;

use super::installed::Installed;
use crate::main_head::MainHead;

/// Hands out a session through the installed `co` alone, and to a member alone.
pub struct AwsSessions<R, C> {
    /// What signs in; none for a daemon over a copy of the store.
    pub sessions: Option<Sessions<R, C>>,
    /// The main checkout, whose main names the accounts.
    pub main: PathBuf,
    /// What git runs with there.
    pub env: Env,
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
        let main = MainHead::of(&self.env, &self.main);
        // One that was handed out by reviewed accounts goes out again while main still says the same: nothing is fetched.
        let known = main.pin().and_then(|head| Self::accounts(&main, &head));
        if let Some(session) = known
            .ok()
            .and_then(|known| sessions.handed(&known, &member, &wanted.profile))
        {
            return Ok(session);
        }
        let accounts = main.newest().and_then(|head| Self::accounts(&main, &head));
        let session = accounts.and_then(|accounts| {
            Ok(sessions.session(&accounts, &member, &wanted.profile)?)
        });
        // Who asked for what, never the session.
        match &session {
            Ok(_) => {
                tracing::info!(%member, profile = %wanted.profile, "co daemon: a session of AWS is handed out")
            }
            Err(error) => {
                tracing::warn!(%member, profile = %wanted.profile, %error, "co daemon: a session of AWS is refused");
            }
        }
        session
    }

    /// The accounts that `head`, a commit of the company's main, holds. The file names a program that the daemon starts, so an
    /// edit in the checkout's folder does not count.
    fn accounts(main: &MainHead<'_>, head: &str) -> Result<AwsAccounts, Refusal> {
        let file = format!("build/{FILE}");
        if main.files(head, &file)?.is_empty() {
            return Err(AwsError::NoAccounts.into());
        }
        Ok(AwsAccounts::read(&main.file(head, &file)?)?)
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
