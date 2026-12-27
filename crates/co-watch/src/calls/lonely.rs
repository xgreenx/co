//! The last review a ready request lacks: where its seat stands open for [`LONELY`] since the last call for it, and the
//! request's checks passed, its task's lead is asked once to say who reads it. A take, a verdict or a new commit takes
//! that ask back.

use std::{
    collections::BTreeSet,
    slice,
    time::Duration,
};

use co_core::{
    At,
    MANAGER,
    PullRequestRef,
    Sha,
    ShortSha as _,
};
use co_github::{
    Answers,
    Ci,
    GitHub,
    RequiredChecks,
};
use co_messages::messages::record::Wake;
use co_store::task::Turn;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    AGAIN,
    Call,
    Calls,
    OpenSeat,
    Round,
};
use crate::{
    duty::Tell,
    unbegun::Attendance,
};

/// How long a seat stands open after its last call before the lead hears of it.
const LONELY: Duration = Duration::from_secs(20 * 60);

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
}

impl<G: GitHub + Send + Sync + 'static, A: Attendance> Calls<G, A> {
    /// The ask of the lead where `call`, which the board shows as `seat`, is all that its request has lacked for long; none
    /// where somebody reads, the lead was asked, or a check is not in.
    pub(crate) fn lonely(
        &mut self,
        round: &Round<'_>,
        call: &mut Call,
        seat: &OpenSeat,
        now: Timestamp,
    ) -> Option<Tell> {
        let lonely = call.lonely.as_mut().filter(|one| one.told.is_none())?;
        let since = call.asked.max(Some(lonely.since)).map(Timestamp::from)?;
        let due = since + LONELY;
        if now < due {
            self.wake(due);
            return None;
        }
        if !self.checked(&round.open.pr, round.sha, now) {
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

    /// Whether the checks that `pr` must pass passed at `sha`, or it has none to pass.
    fn checked(&self, pr: &PullRequestRef, sha: &Sha, now: Timestamp) -> bool {
        let read = self.checks.read(slice::from_ref(pr), now);
        let passed = |ci: &Ci| match ci.required_checks() {
            RequiredChecks::Passed => true,
            RequiredChecks::Absent(required) => required.is_empty(),
            _ => false,
        };
        match read.and_then(Answers::whole) {
            Ok(told) => told.get(pr).is_some_and(|ci| ci.head == *sha && passed(ci)),
            Err(error) => {
                tracing::warn!(%error, %pr, "co_watch::calls: how its checks stand is not known");
                false
            }
        }
    }
}

impl Round<'_> {
    /// What its lead is asked about `seat`, for which `called` were called.
    fn lonely(&self, seat: &OpenSeat, called: &BTreeSet<String>) -> String {
        let pr = &self.open.pr;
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
            "{pr} lacks one review alone, as {positions}, at `{}`: its checks passed, every other review is in, and nobody \
             has taken it for {} minutes since the last call. {}\n- **Called:** {}.\n- **Takes such reviews now:** {}.\nAsk one \
             of them by name, or say who else reads it. A take, a verdict or a new commit ends this ask.",
            self.sha.short_sha(),
            LONELY.as_secs() / 60,
            self.whose(),
            names(&mut called.iter()),
            names(&mut seat.able.iter().filter(|session| !self.off(session))),
        )
    }
}
