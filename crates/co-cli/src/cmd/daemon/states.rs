//! `pr.state` and `pr.settings`, answered from what the daemon keeps: of an open request they ask GitHub nothing, and
//! leave one with a commit status at its head to whoever asks; the state of a merged one is asked once.

use std::sync::Arc;

use co_core::{
    At,
    PrState,
    PullRequestRef,
    Refusal,
};
use co_github::{
    Carried,
    MergeState,
};
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::{
    company::Company,
    merge::FilesRoute,
    settled::SettledStates,
    state::{
        Brief,
        BriefsRoute,
        Head,
        Kept,
        OldReads,
        OpenRequest,
        OpenRequestsRoute,
        Partly,
        Remembered,
        State,
        StateRoute,
    },
};
use co_store::Movers;
use co_watch::standings::{
    OpenRequests,
    Standing,
    Told,
};
use jiff::Timestamp;

use super::pressing::LiveLooks;
use crate::cmd::settings::kept::KeptChecks;

/// Tells where an open or a merged request stands.
pub struct States {
    /// The company over the daemon's mailroom, which holds the members' holds.
    pub looks: LiveLooks,
    /// What GitHub last told of the open requests.
    pub standings: Arc<OpenRequests>,
    /// Whose move each open one waits for.
    pub movers: Arc<dyn Movers>,
    /// What it told of the merged ones.
    pub settled: SettledStates,
}

impl Answer<StateRoute> for States {
    fn answer(
        &self,
        _: &Asking,
        pr: PullRequestRef,
    ) -> Result<Option<Remembered>, Refusal> {
        let set = self.looks.settings();
        let (told, company) = (self.standings.told(), self.looks.company(&set));
        // One that is told as open is no merged one, however old that is.
        let open = |(merge, _): (&MergeState, _)| merge.state == PrState::Open;
        if !told.of(&pr).and_then(Standing::told).is_some_and(open) {
            return Ok(company.once_merged(self.looks.github(), &self.settled, &pr)?);
        }
        let state = self.open_state(&company, &told, &pr)?;
        Ok(state.map(|state| Remembered {
            text: state.to_string(),
            next: self.movers.mover(&pr),
            at: state.at,
            head: Some(Head::from(&state.standing.ci)),
            facts: Some(state.facts()),
        }))
    }
}

impl Answer<OpenRequestsRoute> for States {
    fn answer(
        &self,
        _: &Asking,
        asked: Vec<PullRequestRef>,
    ) -> Result<Vec<OpenRequest>, Refusal> {
        let told = self.standings.told();
        let open = asked.into_iter().filter_map(|request| {
            let standing = told.of(&request).filter(|standing| standing.open())?;
            Some(OpenRequest {
                next: self.movers.mover(&request),
                files: standing.files(),
                head: standing.head().cloned(),
                request,
            })
        });
        Ok(open.collect())
    }
}

impl Answer<BriefsRoute> for States {
    fn answer(
        &self,
        _: &Asking,
        asked: Vec<PullRequestRef>,
    ) -> Result<Vec<Brief>, Refusal> {
        let set = self.looks.settings();
        let (told, company) = (self.standings.told(), self.looks.company(&set));
        let briefs = asked.iter().filter_map(|pr| {
            // One that does not read keeps no other from its line.
            self.brief(&company, &told, pr).unwrap_or_else(|why| {
                tracing::warn!(%pr, %why, "co daemon: how a request stands does not read");
                None
            })
        });
        Ok(briefs.collect())
    }
}

impl States {
    /// How the request `pr` stands in a line, by what GitHub `told`; none where that is untold.
    pub(crate) fn brief(
        &self,
        company: &Company<'_>,
        told: &Told,
        pr: &PullRequestRef,
    ) -> Result<Option<Brief>, Refusal> {
        let state = self.told_state(company, told, pr)?;
        Ok(state.map(|(state, old)| state.brief(pr, &old, self.movers.mover(pr))))
    }

    /// Where the open request `pr` stands by what GitHub `told`, asking it nothing; none where that does not tell all of
    /// it, or tells of none that is open.
    pub(crate) fn open_state(
        &self,
        company: &Company<'_>,
        told: &Told,
        pr: &PullRequestRef,
    ) -> Result<Option<State>, Refusal> {
        let now = company.store.now();
        let kept = told.answers(pr, now).filter(|_| self.standings.hears());
        let Some((standing, since)) = kept else {
            return Ok(None);
        };
        match Self::kept(told, standing, since) {
            Some(kept) => Ok(company.remembered(pr, kept)?),
            None => Ok(None),
        }
    }

    /// Where the request `pr` stands by what GitHub `told`, however old, with what that does not tell and when each old
    /// part of it was read; none where its checks, whether it merges or what was written on it is untold. Who acts on it asks
    /// [`States::open_state`].
    pub(crate) fn told_state(
        &self,
        company: &Company<'_>,
        told: &Told,
        pr: &PullRequestRef,
    ) -> Result<Option<(Partly, OldReads)>, Refusal> {
        let now = company.store.now();
        let Some(standing) = told.of(pr) else {
            return Ok(None);
        };
        let since = standing.read().unwrap_or(now);
        let Some(kept) = Self::kept(told, standing, since) else {
            return Ok(None);
        };
        let (merge, checks) = told.old_reads(pr, now);
        let old = OldReads {
            merge: merge.map(At::from),
            checks: checks.map(At::from),
        };
        Ok(Some((company.partly(pr, kept)?, old)))
    }

    /// What is kept of the request of `standing`, `since` when it is told so; none where a part is untold.
    fn kept<'t>(
        told: &'t Told,
        standing: &'t Standing,
        since: Timestamp,
    ) -> Option<Kept<'t, Standing, &'t Carried>> {
        let (merge, activity) = standing.told()?;
        Some(Kept {
            ci: standing.ci.as_ref()?,
            merge,
            activity,
            files: standing,
            carry: told.carried(),
            at: since.into(),
        })
    }
}

/// Tells what the settings check finds at the merge of an open request.
pub struct FilesAtMerge {
    /// What the check found.
    pub checks: KeptChecks,
    /// What GitHub last told of the open requests.
    pub standings: Arc<OpenRequests>,
}

impl Answer<FilesRoute> for FilesAtMerge {
    fn answer(&self, _: &Asking, pr: PullRequestRef) -> Result<Option<String>, Refusal> {
        let told = self.standings.told();
        let Some(standing) = told.of(&pr).filter(|standing| standing.open()) else {
            return Ok(None);
        };
        let paths = standing.files();
        let head = standing
            .ci
            .as_ref()
            .map(|ci| &ci.head)
            .zip(paths.as_deref());
        // A merge that can't be checked is told too: silence would read as nothing found.
        let found = self.checks.at_merge(&pr, head);
        Ok(found.unwrap_or_else(|why| Some(why.to_string())))
    }
}
