//! The call of a chat whose process ended: the app alone starts it again, so the ringer has a chat that runs pass the
//! ring on, and the app starts the chat at the message. A chat that no call starts is told to the managers, and its
//! member is woken headless.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    ops::Not,
};

use co_core::{
    At,
    CompanySession,
    Sessions,
};
use co_messages::msg::notices::{
    UncalledChat,
    Unstarted,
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
    RingState,
    Ringer,
    Staffed,
    Wake,
};

/// How long a called chat has to start before the next call. One that starts has its process within two seconds, and seldom
/// needs ten.
pub const CALL_WAIT: SignedDuration = SignedDuration::from_secs(20);

/// How many calls a chat gets before the managers are told and its member is woken headless.
pub const CALLS: usize = 3;

/// How long the last call has before the managers are told and the member is woken headless: with the calls before it three
/// minutes, as a chat on a busy machine may start late, and would then run beside the wake.
pub const LAST_CALL_WAIT: SignedDuration =
    SignedDuration::from_secs(3 * 60 - (CALLS as i64 - 1) * CALL_WAIT.as_secs());

/// How long after its last call a chat that did not start is called anew.
pub const CALLED_KEPT: SignedDuration = SignedDuration::from_hours(24);

/// The process of a member's chat that a call went through. One that runs since before its mod could pass a call on takes the
/// call, and starts nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passer {
    /// The member's session.
    pub chat: CompanySession,
    /// Its process.
    pub pid: i32,
}

/// The calls made of a chat that has not run since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Called {
    /// When the last one was made.
    pub at: At,
    /// How many were made.
    pub tries: usize,
    /// What the last one went through, until its time is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Passer>,
    /// Whether the managers were told that none started it.
    #[serde(default)]
    pub told: bool,
}

impl Called {
    /// Whether the chat may be starting at `now`, so that it counts among the wakes that run.
    pub(crate) fn starts(&self, now: Timestamp) -> bool {
        now.duration_since(Timestamp::from(self.at)) < CALL_WAIT
    }

    /// Whether the next call, or the headless wake after the last one, has to wait at `now`.
    pub(crate) fn waits(&self, now: Timestamp) -> bool {
        now.duration_since(Timestamp::from(self.at)) < self.wait()
    }

    fn wait(&self) -> SignedDuration {
        if self.tries < CALLS {
            CALL_WAIT
        } else {
            LAST_CALL_WAIT
        }
    }

    /// When the chat no longer counts as starting, and when the wait after its call is over.
    pub(crate) fn ends(&self) -> impl Iterator<Item = Timestamp> + use<> {
        let at = Timestamp::from(self.at);
        [CALL_WAIT, self.wait()]
            .into_iter()
            .filter_map(move |wait| at.checked_add(wait).ok())
    }

    /// Whether the last call came to nothing by `now` and the managers do not know.
    fn in_vain(&self, now: Timestamp) -> bool {
        self.tries >= CALLS && !self.told && !self.waits(now)
    }
}

/// A member's chat that has no process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Down {
    /// When the ringer first found it so.
    pub since: At,
    /// Whether its member was woken in another conversation than the chat opens, which no call starts it in.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub left: bool,
    /// Whether the managers were told of that.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub told: bool,
}

impl Down {
    /// One first found so at `now`.
    pub(crate) fn since(now: Timestamp) -> Down {
        Down {
            since: At::from(now),
            left: false,
            told: false,
        }
    }
}

impl RingState {
    /// Notes whether `wake` leaves its member's chat behind, which opens another conversation. One that only begins is noted
    /// at the wake after it.
    pub(crate) fn leaves(&mut self, wake: &Wake) {
        let opens = self.chats.get(&wake.member);
        let left = !wake.empty && opens.is_some_and(|opens| *opens != wake.claude);
        if let Some(down) = self.down.get_mut(&wake.member)
            && down.left != left
        {
            (down.left, down.told) = (left, false);
        }
    }
}

impl Ringer {
    /// Why the chat of `member` does not start, as far as the state and the machine tell.
    fn unstarted(&self, state: &RingState, member: &CompanySession) -> Option<Unstarted> {
        let opens = state.chats.get(member)?.clone();
        match state.resumed.get(member) {
            Some(runs) if *runs != opens => Some(Unstarted::Elsewhere {
                opens,
                runs: runs.clone(),
            }),
            _ => {
                let is_gone = self.processes.folder(&opens).is_none();
                is_gone.then_some(Unstarted::Gone { opens })
            }
        }
    }

    /// Forgets the calls older than [`CALLED_KEPT`], and notes through what the last call of a chat went that did not start
    /// before the wait after it was over.
    pub(crate) fn expire_calls(&self, kept: &mut Kept) {
        let now = self.clock.now();
        let RingState { called, lost, .. } = &mut kept.state;
        called.retain(|_, called| {
            now.duration_since(Timestamp::from(called.at)) < CALLED_KEPT
        });
        let over = called.values_mut().filter(|called| !called.waits(now));
        for by in over.filter_map(|called| called.by.take()) {
            lost.retain(|one| *one != by);
            lost.push(by);
        }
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
        let up = self.up(records, staff, &kept.state.lost);
        let mut up = up.into_iter();
        let Some(by) = up.find(|by| self.doorbell.pass(&by.chat, member)) else {
            return false;
        };
        tracing::info!(
            member = member.as_str(),
            by = by.chat.as_str(),
            tries = tries + 1,
            "co_watch::ring: called a chat whose process ended, through one that runs"
        );
        let called = Called {
            at: At::from(self.clock.now()),
            tries: tries + 1,
            by: Some(by),
            told: false,
        };
        kept.state.called.insert(member.clone(), called);
        true
    }

    /// The members' chats that run now, the one last at work first, those at rest or off after all others, and last those through
    /// which a call was `lost`, in that order. A chat of no member is private: the app sends the call in the name of the
    /// chat that passes it on.
    fn up(
        &self,
        records: &Sessions,
        staff: &dyn Staffed,
        lost: &[Passer],
    ) -> Vec<Passer> {
        let mut live: Vec<(Passer, _)> = records
            .0
            .iter()
            .filter(|record| self.processes.alive(record))
            .filter_map(|record| {
                let chat = record.host_session_id.as_deref()?.parse().ok()?;
                let pid = record.pid?;
                Some((Passer { chat, pid }, record.updated_at))
            })
            .filter(|(by, _)| staff.is_member(&by.chat))
            .collect();
        live.sort_by_key(|(by, updated)| {
            let away = staff.off(&by.chat) || !staff.takes_work(&by.chat);
            let lost = lost.iter().position(|one| one == by);
            (lost, away, Reverse(*updated))
        });
        let mut seen = BTreeSet::new();
        live.into_iter()
            .map(|(by, _)| by)
            .filter(|by| seen.insert(by.chat.clone()))
            .collect()
    }

    /// The members whose chats none of their calls started, and whose managers do not know it, each with since when and why.
    pub(crate) fn uncalled(&self, kept: &Kept) -> Vec<UncalledChat> {
        let now = self.clock.now();
        let RingState { called, down, .. } = &kept.state;
        let vain = called.iter().filter(|(_, called)| called.in_vain(now));
        let left = down.iter().filter(|(_, down)| down.left && !down.told);
        let untold: BTreeSet<&CompanySession> = vain
            .map(|(member, _)| member)
            .chain(left.map(|(member, _)| member))
            .collect();
        untold
            .into_iter()
            .map(|member| UncalledChat {
                member: member.clone(),
                since: down.get(member).map(|down| down.since),
                why: self.unstarted(&kept.state, member),
            })
            .collect()
    }

    /// Tells the managers of `chat`, once for its calls, and again at a later tick where that failed.
    pub(crate) fn tell_uncalled(&self, chat: &UncalledChat) {
        let member = &chat.member;
        match self.notices.uncalled(chat) {
            Ok(sent) => {
                tracing::warn!(
                    member = member.as_str(),
                    notice = %sent.id,
                    "co_watch::ring: no call started the chat; the managers are told"
                );
                let mut kept = self.kept();
                if let Some(called) = kept.state.called.get_mut(member) {
                    called.told = called.tries >= CALLS;
                }
                if let Some(down) = kept.state.down.get_mut(member) {
                    down.told = down.left;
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
                "co_watch::ring: the managers were not told of the chat that did not start; a later tick tells them"
            ),
        }
    }
}
