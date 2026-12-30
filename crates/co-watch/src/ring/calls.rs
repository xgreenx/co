//! The call of a chat whose process ended: the app alone starts it again, so the ringer has a chat that runs pass the
//! ring on, and the app starts the chat at the message. A chat that no call starts is told to the managers, and its
//! member is woken headless.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
};

use co_core::{
    At,
    CompanySession,
    Sessions,
    daemon,
};
use co_messages::envelope::{
    UncalledAsk,
    UncalledRoute,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Kept,
    Ringer,
    Staffed,
    notices::NOTICE,
};

/// How long a called chat has to start before the next call.
pub const CALL_WAIT: SignedDuration = SignedDuration::from_secs(60);

/// How many calls a chat gets before the managers are told and its member is woken headless.
pub const CALLS: usize = 3;

/// How long after its last call a chat that did not start is called anew.
pub const CALLED_KEPT: SignedDuration = SignedDuration::from_hours(24);

/// The calls made of a chat that has not run since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Called {
    /// When the last one was made.
    pub at: At,
    /// How many were made.
    pub tries: usize,
    /// Whether the managers were told that none started it.
    #[serde(default)]
    pub told: bool,
}

impl Called {
    /// Whether the chat still has time to start at `now`.
    pub(crate) fn waits(&self, now: Timestamp) -> bool {
        now.duration_since(Timestamp::from(self.at)) < CALL_WAIT
    }

    /// When the chat's time to start is over.
    pub(crate) fn over(&self) -> Option<Timestamp> {
        Timestamp::from(self.at).checked_add(CALL_WAIT).ok()
    }

    /// Whether the last call came to nothing by `now` and the managers do not know.
    fn in_vain(&self, now: Timestamp) -> bool {
        self.tries >= CALLS && !self.told && !self.waits(now)
    }
}

impl Ringer {
    /// Forgets the calls older than [`CALLED_KEPT`].
    pub(crate) fn expire_calls(&self, kept: &mut Kept) {
        let now = self.clock.now();
        kept.state.called.retain(|_, called| {
            now.duration_since(Timestamp::from(called.at)) < CALLED_KEPT
        });
    }

    /// Calls `member`'s chat through one of `staff` that runs, each try through another where more than one does. False
    /// once it was called [`CALLS`] times, and where no chat takes the call.
    pub(crate) fn call(
        &self,
        kept: &mut Kept,
        records: &Sessions,
        staff: &dyn Staffed,
        member: &CompanySession,
    ) -> bool {
        let tries = kept
            .state
            .called
            .get(member)
            .map_or(0, |called| called.tries);
        if tries >= CALLS {
            return false;
        }
        let mut up = self.up(records, staff);
        if !up.is_empty() {
            let first = tries % up.len();
            up.rotate_left(first);
        }
        let Some(by) = up.iter().find(|by| self.doorbell.pass(by, member)) else {
            return false;
        };
        tracing::info!(
            member = member.as_str(),
            by = by.as_str(),
            tries = tries + 1,
            "co_watch::ring: called a chat whose process ended, through one that runs"
        );
        let called = Called {
            at: At::from(self.clock.now()),
            tries: tries + 1,
            told: false,
        };
        kept.state.called.insert(member.clone(), called);
        true
    }

    /// The members' chats that run now, the one last at work first, and those at rest or off after all others. A chat
    /// of no member is private: the app sends the call in the name of the chat that passes it on.
    fn up(&self, records: &Sessions, staff: &dyn Staffed) -> Vec<CompanySession> {
        let mut live: Vec<(CompanySession, _)> = records
            .0
            .iter()
            .filter(|record| self.processes.alive(record))
            .filter_map(|record| {
                let chat = record.host_session_id.as_deref()?.parse().ok()?;
                Some((chat, record.updated_at))
            })
            .filter(|(chat, _)| staff.is_member(chat))
            .collect();
        live.sort_by_key(|(chat, updated)| {
            let away = staff.off(chat) || !staff.takes_work(chat);
            (away, Reverse(*updated))
        });
        let mut seen = BTreeSet::new();
        live.into_iter()
            .map(|(chat, _)| chat)
            .filter(|chat| seen.insert(chat.clone()))
            .collect()
    }

    /// The members whose chats none of their calls started, and whose managers do not know it.
    pub(crate) fn uncalled(&self, kept: &Kept) -> Vec<CompanySession> {
        let now = self.clock.now();
        let vain = kept
            .state
            .called
            .iter()
            .filter(|(_, called)| called.in_vain(now));
        vain.map(|(member, _)| member.clone()).collect()
    }

    /// Tells the managers that no call started `member`'s chat, once for those calls, and again at a later tick when
    /// the daemon did not answer.
    pub(crate) fn tell_uncalled(&self, member: &CompanySession) {
        let ask = UncalledAsk {
            member: member.clone(),
        };
        match daemon::ask::<UncalledRoute>(&*self.daemon, &ask, NOTICE) {
            Ok(sent) => {
                tracing::warn!(
                    member = member.as_str(),
                    notice = %sent.id,
                    "co_watch::ring: no call started the chat; the managers are told"
                );
                let mut kept = self.kept();
                if let Some(called) = kept.state.called.get_mut(member) {
                    called.told = true;
                }
                if let Err(error) = kept.save() {
                    tracing::warn!(
                        member = member.as_str(),
                        %error,
                        "co_watch::ring: the word on the chat was not saved; a restarted ringer tells them again"
                    );
                }
                drop(kept);
            }
            Err(error) => tracing::warn!(
                member = member.as_str(),
                %error,
                "co_watch::ring: the managers were not told of the chat that did not start; a later tick asks again"
            ),
        }
    }
}
