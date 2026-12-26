//! `pr.state` answered from what the daemon keeps of the open requests: it asks GitHub nothing.

use std::sync::Arc;

use co_core::{PullRequestRef, Refusal};
use co_messages::answer::{Answer, Asking};
use co_review::state::{Head, Kept, Remembered, StateRoute};
use co_watch::standings::OpenRequests;

use super::pressing::LiveLooks;

/// Tells where an open request stands.
pub struct States {
    /// The company over the daemon's mailroom, which holds the members' holds.
    pub looks: LiveLooks,
    /// What GitHub last told of the open requests.
    pub standings: Arc<OpenRequests>,
}

impl Answer<StateRoute> for States {
    fn answer(&self, _: &Asking, pr: PullRequestRef) -> Result<Option<Remembered>, Refusal> {
        let set = self.looks.settings();
        let (told, company) = (self.standings.told(), self.looks.company(&set));
        let now = company.store.now();
        let kept = told.fresh(&pr, now).filter(|_| self.standings.hears());
        let Some((standing, since)) = kept else {
            return Ok(None);
        };
        let (Some(ci), Some((merge, activity))) = (&standing.ci, standing.told()) else {
            return Ok(None);
        };
        let kept = Kept {
            ci,
            merge,
            activity,
            files: standing,
            carry: told.carried(),
            at: since.into(),
        };
        let state = company.remembered(&pr, kept)?;
        Ok(state.map(|state| Remembered {
            text: state.to_string(),
            at: state.at,
            head: Some(Head {
                sha: state.standing.ci.head,
                branch: state.standing.ci.branch,
            }),
        }))
    }
}
