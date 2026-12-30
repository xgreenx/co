//! What the ringer has others told. Once a wake ended: the hand-over to its member's session that ran beside it, and the
//! managers' word of a wake that read more context than a compacted one does, or the team leads' word of one that failed. For
//! a live session that sits idle: the word to go on after a turn its plan's limit ended, and the word to the senders of
//! messages it did not read.

use co_core::{
    At,
    CompanySession,
};
use co_messages::msg::notices::{
    EndedWake,
    LargeWake,
    UnheardOf,
    WOKEN_LIMIT,
};
use jiff::Timestamp;

use super::{
    Ringer,
    Wake,
};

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
        let ended = EndedWake {
            member: wake.member.clone(),
            woken: wake.unread.iter().take(WOKEN_LIMIT).copied().collect(),
            since,
        };
        match self.notices.handover(ended) {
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

    /// Tells the managers once when `member`'s wake read more tokens in its last call than its
    /// conversation is compacted at, and again only after a wake of it read no more. One that was not posted is told after the
    /// member's next wake past it.
    pub(crate) fn sized(&self, member: &CompanySession) {
        let (Some(tokens), Some(limit)) =
            (self.waker.context(member), self.waker.compacted_at(member))
        else {
            return;
        };
        let mut kept = self.kept();
        if tokens <= limit {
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
        let large = LargeWake {
            member: member.clone(),
            tokens,
            limit,
        };
        match self.notices.sized(large) {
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

    /// Tells the team leads that `member`'s wake failed because of `why`. A notice the daemon did not answer is asked
    /// again at the next wake that fails for it.
    pub(crate) fn unwoken(&self, member: &CompanySession, why: &str) {
        match self.notices.unwoken(member) {
            Ok(sent) => tracing::info!(
                member = member.as_str(),
                notice = %sent.id,
                "co_watch::ring: told the team leads of the failed wake"
            ),
            Err(error) => {
                tracing::warn!(
                    member = member.as_str(),
                    %error,
                    "co_watch::ring: the team leads were not told of the failed wake; the next one is told"
                );
                self.kept().told.remove(why);
            }
        }
    }

    /// Tells `member`, idle since `since` after a turn its plan's limit ended, to go on: once for that stop, and again
    /// at a later tick when the daemon did not answer.
    pub(crate) fn go_on(&self, member: &CompanySession, since: Timestamp) {
        match self.notices.limited(member) {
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

    /// Tells the senders of what a member sits idle on after two rings, once for those rings, and again at a later tick
    /// where that failed.
    pub(crate) fn tell_senders(&self, unheard: &UnheardOf) {
        match self.notices.unheard(unheard.clone()) {
            Ok(told) => {
                tracing::warn!(
                    member = unheard.member.as_str(),
                    messages = unheard.ids.len(),
                    senders = told.len(),
                    "co_watch::ring: a session rung twice sits idle; its messages' senders are told"
                );
                let mut kept = self.kept();
                if let Some(rung) = kept.state.rung.get_mut(&unheard.member) {
                    rung.told_of(&unheard.ids, At::from(self.clock.now()));
                }
                if let Err(error) = kept.save() {
                    tracing::warn!(
                        member = unheard.member.as_str(),
                        %error,
                        "co_watch::ring: the word to the senders was not saved; a restarted ringer tells them again"
                    );
                }
                drop(kept);
            }
            Err(error) => tracing::warn!(
                member = unheard.member.as_str(),
                %error,
                "co_watch::ring: the senders were not told; a later tick tells them"
            ),
        }
    }
}
