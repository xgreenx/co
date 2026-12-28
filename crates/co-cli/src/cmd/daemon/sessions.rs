//! Sessions of the company's AWS accounts, handed out to the members' calls of `aws`.

use std::{
    path::PathBuf,
    sync::Mutex,
};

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
    Whole as _,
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
    /// The accounts that were read last.
    pub read: LastRead,
}

/// The accounts that a commit of the company's main holds, by its id: they never change, so a second ask starts no git.
#[derive(Default)]
pub struct LastRead(Mutex<Option<(String, AwsAccounts)>>);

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
        let known = main.pin().and_then(|head| self.accounts(&main, &head));
        if let Some(session) = known
            .ok()
            .and_then(|known| sessions.handed(&known, &member, &wanted.profile))
        {
            return Ok(session);
        }
        let accounts = main.newest().and_then(|head| self.accounts(&main, &head));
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
    fn accounts(&self, main: &MainHead<'_>, head: &str) -> Result<AwsAccounts, Refusal> {
        let mut read = self.read.0.lock().whole();
        if let Some((_, accounts)) = read.as_ref().filter(|(at, _)| at == head) {
            return Ok(accounts.clone());
        }
        let file = format!("build/{FILE}");
        if main.files(head, &file)?.is_empty() {
            return Err(AwsError::NoAccounts.into());
        }
        let accounts = AwsAccounts::read(&main.file(head, &file)?)?;
        *read = Some((head.to_owned(), accounts.clone()));
        Ok(accounts)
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
