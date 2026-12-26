//! Pull requests to join: where a repository has more that are ready or finished than it may have, the authors of the
//! youngest hear which older one theirs lies nearest to, and the command that joins them. Each hears of a request once.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use co_core::{Build, ConfigError, PullRequestRef, Refusal};
use co_github::github::GitHub;
use co_github::{GitHubError, MainRow, OpenPull};
use co_messages::members::KeptStaff;
use co_messages::messages::record::Wake;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, Tell};

/// How often the duty looks.
const PACE: Duration = Duration::from_secs(10 * 60);

/// The duty: a pass over the open requests of each repository whose main branch is watched.
pub struct Crowded<G> {
    /// The company's `build/`, whose rows say how many there may be.
    pub build: Build,
    /// The staff, whose tasks name the authors.
    pub staff: Arc<KeptStaff>,
    /// GitHub, which tells the open requests.
    pub github: Arc<G>,
}

/// The requests whose authors heard, while they are open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CrowdedTold(BTreeSet<PullRequestRef>);

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum CrowdedError {
    /// The rows did not read.
    #[error(transparent)]
    Rows(#[from] ConfigError),
    /// The tasks did not read.
    #[error(transparent)]
    Staff(#[from] Refusal),
    /// GitHub did not tell the requests.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

/// The open requests of a repository that may have fewer.
struct Crowd<'a> {
    /// The oldest that are ready or finished, as many as may be: they take the others in.
    stay: Vec<&'a OpenPull>,
    /// The others that are, the oldest first.
    join: Vec<&'a OpenPull>,
}

impl<'a> Crowd<'a> {
    /// Of `open`, of which `most` may be ready or finished `now`. One of a fork, one that stands alone and one no member
    /// goes on with is in neither.
    fn of(open: &'a [OpenPull], most: usize, now: Timestamp, goes_on: impl Fn(&OpenPull) -> bool) -> Crowd<'a> {
        let mut done: Vec<&OpenPull> = open.iter().filter(|one| !one.fork && one.done(now)).collect();
        done.retain(|one| !one.change().alone() && goes_on(one));
        done.sort_by_key(|one| (Reverse(!one.draft), one.opened));
        let join = done.split_off(most.min(done.len()));
        Crowd { stay: done, join }
    }

    /// What the author of `one`, which is to join, hears; `by` names who opened the other.
    fn told(&self, one: &OpenPull, by: impl Fn(&PullRequestRef) -> Option<String>) -> Option<String> {
        let change = one.change();
        let into = change.nearest(&self.stay)?;
        let shared = match change.shares(into).as_slice() {
            [] => "no file of yours".to_owned(),
            [file] => format!("`{file}` too"),
            [file, rest @ ..] => format!("`{file}` and {} more of your files", rest.len()),
        };
        let whose = by(&into.pr).map_or_else(String::new, |name| format!(", {name}'s"));
        let (repo, pr, link, title) = (&one.pr.repo, &one.pr, &into.pr, &into.title);
        let (done, most) = (self.stay.len() + self.join.len(), self.stay.len());
        Some(format!(
            "**{pr} goes into another request:** {repo} has {done} that are ready or finished, and at most {most} may be.\n- \
             **Nearest:** {link} ({title}){whose}; it changes {shared}.\n- **Join it:** `co pr join {link}`, from the folder \
             of your branch, puts your commits there, tells its author and closes yours.\n- Does yours merge within minutes, \
             or that one? Then leave it. This comes once."
        ))
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Crowded<G> {
    const NAME: &'static str = "crowded";
    type Told = CrowdedTold;
    type Error = CrowdedError;

    fn every(&self, _: Timestamp) -> Duration {
        PACE
    }

    fn pass(&mut self, told: &mut CrowdedTold, now: Timestamp) -> Result<Vec<Tell>, CrowdedError> {
        let mut tells = Vec::new();
        let mut unread = None;
        let mut read = false;
        for row in MainRow::all(&self.build)? {
            // One that GitHub does not show the App keeps nobody of the others from hearing.
            let pulls = match OpenPull::of(&*self.github, &row.repo) {
                Ok(pulls) => pulls,
                Err(error) => {
                    tracing::warn!(repo = %row.repo, %error, "crowded: the open requests did not read");
                    unread.get_or_insert(error);
                    continue;
                }
            };
            read = true;
            told.0
                .retain(|pr| pr.repo != row.repo || pulls.iter().any(|one| one.pr == *pr));
            let heard = self.staff.read(|index, roster| {
                let author = |pr: &PullRequestRef| roster.goes_on(index.open(), pr);
                let crowd = Crowd::of(&pulls, row.most_ready, now, |one| author(&one.pr).is_some());
                let new = crowd.join.iter().filter(|one| !told.0.contains(&one.pr));
                let tell = |one: &&OpenPull| {
                    let (member, _) = author(&one.pr)?;
                    let text = crowd.told(one, |pr| author(pr).map(|(_, name)| name.to_owned()))?;
                    Some((one.pr.clone(), Tell::ask(member.to_owned(), text, Wake::Now)))
                };
                new.filter_map(tell).collect::<Vec<_>>()
            })?;
            for (pr, tell) in heard {
                told.0.insert(pr);
                tells.push(tell);
            }
        }
        if let Some(error) = unread.filter(|_| !read) {
            return Err(error.into());
        }
        Ok(tells)
    }
}
