//! The owner's sign-in at the page.

use std::sync::Arc;

use co_core::{
    Refusal,
    System,
};
use co_messages::door::{
    Company as SignInCompany,
    DoorNews,
    Passkeys,
    Providers,
    SignInDesk,
    SignIns,
    Turns,
};
use co_shown::{
    PageFile,
    Site,
};

use crate::cmd::{
    daemon::{
        Daemon,
        common::Common,
    },
    page::secret::PageSecretAt,
};

impl Common<'_> {
    /// The owner's sign-in at the page, by the settings as origin's main holds them; none, with an error
    /// in the log, where they do not read, and none where they name no sign-in.
    pub fn sign_in(&self) -> Option<SignInDesk> {
        let desk = self.sign_in_desk();
        let desk = desk.inspect_err(|error| tracing::error!(%error, "co daemon: nobody signs in at the owner's page"));
        desk.ok().flatten()
    }

    fn sign_in_desk(&self) -> Result<Option<SignInDesk>, Refusal> {
        let Daemon {
            build, home, id, ..
        } = self.daemon;
        if !PageFile::path(build).exists() {
            return Ok(None);
        }
        let runner = Arc::new(System::default());
        let Some(site) = Site::on_main(build, &*runner)? else {
            return Ok(None);
        };
        let hosts = site.hosts();
        let Some(sign_in) = site.sign_in else {
            return Ok(None)
        };
        let passkeys = hosts
            .try_map(|host| Passkeys::new(host, self.clock.clone()))
            .map_err(|error| Refusal::new(format!("no random bytes: {error}")))?;
        let providers = Providers {
            all: sign_in.providers.clone(),
            hosts,
            secrets: PageSecretAt::folder(home),
            runner,
            turns: Turns::default(),
            clock: self.clock.clone(),
        };
        let company = SignInCompany {
            staff: self.staff.clone(),
            chats: self.hearing.clone(),
            clock: self.clock.clone(),
        };
        let news = DoorNews {
            room: Arc::clone(&self.room),
            staff: self.staff.clone(),
            clock: self.clock.clone(),
        };
        let page = SignIns::open(
            home.state_dir(id).join(SignIns::FILE),
            sign_in,
            passkeys,
            company,
        );
        Ok(Some(SignInDesk::of(Arc::new(page), providers, news)))
    }
}
