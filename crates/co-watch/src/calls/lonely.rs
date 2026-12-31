//! The last review a ready request lacks: where its seat stands open for [`Waits::alone`] since the last call for it, and the
//! request's checks passed, its task's lead is asked once to say who reads it. A take, a verdict or a new commit takes
//! that ask back.

use std::{
    collections::BTreeSet,
    slice,
};

use co_core::{
    At,
    ChangeName,
    MANAGER,
    PullRequestRef,
    Sha,
    ShortSha as _,
};
use co_github::{
    Ci,
    GitHub,
    RequiredChecks,
};
use co_ledger::gripes::Minutes;
use co_messages::messages::record::Wake;
use co_store::task::Turn;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    AGAIN,
    Call,
    Calls,
    Open,
    OpenSeat,
    Round,
};
use crate::{
    attendance::Attendance,
    duty::Tell,
};

/// A seat that stands open at one commit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Lonely {
    sha: Sha,
    /// Since when it stands open there.
    since: At,
    /// What its lead was asked; none until then.
    pub(crate) told: Option<String>,
}

impl Lonely {
    /// How it stands at `sha` from `now` on, `last` being how it stood.
    pub(crate) fn at(last: Option<&Lonely>, sha: &Sha, now: Timestamp) -> Lonely {
        let same = last.filter(|last| last.sha == *sha).cloned();
        same.unwrap_or_else(|| Lonely {
            sha: sha.clone(),
            since: now.into(),
            told: None,
        })
    }

    /// When its lead is asked, the last call for it being at `asked`; none once they were.
    fn due(&self, asked: Option<At>, alone: Minutes) -> Option<Timestamp> {
        let since = asked.map_or(self.since, |asked| asked.max(self.since));
        self.told
            .is_none()
            .then(|| Timestamp::from(since) + SignedDuration::from(alone))
    }
}

impl Call {
    /// Whether its lead may be asked at `now` about the seat that stands open at `sha`, `alone` after its last call.
    pub(crate) fn asks_lead(&self, sha: &Sha, now: Timestamp, alone: Minutes) -> bool {
        let lonely = self.lonely.as_ref().filter(|one| one.sha == *sha);
        let due = lonely.and_then(|one| one.due(self.asked, alone));
        due.is_some_and(|due| due <= now)
    }
}

impl<G: GitHub + Send + Sync + 'static, A: Attendance> Calls<G, A> {
    /// The ask of the lead where `call`, which the board shows as `seat`, is all that its request has lacked for long; none
    /// where somebody reads, the lead was asked, or it is none of `checked`, whose checks are in.
    pub(crate) fn lonely(
        &mut self,
        round: &Round<'_>,
        call: &mut Call,
        (seat, checked): (&OpenSeat, &BTreeSet<ChangeName>),
        now: Timestamp,
    ) -> Option<Tell> {
        let lonely = call.lonely.as_mut()?;
        let due = lonely.due(call.asked, round.times.alone)?;
        if now < due {
            self.wake(due);
            return None;
        }
        if !checked.contains(&round.open.change) {
            // No event of a check wakes the duty.
            self.wake(now + AGAIN);
            return None;
        }
        let called = &(&call.heard | &call.rode) | &call.late;
        let text = round.lonely(seat, &called);
        lonely.told = Some(text.clone());
        let lead = round.open.lead.as_deref().unwrap_or(MANAGER);
        Some(Tell::owed(lead, text, Wake::Now))
    }

    /// Those of `changes` whose checks passed at the commit that the duty knows, or that have none to pass, as one that no
    /// request shows.
    pub(crate) fn checked(
        &self,
        changes: &[&ChangeName],
        now: Timestamp,
    ) -> BTreeSet<ChangeName> {
        let links = changes.iter().filter_map(|one| one.pull_request());
        let prs: Vec<PullRequestRef> = links.cloned().collect();
        let unshown = changes.iter().filter(|one| one.pull_request().is_none());
        let mut checked: BTreeSet<ChangeName> =
            unshown.map(|one| (*one).clone()).collect();
        if prs.is_empty() {
            return checked;
        }
        let (told, unread) = match self.checks.read(&prs, now) {
            Ok(read) => read.apart(),
            Err(error) => {
                tracing::warn!(%error, "co_watch::calls: how the checks stand is not known");
                return checked;
            }
        };
        if !unread.is_empty() {
            tracing::warn!(%unread, "co_watch::calls: how these checks stand is not known");
        }
        let passed = |(pr, ci): &(ChangeName, Ci)| {
            let live = self.looked.live.get(pr);
            live.is_some_and(|live| live.sha == ci.head)
                && match ci.required_checks() {
                    RequiredChecks::Passed => true,
                    RequiredChecks::Absent(required) => required.is_empty(),
                    _ => false,
                }
        };
        let told = told.into_iter().map(|(pr, ci)| (ChangeName::from(pr), ci));
        checked.extend(told.filter(passed).map(|(pr, _)| pr));
        checked
    }
}

impl Round<'_> {
    /// What its lead is asked about `seat`, for which `called` were called.
    fn lonely(&self, seat: &OpenSeat, called: &BTreeSet<String>) -> String {
        let Open { change, here, .. } = self.open;
        let checks = match here {
            Some(_) => "",
            None => "its checks passed, ",
        };
        let positions = Turn::positions(slice::from_ref(&seat.group));
        let names = |sessions: &mut dyn Iterator<Item = &String>| {
            let names: Vec<&str> = sessions
                .map(|session| self.members.directory.label(session))
                .collect();
            match names.as_slice() {
                [] => "nobody".to_owned(),
                names => names.join(", "),
            }
        };
        format!(
            "{change} lacks one review alone, as {positions}, at `{}`: {checks}every other review is in, and nobody \
             has taken it for {} minutes since the last call. {}\n- **Called:** {}.\n- **Takes such reviews now:** {}.\nAsk for \
             it at the review, where it waits for whoever takes that: `co msg send {change}#<role> --verdict {change} --body-file -`, \
             and say there who shall read it. A take, a verdict or a new commit ends this ask.",
            self.sha.short_sha(),
            self.times.alone.0,
            self.whose(),
            names(&mut called.iter()),
            names(&mut seat.able.iter().filter(|session| !self.off(session))),
        )
    }
}
