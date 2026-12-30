//! The ringer's waker: a down member's session resumed headless through co-staff's [`Resume`], answered as co-watch's
//! ring port types it.

use std::{
    io,
    sync::Arc,
};

use co_core::CompanySession;
use co_session::session::SessionId;
use co_staff::wake::{
    Resume,
    WakeError,
    Woken,
};
use co_store::store::ReadStore;
use co_watch::ring::{
    Wake,
    WakeEnd,
    Waker,
};

/// A down member's session resumed headless for the ringer, `co msg ring`: co-staff's [`Resume`], each wake's session
/// flags read from the staff of `store`.
pub struct Resumer {
    resume: Resume,
    store: Arc<ReadStore>,
}

impl Resumer {
    /// Wakes as `resume` runs them, each with the session flags the staff of `store` gives its member. The ringer
    /// holds the waker while it runs and each wake runs on a thread of its own, so the store is shared.
    pub fn new(resume: Resume, store: Arc<ReadStore>) -> Resumer {
        Resumer { resume, store }
    }

    /// How a wake that answered nothing ended, as the ringer reads it.
    fn end(error: WakeError) -> WakeEnd {
        match error {
            WakeError::Cut => WakeEnd::Cut(WakeError::Cut.to_string()),
            WakeError::Failed(why) => WakeEnd::Failed(why),
        }
    }

    /// The conversation `member`'s wake printed it continued in. One that is no Claude session id is logged and
    /// read as none, so the ringer keeps the conversation it had.
    fn conversation(
        member: &CompanySession,
        printed: Option<String>,
    ) -> Option<SessionId> {
        let printed = printed?;
        printed
            .parse()
            .inspect_err(|error| {
                tracing::warn!(
                    %member,
                    printed,
                    %error,
                    "co_cli::wake::Resumer: the wake printed no Claude session id"
                );
            })
            .ok()
    }
}

impl Waker for Resumer {
    fn launch(
        &self,
        wake: &Wake,
        launched: &mut dyn FnMut(u32) -> io::Result<()>,
    ) -> Result<Option<SessionId>, WakeEnd> {
        let claude = wake.claude.to_string();
        let unread: Vec<String> = wake.unread.iter().map(ToString::to_string).collect();
        let woken = Woken {
            member: wake.member.as_str(),
            claude: &claude,
            empty: wake.empty,
            cwd: &wake.cwd,
            unread: &unread,
        };
        let printed = self
            .resume
            .launch(&self.store, &woken, launched)
            .map_err(Resumer::end)?;
        Ok(Resumer::conversation(&wake.member, printed))
    }

    fn ended(&self, member: &CompanySession) -> Result<Option<SessionId>, WakeEnd> {
        let printed = self.resume.ended(member.as_str()).map_err(Resumer::end)?;
        Ok(Resumer::conversation(member, printed))
    }

    fn context(&self, member: &CompanySession) -> Option<u64> {
        self.resume.context(member.as_str())
    }

    fn compacted_at(&self, member: &CompanySession) -> Option<u64> {
        self.resume.compacted_at(&self.store, member.as_str())
    }
}
