//! How the checks at the head of each PR stand, read from GitHub once for all who ask. An answer stands until an event
//! moves it, it is [`PERIOD`] old or the head's wait for its first workflow ends. While checks run, the first red one
//! moves it, and after that the end of a suite; once all have ended, any event of a check does, as a rerun starts. A
//! workflow's run moves nothing: its suite tells of its end, and its checks of its start.

use crate::{
    event::{
        GitHubEvent,
        PrChange,
    },
    hook::Kind,
    prs::Hears,
};
use co_core::{
    At,
    PullRequestRef,
    Sha,
    Whole as _,
};
use co_github::{
    Answers,
    ByPr,
    Ci,
    GitHub,
    GitHubError,
    Unread,
};
use co_messages::messages::room::{
    Part,
    Room,
};
use jiff::Timestamp;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

/// How long an answer stands with no event: a commit status, and a repository no webhook covers, announce nothing.
pub const PERIOD: Duration = Duration::from_secs(5 * 60);

/// The checks of each PR asked about, and the GitHub they are read from.
pub struct HeadChecks<G> {
    github: Arc<G>,
    room: Arc<Room>,
    kept: Mutex<HashMap<PullRequestRef, Kept>>,
    /// Held over a read of GitHub, so two who ask at once read it once.
    reading: Mutex<()>,
}

/// What is kept of a PR.
#[derive(Default)]
struct Kept {
    /// Its head when it was last read, which a check's event may name alone.
    head: Option<Sha>,
    stands: Stands,
    /// What GitHub last answered, and when it was asked; it stays when an event moves the PR.
    told: Option<(Box<Ci>, Timestamp)>,
}

/// Whether an answer stands.
#[derive(Clone, Copy, Default)]
enum Stands {
    /// None does: the next who asks has GitHub read.
    #[default]
    Moved,
    /// A read is under way, and no event came since it began.
    Reading,
    /// What GitHub last told does.
    Read,
}

impl Kept {
    /// The answer that stands at `now`.
    fn answer(&self, now: Timestamp) -> Option<&Ci> {
        self.stood()
            .filter(|(_, at)| now.duration_since(*at).unsigned_abs() < PERIOD)
            .filter(|(ci, _)| ci.settles().is_none_or(|settles| At::from(now) < settles))
            .map(|(ci, _)| ci.as_ref())
    }

    /// What GitHub told and no event moved since.
    fn stood(&self) -> Option<&(Box<Ci>, Timestamp)> {
        match self.stands {
            Stands::Read => self.told.as_ref(),
            Stands::Moved | Stands::Reading => None,
        }
    }

    /// Whether `event`, which names this PR, may have moved its checks.
    fn moved_by(&self, event: &GitHubEvent) -> bool {
        let Some((ci, _)) = self.stood() else {
            return true;
        };
        match event.kind {
            Kind::PullRequest => event.change != Some(PrChange::Aside),
            _ if event.head.as_ref().is_some_and(|head| *head != ci.head) => true,
            _ if ci.ended() => true,
            Kind::CheckRun => !event.going && !ci.red(),
            _ => !event.going,
        }
    }
}

impl<G> HeadChecks<G> {
    /// The checks as `github` tells them; `room` is told of each read that brought some.
    pub fn of(github: Arc<G>, room: Arc<Room>) -> HeadChecks<G> {
        HeadChecks {
            github,
            room,
            kept: Mutex::default(),
            reading: Mutex::default(),
        }
    }

    /// The GitHub they are read from.
    pub fn github(&self) -> Arc<G> {
        Arc::clone(&self.github)
    }

    /// What GitHub last told of each PR it was asked about after `since`, and when that was, whether it still stands or
    /// not. GitHub is not asked.
    pub fn told(&self, since: Timestamp) -> Vec<(PullRequestRef, Ci, Timestamp)> {
        let kept = self.kept.lock().whole();
        let told = kept.iter().filter_map(|(pr, one)| {
            let (ci, at) = one.told.as_ref().filter(|(_, at)| *at >= since)?;
            Some((pr.clone(), ci.as_ref().clone(), *at))
        });
        told.collect()
    }

    /// The PRs whose checks `event` may have moved: each is read again once somebody asks. Hearing it twice moves no
    /// more than once, unless a read began between.
    pub fn hear(&self, event: &GitHubEvent) -> Vec<PullRequestRef> {
        if !matches!(
            event.kind,
            Kind::PullRequest | Kind::CheckSuite | Kind::CheckRun
        ) {
            return Vec::new();
        }
        let head = event.head.as_ref();
        let mut kept = self.kept.lock().whole();
        if let Some(number) = event.number {
            let repo = event.repo.clone();
            kept.entry(PullRequestRef { repo, number }).or_default();
        }
        let named = kept.iter_mut().filter(|(pr, one)| {
            let at_head = head.is_some() && one.head.as_ref() == head;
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
    pub fn read(
        &self,
        prs: &[PullRequestRef],
        now: Timestamp,
    ) -> Result<Answers<Ci>, GitHubError> {
        let reading = self.reading.lock().whole();
        let (mut found, due) = self.standing(prs, now);
        let mut unread = Unread::default();
        if !due.is_empty() {
            let read =
                Answers::past_limit(self.github.checks(&due), &due).map(Answers::apart);
            self.keep(&due, read.as_ref().ok().map(|(read, _)| read), now);
            drop(reading);
            let (read, not_read) = read?;
            unread = not_read;
            // A PR GitHub tells nothing of is read at each ask: a mark for it would have the page ask on and on.
            if !read.is_empty() {
                self.room.moved(Part::Runs);
            }
            found.extend(read);
        }
        Ok(Answers::new(found, unread))
    }

    /// The answers that stand for `prs` at `now`, and the PRs without one, each marked as being read.
    fn standing(
        &self,
        prs: &[PullRequestRef],
        now: Timestamp,
    ) -> (ByPr<Ci>, Vec<PullRequestRef>) {
        let mut kept = self.kept.lock().whole();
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
        let mut kept = self.kept.lock().whole();
        for pr in due {
            let one = kept.entry(pr.clone()).or_default();
            let told = read.and_then(|read| read.get(pr));
            if let Some(ci) = told {
                one.head = Some(ci.head.clone());
                one.told = Some((Box::new(ci.clone()), at));
            }
            one.stands = match (one.stands, told) {
                (Stands::Reading, Some(_)) => Stands::Read,
                _ => Stands::Moved,
            };
        }
    }
}
