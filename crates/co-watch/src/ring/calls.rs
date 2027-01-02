//! The call of a chat whose process ended: the app alone starts it again, so the ringer has a chat that runs pass the
//! ring on, and the app starts the chat at the message. A chat that no call starts is told to the managers, and its
//! member is woken headless.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    iter,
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

/// How many calls a chat gets at most before the managers are told and its member is woken headless.
pub const CALLS: usize = 3;

/// How long the last call has before the managers are told and the member is woken headless: with the calls before it three
/// minutes, as a chat on a busy machine may start late, and would then run beside the wake. A call that is the only one has
/// this time alone.
pub const LAST_CALL_WAIT: SignedDuration =
    SignedDuration::from_secs(3 * 60 - (CALLS as i64 - 1) * CALL_WAIT.as_secs());

/// How long after its last call a chat that did not start is called anew.
pub const CALLED_KEPT: SignedDuration = SignedDuration::from_hours(24);

/// The process of a member's chat that a call goes through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passer {
    /// The member's session.
    pub chat: CompanySession,
    /// Its process.
    pub pid: i32,
}

/// A process through which the last call started nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lost {
    /// The process.
    #[serde(flatten)]
    pub by: Passer,
    /// When that call was made. A state saved without it gets the time that it is read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<At>,
}

/// A process whose mod does not say that it passes a ring on: it runs since before its mod could say so, as a session keeps the
/// mod that it started with. No call goes through it, though it may pass one on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Silent {
    /// The process.
    #[serde(flatten)]
    pub by: Passer,
    /// When it was asked, or last looked at. It is asked again once a person typed in its chat since, who may have loaded the mod
    /// anew.
    pub at: At,
}

/// A process that the app was seen to hear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    /// The process.
    #[serde(flatten)]
    pub by: Passer,
    /// When: a call through it that started a chat was made then, or a person typed in its chat.
    pub at: At,
}

/// The calls made of a chat that has not run since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Called {
    /// When the last one was made.
    pub at: At,
    /// How many were made.
    pub tries: usize,
    /// Whether it gets no other one, though it had fewer than [`CALLS`]: one was lost through every chat that ran.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub only: bool,
    /// Whether it had its calls before and got them back, as the app hears a chat again. It gets them back once: a chat that
    /// does not start by itself would be called without end.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub again: bool,
    /// What the last one went through, until its time is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Passer>,
    /// Whether the managers were told that none started it.
    #[serde(default)]
    pub told: bool,
}

impl Called {
    /// These calls as none that counts: the time of the last one stands, and what it went through.
    fn afresh(&self) -> Called {
        Called {
            at: self.at,
            tries: 0,
            only: false,
            again: false,
            by: self.by.clone(),
            told: false,
        }
    }

    /// Whether the chat may be starting at `now`, so that it counts among the wakes that run.
    pub(crate) fn starts(&self, now: Timestamp) -> bool {
        now.duration_since(Timestamp::from(self.at)) < CALL_WAIT
    }

    /// Whether the next call, or the headless wake after the last one, has to wait at `now`.
    pub(crate) fn waits(&self, now: Timestamp) -> bool {
        now.duration_since(Timestamp::from(self.at)) < self.wait()
    }

    /// Whether the last one made was the last that it gets.
    pub(crate) fn is_last(&self) -> bool {
        self.only || self.tries >= CALLS
    }

    fn wait(&self) -> SignedDuration {
        if self.is_last() {
            LAST_CALL_WAIT
        } else {
            CALL_WAIT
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
        self.is_last() && !self.told && !self.waits(now)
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
    /// Whether nothing called it: no chat that runs took the call, and one or more do not say that they pass one on.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub silent: bool,
    /// Whether the managers were told of either.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub told: bool,
}

impl Down {
    /// One first found so at `now`.
    pub(crate) fn since(now: Timestamp) -> Down {
        Down {
            since: At::from(now),
            left: false,
            silent: false,
            told: false,
        }
    }

    /// Whether the managers are to hear why nothing calls it.
    fn untold(&self) -> bool {
        (self.left || self.silent) && !self.told
    }
}

impl RingState {
    /// Gives each chat the calls back that a ringer counted which did not ask first whether they are passed on, once. A chat
    /// that was called just now keeps its time to start.
    pub(crate) fn begins_to_ask(&mut self) {
        if self.asks {
            return;
        }
        for called in self.called.values_mut() {
            *called = called.afresh();
        }
        (self.heard, self.asks) = (None, true);
    }

    /// Whether the last call through `by` started nothing.
    fn is_lost(&self, by: &Passer) -> bool {
        self.lost.iter().any(|one| one.by == *by)
    }

    /// Whether `by` does not say that it passes a call on.
    fn is_silent(&self, by: &Passer) -> bool {
        self.silent.iter().any(|one| one.by == *by)
    }

    /// The process that the app was last seen to hear, where it is one of `up` and no call through it was lost since.
    fn hears(&self, up: &[Passer]) -> Option<&Heard> {
        let heard = self.heard.as_ref()?;
        (up.contains(&heard.by) && !self.is_lost(&heard.by)).then_some(heard)
    }

    /// Notes that a call through `by`, made at `at`, started nothing.
    fn lose(&mut self, by: Passer, at: At) {
        self.lost.retain(|one| one.by != by);
        self.lost.push(Lost { by, at: Some(at) });
    }

    /// Gives `member`'s chat its calls back that were lost before the app was seen to hear one of `up`.
    fn gives_back(&mut self, member: &CompanySession, up: &[Passer]) {
        let Some(at) = self.hears(up).map(|heard| heard.at) else {
            return;
        };
        if let Some(called) = self.called.get_mut(member)
            && called.is_last()
            && !called.again
            && Timestamp::from(called.at) < Timestamp::from(at)
        {
            *called = Called {
                again: true,
                by: None,
                ..called.afresh()
            };
        }
    }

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
        for one in lost.iter_mut() {
            one.at.get_or_insert(At::from(now));
        }
        called.retain(|_, called| {
            now.duration_since(Timestamp::from(called.at)) < CALLED_KEPT
        });
        let over = called.values_mut().filter(|called| !called.waits(now));
        let over: Vec<(Passer, At)> = over
            .filter_map(|called| Some((called.by.take()?, called.at)))
            .collect();
        for (by, at) in over {
            kept.state.lose(by, at);
        }
    }

    /// Calls `member`'s chat through one of `staff` that runs, each try through another where more than one does. Where
    /// the first try finds only chats through which a call was lost, it is the only one. False once it had its calls, and
    /// where no chat takes the call.
    pub(crate) fn call(
        &self,
        kept: &mut Kept,
        records: &Sessions,
        staff: &dyn Staffed,
        member: &CompanySession,
    ) -> bool {
        let up = self.hear(&mut kept.state, records, staff);
        let state = &mut kept.state;
        state.gives_back(member, &up);
        let before = state.called.get(member);
        if before.is_some_and(Called::is_last) {
            return false;
        }
        let tries = before.map_or(0, |called| called.tries);
        let again = before.is_some_and(|called| called.again);
        let at = At::from(self.clock.now());
        let mut passes = None;
        for by in up {
            if self.passes(state, &by) && self.doorbell.pass(&by.chat, member) {
                passes = Some(by);
                break;
            }
            // Nothing listens there, so that the app hears it starts no chat.
            if state.heard.as_ref().is_some_and(|heard| heard.by == by) {
                state.lose(by, at);
            }
        }
        let is_silent = passes.is_none() && self.reloads(records, staff, state).is_some();
        if !is_silent {
            // What kept the calls of the other closed chats is over: each is called anew at its next message.
            state.silence_told = false;
            for down in state.down.values_mut() {
                down.silent = false;
            }
        }
        if let Some(down) = state.down.get_mut(member)
            && down.silent != is_silent
        {
            (down.silent, down.told) = (is_silent, false);
        }
        let Some(by) = passes else {
            return false;
        };
        let called = Called {
            at,
            tries: tries + 1,
            only: tries == 0 && state.is_lost(&by),
            again,
            by: Some(by.clone()),
            told: false,
        };
        tracing::info!(
            member = member.as_str(),
            by = by.chat.as_str(),
            tries = called.tries,
            last = called.is_last(),
            "co_watch::ring: called a chat whose process ended, through one that runs"
        );
        state.called.insert(member.clone(), called);
        true
    }

    /// The members' chats that run now, in the order of [`Ringer::up`], once it was looked which of them the app hears. After
    /// it was away, it hears a process that ran before only once a person writes in its chat. So where calls were lost and
    /// none is known that it hears, that is the one in which a person typed last: since its own call was lost, or since the
    /// app was last seen to hear one, and it counts only where it passes a call on. A chat that did not is looked at again once
    /// a person typed in it. Nothing is read in any other case.
    fn hear(
        &self,
        state: &mut RingState,
        records: &Sessions,
        staff: &dyn Staffed,
    ) -> Vec<Passer> {
        let looked = At::from(self.clock.now());
        state.silent.retain_mut(|one| {
            let since = std::mem::replace(&mut one.at, looked);
            self.typed(records, &one.by, since).is_none()
        });
        let up = self.up(records, staff, state);
        if state.lost.is_empty() || state.hears(&up).is_some() {
            return up;
        }
        let first_lost = state.lost.iter().filter_map(|one| one.at).min();
        let seen = state.heard.as_ref().map(|heard| heard.at).or(first_lost);
        let typed = up.into_iter().filter_map(|by| {
            let lost = state.lost.iter().find(|one| one.by == by);
            let since = lost.map_or(seen, |one| one.at)?;
            Some((self.typed(records, &by, since)?, by))
        });
        let mut typed: Vec<(Timestamp, Passer)> = typed.collect();
        typed.sort_by_key(|(at, _)| Reverse(*at));
        let heard = typed.into_iter().find(|(_, by)| self.passes(state, by));
        if let Some((at, by)) = heard {
            state.lost.retain(|one| one.by != by);
            state.heard = Some(Heard {
                by,
                at: At::from(at),
            });
        }
        self.up(records, staff, state)
    }

    /// When a person last typed in the chat of `by`, at `since` or later.
    fn typed(&self, records: &Sessions, by: &Passer, since: At) -> Option<Timestamp> {
        let mut records = records.0.iter();
        let record = records.find(|record| record.pid == Some(by.pid))?;
        let conversation = record.session_id.as_deref()?.parse().ok()?;
        self.processes.last_typed(&conversation, since.into())
    }

    /// Whether `by` says that it passes a call on. One that does not is noted, and asked no more for now.
    fn passes(&self, state: &mut RingState, by: &Passer) -> bool {
        let said = self.doorbell.passes(&by.chat);
        if said == Some(false) {
            state.silent.push(Silent {
                by: by.clone(),
                at: At::from(self.clock.now()),
            });
        }
        said == Some(true)
    }

    /// The chat to load the mod anew in, and how many run that do not say that they pass a call on; none where each says it.
    fn reloads(
        &self,
        records: &Sessions,
        staff: &dyn Staffed,
        state: &RingState,
    ) -> Option<Unstarted> {
        let mut silent = self.running(records, staff, state);
        silent.retain(|by| state.is_silent(by));
        Some(Unstarted::Silent {
            processes: silent.len(),
            reload_in: silent.first()?.chat.clone(),
        })
    }

    /// Those of [`Ringer::running`] that a call may go through, in that order.
    fn up(
        &self,
        records: &Sessions,
        staff: &dyn Staffed,
        state: &RingState,
    ) -> Vec<Passer> {
        let mut up = self.running(records, staff, state);
        up.retain(|by| !state.is_silent(by));
        up
    }

    /// The members' chats that run now: first the one that the app is known to hear, then the one last at work, those at rest or
    /// off after all others, and last those through which a call was lost, in that order, one that a call waits on behind the
    /// others. A chat of no member is private: the app sends the call in the name of the chat that passes it on.
    fn running(
        &self,
        records: &Sessions,
        staff: &dyn Staffed,
        state: &RingState,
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
            let lost = state.lost.iter().position(|one| one.by == *by);
            let lost = lost.map(|place| {
                let mut called = state.called.values();
                (called.any(|called| called.by.as_ref() == Some(by)), place)
            });
            let heard = state.heard.as_ref().is_some_and(|heard| heard.by == *by);
            (lost, !heard, away, Reverse(*updated))
        });
        let mut seen = BTreeSet::new();
        live.into_iter()
            .map(|(by, _)| by)
            .filter(|by| seen.insert(by.chat.clone()))
            .collect()
    }

    /// The members whose chats none of their calls started, and whose managers do not know it, each with since when and why.
    /// Those that nothing calls as no chat that runs passes a call on are one, and none while the managers know that: one act
    /// mends all.
    pub(crate) fn uncalled(
        &self,
        kept: &mut Kept,
        records: &Sessions,
        staff: &dyn Staffed,
    ) -> Vec<UncalledChat> {
        let now = self.clock.now();
        let RingState {
            called,
            down,
            silence_told,
            ..
        } = &kept.state;
        let vain = called.iter().filter(|(_, called)| called.in_vain(now));
        let left = down
            .iter()
            .filter(|(_, down)| down.untold() && (down.left || !silence_told));
        let untold: BTreeSet<CompanySession> = vain
            .map(|(member, _)| member)
            .chain(left.map(|(member, _)| member))
            .cloned()
            .collect();
        if untold.is_empty() {
            return Vec::new();
        }
        let up = self.hear(&mut kept.state, records, staff);
        let is_unheard = up.iter().all(|by| kept.state.is_lost(by));
        let unheard = up
            .first()
            .filter(|_| is_unheard)
            .map(|by| Unstarted::Unheard {
                processes: up.len(),
                write_in: by.chat.clone(),
            });
        let silent = self.reloads(records, staff, &kept.state);
        let chats = untold.into_iter().map(|member| {
            let down = kept.state.down.get(&member);
            let why = match down.is_some_and(|down| down.silent) {
                true => &silent,
                false => &unheard,
            };
            UncalledChat {
                since: down.map(|down| down.since),
                why: self.unstarted(&kept.state, &member).or_else(|| why.clone()),
                member,
                beside: Vec::new(),
            }
        });
        let (silent, mut chats): (Vec<UncalledChat>, Vec<UncalledChat>) =
            chats.partition(|chat| matches!(chat.why, Some(Unstarted::Silent { .. })));
        let mut silent = silent.into_iter().filter(|_| !kept.state.silence_told);
        if let Some(mut first) = silent.next() {
            first.beside = silent.map(|chat| chat.member).collect();
            chats.push(first);
        }
        chats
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
                if matches!(chat.why, Some(Unstarted::Silent { .. })) {
                    kept.state.silence_told = true;
                }
                for member in iter::once(member).chain(&chat.beside) {
                    if let Some(called) = kept.state.called.get_mut(member) {
                        called.told = called.is_last();
                    }
                    if let Some(down) = kept.state.down.get_mut(member) {
                        down.told = down.left || down.silent;
                    }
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
