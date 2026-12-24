//! How the checks at the head of each PR stand, read from GitHub once for all who ask. An answer stands until an event
//! moves it or it is [`PERIOD`] old. While checks run, the first red one moves it, and after that the end of a suite;
//! once all have ended, any event of a check does, as a rerun starts. A workflow's run moves nothing: its suite tells of
//! its end, and its checks of its start.

use crate::event::{GitHubEvent, PrChange};
use crate::hook::Kind;
use crate::prs::Hears;
use co_core::PullRequestRef;
use co_github::{ByPr, Ci, GitHub, GitHubError, RollupState};
use jiff::Timestamp;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How long an answer stands with no event: a commit status, and a repository no webhook covers, announce nothing.
pub const PERIOD: Duration = Duration::from_secs(5 * 60);

/// The checks of each PR asked about, and the GitHub they are read from.
pub struct HeadChecks<G> {
    github: Arc<G>,
    kept: Mutex<HashMap<PullRequestRef, Kept>>,
    /// Held over a read of GitHub, so two who ask at once read it once.
    reading: Mutex<()>,
}

/// What is kept of a PR.
#[derive(Default)]
struct Kept {
    /// Its head when it was last read, which a check's event may name alone.
    head: Option<String>,
    stands: Stands,
}

/// Whether an answer stands.
#[derive(Default)]
enum Stands {
    /// None does: the next who asks has GitHub read.
    #[default]
    Moved,
    /// A read is under way, and no event came since it began.
    Reading,
    /// GitHub answered this, asked at this time.
    Read(Box<Ci>, Timestamp),
}

impl Kept {
    /// The answer that stands at `now`.
    fn answer(&self, now: Timestamp) -> Option<&Ci> {
        match &self.stands {
            Stands::Read(ci, at) if now.duration_since(*at).unsigned_abs() < PERIOD => Some(ci.as_ref()),
            Stands::Moved | Stands::Reading | Stands::Read(..) => None,
        }
    }

    /// Whether `event`, which names this PR, may have moved its checks.
    fn moved_by(&self, event: &GitHubEvent) -> bool {
        let Stands::Read(ci, _) = &self.stands else {
            return true;
        };
        let waits = matches!(ci.state, Some(RollupState::Pending | RollupState::Expected));
        match event.kind {
            Kind::PullRequest => event.change != Some(PrChange::Aside),
            _ if event.head.as_ref().is_some_and(|head| head.to_string() != ci.head) => true,
            _ if ci.running.is_empty() && !waits => true,
            Kind::CheckRun => !event.going && !ci.red(),
            _ => !event.going,
        }
    }
}

impl<G> HeadChecks<G> {
    /// The checks as `github` tells them.
    pub fn of(github: Arc<G>) -> HeadChecks<G> {
        HeadChecks {
            github,
            kept: Mutex::default(),
            reading: Mutex::default(),
        }
    }

    /// The GitHub they are read from.
    pub fn github(&self) -> Arc<G> {
        Arc::clone(&self.github)
    }

    /// The PRs whose checks `event` may have moved: each is read again once somebody asks. Hearing it twice moves no
    /// more than once, unless a read began between.
    pub fn hear(&self, event: &GitHubEvent) -> Vec<PullRequestRef> {
        if !matches!(event.kind, Kind::PullRequest | Kind::CheckSuite | Kind::CheckRun) {
            return Vec::new();
        }
        let head = event.head.as_ref().map(ToString::to_string);
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(number) = event.number {
            let repo = event.repo.clone();
            kept.entry(PullRequestRef { repo, number }).or_default();
        }
        let named = kept.iter_mut().filter(|(pr, one)| {
            let at_head = head.is_some() && one.head == head;
            pr.repo == event.repo && (event.number == Some(pr.number) || at_head)
        });
        let mut moved = Vec::new();
        for (pr, one) in named {
            if one.moved_by(event) {
                one.stands = Stands::Moved;
                moved.push(pr.clone());
            }
        }
        moved
    }
}

impl<G: Send + Sync> Hears for HeadChecks<G> {
    /// Has the checks `event` may have moved read again once somebody asks.
    fn hear(&self, event: &GitHubEvent) {
        HeadChecks::hear(self, event);
    }
}

impl<G: GitHub> HeadChecks<G> {
    /// How the checks of each of `prs` stand at `now`: GitHub is read, once for all of them, for those no answer stands
    /// for. A PR GitHub names no commit of is left out.
    pub fn read(&self, prs: &[PullRequestRef], now: Timestamp) -> Result<ByPr<Ci>, GitHubError> {
        let reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut found, due) = self.standing(prs, now);
        if !due.is_empty() {
            let read = self.github.checks(&due);
            self.keep(&due, read.as_ref().ok(), now);
            found.extend(read?);
        }
        drop(reading);
        Ok(found)
    }

    /// The answers that stand for `prs` at `now`, and the PRs without one, each marked as being read.
    fn standing(&self, prs: &[PullRequestRef], now: Timestamp) -> (ByPr<Ci>, Vec<PullRequestRef>) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let mut found = ByPr::new();
        let mut due = Vec::new();
        for pr in prs {
            let one = kept.entry(pr.clone()).or_default();
            if let Some(ci) = one.answer(now) {
                found.insert(pr.clone(), ci.clone());
            } else {
                one.stands = Stands::Reading;
                due.push(pr.clone());
            }
        }
        (found, due)
    }

    /// Keeps what the read of `due` told at `at`, but for a PR an event moved since the read began. One it told nothing
    /// of, or a read that failed, is read again at the next ask.
    fn keep(&self, due: &[PullRequestRef], read: Option<&ByPr<Ci>>, at: Timestamp) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        for pr in due {
            let one = kept.entry(pr.clone()).or_default();
            let told = read.and_then(|read| read.get(pr));
            if let Some(ci) = told {
                one.head = Some(ci.head.clone());
            }
            one.stands = match (&one.stands, told) {
                (Stands::Reading, Some(ci)) => Stands::Read(Box::new(ci.clone()), at),
                _ => Stands::Moved,
            };
        }
    }
}
