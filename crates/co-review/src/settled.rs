//! Where a merged pull request stands. GitHub's part of it stays as it is, so it is kept on disk; the reviewers' verdicts
//! are the store's own.

use std::{
    fs,
    io,
    path::PathBuf,
    slice,
    time::Duration,
};

use co_core::{
    At,
    IfThere as _,
    PrState,
    PullRequestRef,
    Replace as _,
    Sha,
};
use co_github::GitHub;
use co_store::store::ReadStore;
use co_sys::OwnFolder as _;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    state::{
        Opening,
        Remembered,
        Reviews,
        Standing,
    },
};

/// How long after its merge a check of a request may still begin.
const CALM: Duration = Duration::from_secs(60 * 60);

/// GitHub's part of where a merged pull request stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Settled {
    /// When GitHub told it.
    at: At,
    /// The head that merged.
    head: Sha,
    /// The lines before the verdicts.
    before: String,
}

impl Settled {
    fn of(standing: &Standing, at: At) -> Settled {
        Settled {
            at,
            head: standing.ci.head.clone(),
            before: format!("{}checks: {}\n", Opening(standing), standing.checks()),
        }
    }
}

/// The folder of those kept, one file for each pull request.
#[derive(Clone, Debug)]
pub struct SettledStates(pub PathBuf);

impl SettledStates {
    fn path(&self, pr: &PullRequestRef) -> PathBuf {
        self.0
            .join(pr.repo.as_str())
            .join(format!("{}.json", pr.number))
    }

    /// That of `pr`; none where it is not kept. A file that does not read is none, and is written anew.
    fn read(&self, pr: &PullRequestRef) -> Option<Settled> {
        let read = || -> io::Result<Option<Settled>> {
            let text = fs::read(self.path(pr)).if_there()?;
            Ok(text.map(|text| serde_json::from_slice(&text)).transpose()?)
        };
        read().unwrap_or_else(|error| {
            tracing::warn!(%pr, %error, "co_review::settled: what was kept of a merged request does not read");
            None
        })
    }

    fn keep(&self, pr: &PullRequestRef, settled: &Settled) {
        let path = self.path(pr);
        let write = || -> io::Result<()> {
            if let Some(folder) = path.parent() {
                folder.make_own()?;
            }
            path.replace_with(&serde_json::to_vec(settled)?)
        };
        if let Err(error) = write() {
            tracing::warn!(%pr, %error, "co_review::settled: a merged request is asked about at each look");
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Where `pr` stands once it merged: as `kept` has it, else as `github` tells, which is kept from an hour after the
    /// merge on, once each check ended. What people write goes on after a merge, so it is left to GitHub's page. None for one that did not merge: it may be opened again. None too for one that no task links, of which
    /// `github` is asked nothing.
    pub fn once_merged(
        &self,
        github: &impl GitHub,
        kept: &SettledStates,
        pr: &PullRequestRef,
    ) -> Result<Option<Remembered>, CompanyError> {
        let Some(given) = self.reviews(pr)? else {
            return Ok(None);
        };
        let settled = match kept.read(pr) {
            Some(settled) => settled,
            None => {
                let now = self.store.as_ref().now();
                let settlement =
                    github.settlements(slice::from_ref(pr))?.whole()?.remove(pr);
                let Some(settlement) =
                    settlement.filter(|one| one.state == PrState::Merged)
                else {
                    return Ok(None);
                };
                let (standing, ..) = Standing::read(github, pr)?;
                let settled = Settled::of(&standing, now.into());
                let calm = settlement
                    .at
                    .is_some_and(|at| Timestamp::from(at) + CALM <= now);
                if calm && standing.ci.running.is_empty() {
                    kept.keep(pr, &settled);
                }
                settled
            }
        };
        let Settled { at, head, before } = settled;
        let reviews = Reviews {
            given: Some(&given),
            head: &head,
        };
        Ok(Some(Remembered {
            next: None,
            text: format!(
                "{before}{reviews}people: not looked up for a merged request, see {pr}\n"
            ),
            at,
            // A later push to its branch is none of its own.
            head: None,
            facts: None,
        }))
    }
}
