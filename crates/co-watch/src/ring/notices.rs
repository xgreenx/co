//! The ringer's notices through the daemon. Once a wake ended: the hand-over to its member's session that ran beside
//! it, and the managers' word of a wake that read more context than a compacted one does, or the team leads' word of one that failed. For a live session that sits
//! idle: the word to go on after a turn its plan's limit ended, and the word to the
//! senders of messages it did not read.

use std::time::Duration;

use co_core::daemon;
use co_core::{At, CompanySession};
use co_messages::envelope::{
    COMPACT_WINDOW, HandoverAsk, HandoverRoute, LimitedAsk, LimitedRoute, SizedAsk, SizedRoute, UnheardAsk,
    UnheardRoute, UnwokenAsk, UnwokenRoute, WOKEN_LIMIT,
};
use jiff::Timestamp;

use super::{Ringer, Wake};

/// How long the daemon has to take and answer one notice.
const NOTICE: Duration = Duration::from_secs(10);

impl Ringer {
    /// Once `wake` ended, however it ended, tells its member's session that runs now, if one
    /// does, which messages the wake was for and which the member sent since the wake's claude started at `since`. A
    /// wake whose claude never started ran beside nothing. A failure is logged and leaves the wake's end as it is.
    pub(crate) fn hand_over(&self, wake: &Wake, since: Option<At>) {
        let Some(since) = since else {
            return;
        };
        let records = match self.processes.records() {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(
                    member = wake.member.as_str(),
                    %error,
                    "co_watch::ring: the ended wake was not handed over"
                );
                return;
            }
        };
        if !self.live(&records, &wake.member, Some(&wake.claude)) {
            return;
        }
        let ask = HandoverAsk {
            member: wake.member.clone(),
            woken: wake.unread.iter().take(WOKEN_LIMIT).copied().collect(),
            since,
        };
        match daemon::ask::<HandoverRoute>(&*self.daemon, &ask, NOTICE) {
            Ok(handed) => tracing::info!(
                member = wake.member.as_str(),
                notice = %handed.notice.id,
                sent = handed.sent.len(),
                "co_watch::ring: handed the ended wake over to its member's session"
            ),
            Err(error) => tracing::warn!(
                member = wake.member.as_str(),
                %error,
                "co_watch::ring: the hand-over was not posted"
            ),
        }
    }

    /// Tells the managers once when `member`'s wake read more than [`COMPACT_WINDOW`] tokens in its
    /// last call, and again only after a wake of it read no more. A notice the daemon did not answer is asked again
    /// after the member's next wake past it.
    pub(crate) fn sized(&self, member: &CompanySession) {
        let Some(tokens) = self.waker.context(member) else {
            return;
        };
        let mut kept = self.kept();
        if tokens <= COMPACT_WINDOW {
            if kept.state.large.remove(member).is_some()
                && let Err(error) = kept.save()
            {
                tracing::warn!(
                    member = member.as_str(),
                    %error,
                    "co_watch::ring: the wake's context back under the notice was not saved"
                );
            }
            drop(kept);
            return;
        }
        let told = kept.state.large.contains_key(member);
        drop(kept);
        if told {
            return;
        }
        let ask = SizedAsk {
            member: member.clone(),
            tokens,
        };
        match daemon::ask::<SizedRoute>(&*self.daemon, &ask, NOTICE) {
            Ok(sent) => {
                tracing::info!(
                    member = member.as_str(),
                    tokens,
                    notice = %sent.id,
                    "co_watch::ring: told the managers of the wake's context"
                );
                let mut kept = self.kept();
                kept.state.large.insert(member.clone(), tokens);
                if let Err(error) = kept.save() {
                    tracing::warn!(
                        member = member.as_str(),
                        %error,
                        "co_watch::ring: the told context was not saved; the next wake past it tells again"
                    );
                }
                drop(kept);
            }
            Err(error) => tracing::warn!(
                member = member.as_str(),
                tokens,
                %error,
                "co_watch::ring: the managers were not told of the wake's context; its next wake past it asks again"
            ),
        }
    }

    /// Tells the team leads that `member`'s last wake failed, unless they know of one that failed for the same reason. A
    /// notice the daemon did not answer is asked again after the member's next wake.
    pub(crate) fn unwoken(&self, member: &CompanySession) {
        let known = {
            let kept = self.kept();
            let Some(failed) = kept.failed.get(member) else {
                return;
            };
            kept.failed.values().any(|other| other.told && other.why == failed.why)
        };
        if known {
            return;
        }
        let ask = UnwokenAsk { member: member.clone() };
        match daemon::ask::<UnwokenRoute>(&*self.daemon, &ask, NOTICE) {
            Ok(sent) => {
                tracing::info!(
                    member = member.as_str(),
                    notice = %sent.id,
                    "co_watch::ring: told the team leads of the failed wake"
                );
                if let Some(failed) = self.kept().failed.get_mut(member) {
                    failed.told = true;
                }
            }
            Err(error) => tracing::warn!(
                member = member.as_str(),
                %error,
                "co_watch::ring: the team leads were not told of the failed wake; its member's next wake asks again"
            ),
        }
    }

    /// Tells `member`, idle since `since` after a turn its plan's limit ended, to go on: once for that stop, and again
    /// at a later tick when the daemon did not answer.
    pub(crate) fn go_on(&self, member: &CompanySession, since: Timestamp) {
        let ask = LimitedAsk { member: member.clone() };
        match daemon::ask::<LimitedRoute>(&*self.daemon, &ask, NOTICE) {
            Ok(sent) => {
                tracing::info!(
                    member = member.as_str(),
                    notice = %sent.id,
                    "co_watch::ring: told a member its plan's limit stopped to go on"
                );
                self.kept().resumed.insert(member.clone(), since);
            }
            Err(error) => tracing::warn!(
                member = member.as_str(),
                %error,
                "co_watch::ring: a member its plan's limit stopped was not told to go on"
            ),
        }
    }

    /// Tells the senders of `ask.ids` that `ask.member` sits idle on them after two rings, once for those rings, and
    /// again at a later tick when the daemon did not answer.
    pub(crate) fn tell_senders(&self, ask: &UnheardAsk) {
        match daemon::ask::<UnheardRoute>(&*self.daemon, ask, NOTICE) {
            Ok(told) => {
                tracing::warn!(
                    member = ask.member.as_str(),
                    messages = ask.ids.len(),
                    senders = told.len(),
                    "co_watch::ring: a session rung twice sits idle; its messages' senders are told"
                );
                let mut kept = self.kept();
                if let Some(rung) = kept.state.rung.get_mut(&ask.member) {
                    rung.told_of(&ask.ids, At::from(self.clock.now()));
                }
                if let Err(error) = kept.save() {
                    tracing::warn!(
                        member = ask.member.as_str(),
                        %error,
                        "co_watch::ring: the word to the senders was not saved; a restarted ringer tells them again"
                    );
                }
                drop(kept);
            }
            Err(error) => tracing::warn!(
                member = ask.member.as_str(),
                %error,
                "co_watch::ring: the senders were not told; a later tick asks again"
            ),
        }
    }
}
