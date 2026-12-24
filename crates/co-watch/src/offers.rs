//! The merges that wait for nothing but the owner's word: each goes onto the owner's list by its author's merge line, and
//! comes off once the request's head is another one.

use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use co_core::{PrState, PullRequestRef, Refusal, Repo, Sha};
use co_github::{GitHub, GitHubError};
use co_messages::members::KeptStaff;
use co_messages::messages::record::MergeLine;
use co_messages::messages::room::Room;
use co_messages::msg::merge::Whose;
use co_messages::send::Sending;
use jiff::{SignedDuration, Timestamp};
use thiserror::Error;

use crate::duty::{Duty, Tell};
use crate::event::GitHubEvent;
use crate::prs::Hears;

/// How often the log and the store are looked at for a line, an approve or a hold that is new. It asks GitHub nothing.
const EVERY: Duration = Duration::from_secs(60);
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
struct Named {
    requests: BTreeSet<PullRequestRef>,
    commits: BTreeSet<(Repo, Sha)>,
}

/// What hears of the requests with an open merge line.
#[derive(Clone)]
pub struct OfferNews {
    room: Arc<Room>,
    named: Arc<Mutex<Named>>,
}

impl OfferNews {
    /// What hears of those in `room`.
    pub fn of(room: Arc<Room>) -> OfferNews {
        OfferNews {
            room,
            named: Arc::default(),
        }
    }

    fn named(&self) -> MutexGuard<'_, Named> {
        self.named.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Hears for OfferNews {
    fn hear(&self, event: &GitHubEvent) {
        // Only what a line asks for is kept, so that what nobody follows does not add up.
        let asked = self
            .room
            .read(|mailroom| mailroom.last_lines().any(|line| line.pr.repo == event.repo));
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
    }
}

/// What GitHub's answer about a request was read for: another line, another verdict or another hold makes it old.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Subject {
    /// Its last open merge line; none for one that was answered once its merge stood on the owner's list.
    line: Option<MergeLine>,
    /// How many entries the request's thread has.
    said: usize,
    /// How many members hold it.
    holds: usize,
}

/// When GitHub was read for a request.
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

    /// The requests followed, each with what it is to be read for.
    fn followed(&self) -> Result<BTreeMap<PullRequestRef, Subject>, Refusal> {
        let mut followed: BTreeMap<PullRequestRef, Subject> = self.sending.room.read(|mailroom| {
            let subject = |pr: &PullRequestRef, line: Option<&MergeLine>| Subject {
                line: line.cloned(),
                said: 0,
                holds: mailroom.pr_holds(pr).len(),
            };
            let listed = mailroom.offers().filter_map(|item| item.link.as_ref());
            let listed = listed.map(|pr| (pr.clone(), subject(pr, None)));
            let asked = mailroom
                .last_lines()
                .map(|line| (line.pr.clone(), subject(&line.pr, Some(line))));
            listed.chain(asked).collect()
        });
        self.staff.read(|index, _| {
            for (pr, subject) in &mut followed {
                let url = pr.to_string();
                let task = index.task_of(&url).ok().flatten();
                subject.said = task.map_or(0, |task| task.thread(&url).len());
            }
        })?;
        Ok(followed)
    }

    /// Whether GitHub is to be read for `pr` at `now`, after the events that `named` it.
    fn is_due(&self, pr: &PullRequestRef, subject: &Subject, named: &Named, now: Timestamp) -> bool {
        let Some(read) = self.read.get(pr).filter(|read| read.subject == *subject) else {
            return true;
        };
        let commit = |sha: Sha| named.commits.contains(&(pr.repo.clone(), sha));
        let line = subject.line.as_ref();
        let heard = named.requests.contains(pr) || line.is_some_and(|line| line.sha.parse().is_ok_and(commit));
        !read.company && (heard || now.duration_since(read.at) >= AGAIN)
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

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn pass(&mut self, (): &mut (), now: Timestamp) -> Result<Vec<Tell>, OffersError> {
        let mut due = self.followed()?;
        let named = mem::take(&mut *self.news.named());
        self.read.retain(|pr, _| due.contains_key(pr));
        due.retain(|pr, subject| self.is_due(pr, subject, &named, now));
        if due.is_empty() {
            return Ok(Vec::new());
        }
        // One that is not read to its end is due again at the next pass.
        self.read.retain(|pr, _| !due.contains_key(pr));
        let prs: Vec<PullRequestRef> = due.keys().cloned().collect();
        let heads = self.github.heads(&prs)?;
        for (pr, subject) in due {
            let head = heads.get(&pr).filter(|head| head.state == PrState::Open);
            let head = head.and_then(|head| head.sha.parse::<Sha>().ok());
            match self.look(&pr, subject.line.as_ref(), head.as_ref()) {
                Ok(company) => {
                    let at = now;
                    self.read.insert(pr, Read { subject, at, company });
                }
                Err(error) => tracing::warn!(%error, %pr, "co_watch::offers: whose merge it is is not known"),
            }
        }
        Ok(Vec::new())
    }
}
