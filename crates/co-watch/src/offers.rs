//! The merges that wait for nothing but the owner's word: each goes onto the owner's list by its author's merge line, and
//! comes off once the request's head is another one.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{io, mem};

use co_core::{PrState, PullRequestRef, Refusal, Repo, Sha};
use co_github::{GitHub, GitHubError};
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::Mailroom;
use co_messages::messages::record::MergeLine;
use co_messages::messages::room::{Part, Room};
use co_messages::msg::merge::Whose;
use co_messages::send::Sending;
use jiff::{SignedDuration, Timestamp};
use thiserror::Error;

use crate::duty::{Duty, News, Tell};
use crate::event::GitHubEvent;
use crate::prs::Hears;

/// The shortest sleep. A read is overdue only where no pass could run, which is no reason to turn without a pause.
const PAUSE: Duration = Duration::from_secs(60);
/// How long the duty sleeps while no request is to be read again: its news wakes it.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);
/// How long after GitHub was read for a request it is read again without an event: GitHub sends none once it has worked
/// out whether one merges, and one may be lost.
const AGAIN: SignedDuration = SignedDuration::from_mins(10);

/// Tells whose merge a line asks for.
pub trait Judges: Send + 'static {
    /// As GitHub and the store have it now.
    fn whose(&self, line: &MergeLine) -> Result<Whose, Refusal>;
}

/// The requests and the commits that GitHub's events named since the duty last looked.
#[derive(Default)]
pub(crate) struct Named {
    pub(crate) requests: BTreeSet<PullRequestRef>,
    pub(crate) commits: BTreeSet<(Repo, Sha)>,
}

/// What hears of the requests with an open merge line.
#[derive(Clone)]
pub struct OfferNews {
    room: Arc<Room>,
    named: Arc<Mutex<Named>>,
    /// How many events of these requests came.
    heard: Arc<AtomicU64>,
}

impl OfferNews {
    /// What hears of those in `room`.
    pub fn of(room: Arc<Room>) -> OfferNews {
        OfferNews {
            room,
            named: Arc::default(),
            heard: Arc::default(),
        }
    }

    pub(crate) fn named(&self) -> MutexGuard<'_, Named> {
        self.named.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Hears for OfferNews {
    fn hear(&self, event: &GitHubEvent) {
        // Only what a line asks for is kept, so that what nobody follows does not add up.
        let asked = self.room.read(|mailroom| {
            let mut lines = mailroom.last_lines();
            lines.any(|line| line.pr.repo == event.repo || line.first().any(|first| first.repo == event.repo))
        });
        if !asked {
            return;
        }
        let mut named = self.named();
        if let Some(number) = event.number {
            named.requests.insert(PullRequestRef {
                repo: event.repo.clone(),
                number,
            });
        }
        if let Some(head) = &event.head {
            named.commits.insert((event.repo.clone(), head.clone()));
        }
        drop(named);
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}

/// What wakes the duty: an event of a request with a line, another line, hold or merge on the owner's list, or a change
/// of the tasks, whose verdicts and switches it reads.
pub(crate) struct Moved {
    news: OfferNews,
    seen: Option<(BTreeMap<PullRequestRef, Subject>, bool, [u64; 2])>,
}

impl Moved {
    /// One whose first wait ends at once.
    pub(crate) fn of(news: OfferNews) -> Moved {
        Moved { news, seen: None }
    }
}

impl News for Moved {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let (OfferNews { room, heard, .. }, seen) = (&self.news, &self.seen);
            let now = room.wait(Instant::now() + IDLE, |mailroom| {
                let now = (
                    Subject::logged(mailroom),
                    mailroom.self_merge().is_some(),
                    [heard.load(Ordering::SeqCst), room.moves(Part::Store)],
                );
                (seen.as_ref() != Some(&now)).then_some(now)
            });
            if now.is_some() {
                self.seen = now;
                return Ok(());
            }
        }
    }
}

/// What GitHub's answer about a request was read for: another line, another verdict or another hold makes it old.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Subject {
    /// Its last open merge line; none for one that was answered once its merge stood on the owner's list.
    line: Option<MergeLine>,
    /// How many entries the request's thread has.
    said: usize,
    /// How many members hold it.
    holds: usize,
    /// Whether its task asks the owner about each merge.
    asks: bool,
}

impl Subject {
    /// Each request that a line or the owner's list asks about, as far as the log tells.
    fn logged(mailroom: &Mailroom) -> BTreeMap<PullRequestRef, Subject> {
        let subject = |pr: &PullRequestRef, line: Option<&MergeLine>| Subject {
            line: line.cloned(),
            said: 0,
            holds: mailroom.pr_holds(pr).len(),
            asks: false,
        };
        let listed = mailroom.offers().filter_map(|item| item.link.as_ref());
        let listed = listed.map(|pr| (pr.clone(), subject(pr, None)));
        let asked = mailroom
            .last_lines()
            .map(|line| (line.pr.clone(), subject(&line.pr, Some(line))));
        listed.chain(asked).collect()
    }

    /// The same with what the tasks that `staff` holds say of each.
    pub(crate) fn followed(room: &Room, staff: &KeptStaff) -> Result<BTreeMap<PullRequestRef, Subject>, Refusal> {
        let mut followed = room.read(Subject::logged);
        staff.read(|index, _| {
            for (pr, subject) in &mut followed {
                let url = pr.to_string();
                let task = index.task_of(&url).ok().flatten();
                subject.said = task.map_or(0, |task| task.thread(&url).len());
                subject.asks = task.is_some_and(|task| !task.merges_without_owner());
            }
        })?;
        Ok(followed)
    }

    /// Whether one of GitHub's events that `named` holds is about the request `pr`, its line's head or what merges first.
    pub(crate) fn is_named(&self, pr: &PullRequestRef, named: &Named) -> bool {
        let commit = |sha: Sha| named.commits.contains(&(pr.repo.clone(), sha));
        let of_line = |line: &MergeLine| {
            line.first().any(|first| named.requests.contains(first)) || line.sha.parse().is_ok_and(commit)
        };
        named.requests.contains(pr) || self.line.as_ref().is_some_and(of_line)
    }
}

/// When GitHub was read for a request, or did not answer.
struct Read {
    subject: Subject,
    at: Timestamp,
    /// Whether the company merges it, which no event changes.
    company: bool,
}

/// The duty.
pub struct Offers<G, J> {
    /// The staff, whose tasks hold the verdicts.
    pub staff: Arc<KeptStaff>,
    /// What writes on the owner's list, over the log that holds the lines.
    pub sending: Sending,
    /// GitHub, which tells each request's head.
    pub github: Arc<G>,
    /// What tells whose merge a line asks for.
    pub judge: J,
    /// What the routes heard.
    pub news: OfferNews,
    read: BTreeMap<PullRequestRef, Read>,
}

/// Why a pass offered nothing.
#[derive(Debug, Error)]
pub enum OffersError {
    /// The tasks did not read.
    #[error(transparent)]
    Staff(#[from] Refusal),
    /// GitHub did not tell the heads.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

impl<G, J> Offers<G, J> {
    /// One that has read nothing yet.
    pub fn of(staff: Arc<KeptStaff>, sending: Sending, github: Arc<G>, judge: J, news: OfferNews) -> Offers<G, J> {
        Offers {
            staff,
            sending,
            github,
            judge,
            news,
            read: BTreeMap::new(),
        }
    }

    /// Whether GitHub is to be read for `pr` at `now`, after the events that `named` it.
    fn is_due(&self, pr: &PullRequestRef, subject: &Subject, named: &Named, now: Timestamp) -> bool {
        let Some(read) = self.read.get(pr).filter(|read| read.subject == *subject) else {
            return true;
        };
        !read.company && (subject.is_named(pr, named) || now.duration_since(read.at) >= AGAIN)
    }
}

impl<G, J: Judges> Offers<G, J> {
    /// Takes a merge of an older commit than `head` off the owner's list, and puts the one that `line` asks for there
    /// where it is the owner's and nothing else is missing; answers whether the company merges it. A request without a
    /// `head` is not open.
    fn look(&self, pr: &PullRequestRef, line: Option<&MergeLine>, head: Option<&Sha>) -> Result<bool, Refusal> {
        let Some(head) = head else {
            return Ok(false);
        };
        self.sending
            .merge_moved(pr, head)
            .map_err(|e| Refusal::new(e.to_string()))?;
        let Some(line) = line.filter(|line| line.sha == head.as_str()) else {
            return Ok(false);
        };
        if self.sending.room.read(|mailroom| mailroom.was_offered(pr, head)) {
            return Ok(false);
        }
        match self.judge.whose(line)? {
            Whose::Company => Ok(true),
            Whose::NotYet => Ok(false),
            Whose::Owner(offer) => self.sending.offer_merge(line, *offer).map(|_| false),
        }
    }
}

impl<G: GitHub + Send + Sync + 'static, J: Judges> Duty for Offers<G, J> {
    const NAME: &'static str = "offers";
    type Told = ();
    type Error = OffersError;

    fn every(&self, now: Timestamp) -> Duration {
        let open = self.read.values().filter(|read| !read.company);
        let next = open.map(|read| AGAIN - now.duration_since(read.at)).min();
        next.map_or(IDLE, |left| {
            Duration::try_from(left).map_or(PAUSE, |left| left.max(PAUSE))
        })
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(Moved::of(self.news.clone()))))
    }

    fn pass(&mut self, (): &mut (), now: Timestamp) -> Result<Vec<Tell>, OffersError> {
        let mut due = Subject::followed(&self.sending.room, &self.staff)?;
        let named = mem::take(&mut *self.news.named());
        self.read.retain(|pr, _| due.contains_key(pr));
        due.retain(|pr, subject| self.is_due(pr, subject, &named, now));
        if due.is_empty() {
            return Ok(Vec::new());
        }
        let prs: Vec<PullRequestRef> = due.keys().cloned().collect();
        let heads = self.github.heads(&prs);
        // One that does not read waits as long as one that did: what stays wrong is not asked at each change.
        for (pr, subject) in due {
            let mut company = false;
            if let Ok(heads) = &heads {
                let head = heads.get(&pr).filter(|head| head.state == PrState::Open);
                let head = head.and_then(|head| head.sha.parse::<Sha>().ok());
                company = self
                    .look(&pr, subject.line.as_ref(), head.as_ref())
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, %pr, "co_watch::offers: whose merge it is is not known");
                        false
                    });
            }
            let at = now;
            self.read.insert(pr, Read { subject, at, company });
        }
        heads?;
        Ok(Vec::new())
    }
}
