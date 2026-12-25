//! What GitHub last told of the open tasks' requests: how the checks stand at each head, the merge state and whose merge
//! it is, and which earlier verdicts count. One thread of the daemon reads it, after an event of GitHub and after a
//! change of the store, so a command answers from memory and waits for no network. It tells and decides nothing: the
//! gate of a merge reads GitHub itself.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::mem;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use co_core::{MergeTable, PrState, PullRequestRef, Repo, Ruling, Sha, Verdict, Whole as _};
use co_github::{ByPr, Ci, GitHub, GitHubError, KeptCarry, MergeStatus, Tips};
use co_messages::messages::room::{Part, Room};
use co_store::raised::TaskQuestions;
use co_store::roster::{Roster, RosterError};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{
    Ahead as _, Carries, Judge, KeptFiles, MergeState, Merger, Moves, NoReviews, Said, Task, Tasks as _, Who,
};
use jiff::Timestamp;
use thiserror::Error;

use crate::event::GitHubEvent;
use crate::next::{Around, Merging};
use crate::prs::Hears;

/// How long a merge state stands without an event of its repository: GitHub announces none once it worked one out.
const FRESH: Duration = Duration::from_secs(60);
/// The longest time between two looks: a sample that repairs a notice GitHub did not deliver, which nothing announces.
const PERIOD: Duration = Duration::from_secs(60);
/// The shortest time from the start of one look to the next, so that a burst of events is read once.
const REST: Duration = Duration::from_secs(2);

/// What GitHub last told of the open requests.
#[derive(Clone, Debug, Default)]
pub struct Told {
    /// When the last look began of which every read came through, else the first; none before one.
    at: Option<Timestamp>,
    requests: BTreeMap<PullRequestRef, Standing>,
    carried: Carried,
}

/// How one open request stands; what GitHub never told of it is none.
#[derive(Clone, Debug, Default)]
pub struct Standing {
    /// The checks at its head.
    pub ci: Option<Ci>,
    /// Its merge, once its reviews are in.
    pub merge: Option<Merge>,
}

/// The merge of a request whose reviews are in.
#[derive(Clone, Debug)]
pub struct Merge {
    /// The head the reviews are in at.
    pub head: Option<Sha>,
    /// Whether it merges, as GitHub worked it out.
    pub state: MergeState,
    /// What the reviews said that whose merge it is rests on.
    pub said: Said,
    /// Who merges it; none where GitHub did not list its files, or it is open no more.
    pub merger: Option<Merger>,
    read: Timestamp,
}

impl Merge {
    /// Whether what GitHub told at `head` still stands at `now`.
    fn stands(&self, head: Option<&Sha>, now: Timestamp) -> bool {
        self.head.as_ref() == head
            && self.state.status != MergeStatus::Unknown
            && now.duration_since(self.read).unsigned_abs() < FRESH
    }
}

/// Why a look came to nothing.
#[derive(Debug, Error)]
pub enum LookError {
    /// The store did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The staff's roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
}

/// The checks at the head of each request asked about, or why GitHub did not tell them.
pub type ReadChecks = Result<ByPr<Ci>, GitHubError>;

/// Reads them from any thread.
pub type Reader = dyn Fn(&[PullRequestRef]) -> ReadChecks + Send;

/// What a look reads.
pub struct Outside<'r> {
    /// The company's store.
    pub store: &'r ReadStore,
    /// Who merges each repo's requests.
    pub merge: &'r MergeTable,
    /// GitHub.
    pub github: &'r dyn GitHub,
    /// The files read of it before.
    pub files: &'r KeptFiles,
    /// The checks at each request's head.
    pub checks: &'r dyn Fn(&[PullRequestRef]) -> ReadChecks,
    /// The moment.
    pub now: Timestamp,
}

impl Told {
    /// How old this is: when the last look began of which every read came through, else the first; none before one.
    pub fn at(&self) -> Option<Timestamp> {
        self.at
    }

    /// How `pr` stands; none for one no open task links, or not yet.
    pub fn of(&self, pr: &PullRequestRef) -> Option<&Standing> {
        self.requests.get(pr)
    }

    /// Which earlier verdicts count.
    pub fn carried(&self) -> &Carried {
        &self.carried
    }

    /// The merge of each request whose reviews are in.
    pub(crate) fn merges(&self) -> impl Iterator<Item = (&PullRequestRef, &Merge)> {
        self.requests
            .iter()
            .filter_map(|(pr, standing)| Some((pr, standing.merge.as_ref()?)))
    }

    /// How the open requests stand now, by `outside` and `carry`. Of a request in no repository of `moved` a merge state
    /// of `last` stands while it is fresh; what a failed read did not tell stays as `last` has it, with its time.
    pub fn read<C: Carries + ?Sized>(
        outside: &Outside<'_>,
        carry: &mut C,
        last: &Told,
        moved: &BTreeSet<Repo>,
    ) -> Result<Told, LookError> {
        let now = outside.now;
        let around = Around {
            roster: Roster::of(outside.store)?,
            store: outside.store,
        };
        let listing = outside.store.tasks()?;
        let open: Vec<&Task> = listing.iter().filter(|task| task.open()).collect();
        let prs: Vec<&PullRequestRef> = open.iter().flat_map(|task| task.unsettled()).collect();
        carry.expect(&prs);
        let mut recorder = Recorder {
            carry,
            carried: Carried::default(),
        };
        let mut at_merge = BTreeMap::new();
        for task in &open {
            let mut turns = task.turns(&mut recorder);
            for pr in task.unsettled() {
                let Ok(Some(turn)) = turns.turn(pr) else { continue };
                if turn.who == Who::Merge
                    && let Ok(said) = turns.said(pr, turn.sha.as_ref(), listing.iter())
                {
                    at_merge.insert(pr.clone(), (turn.sha, said));
                }
            }
        }
        let mut look = Look {
            outside,
            last,
            now,
            whole: true,
        };
        let mut merges = look.merges(at_merge, moved);
        let refs: Vec<PullRequestRef> = prs.into_iter().collect::<BTreeSet<_>>().into_iter().cloned().collect();
        let mut checks = look.checks(&refs);
        // What a request lacks is asked at the head GitHub names, which may be newer than its thread's.
        for task in &open {
            let mut turns = task.turns(&mut recorder);
            for pr in task.unsettled() {
                if let Some(ci) = checks.get(pr).filter(|ci| !ci.draft)
                    && let Err(error) = turns.ballots(&pr.into(), Some(&ci.head), None)
                {
                    tracing::debug!(%error, %pr, "co_watch::standings::Told::read: the reviews at its head are untold");
                }
            }
        }
        let standing = |pr: PullRequestRef| {
            let standing = Standing {
                ci: checks.remove(&pr),
                merge: merges.remove(&pr),
            };
            (pr, standing)
        };
        let mut told = Told {
            at: None,
            requests: refs.into_iter().map(standing).collect(),
            carried: Carried::default(),
        };
        told.at = last.at.filter(|_| !look.whole).or(Some(now));
        // Whose move a task is asks more of the carry than its requests' turns do.
        let (staffing, merging) = (around.roster.staffing(), Merging::of_all(&told));
        for task in &open {
            let moves = Moves {
                staffing: &staffing,
                rows: &around.rows(task)?,
                merges: &merging,
                questions: &TaskQuestions::default(),
            };
            task.turns(&mut recorder).next_owners(&moves);
        }
        told.carried = recorder.carried;
        Ok(told)
    }
}

/// One look at GitHub.
struct Look<'l> {
    outside: &'l Outside<'l>,
    last: &'l Told,
    now: Timestamp,
    /// Whether every read so far came through.
    whole: bool,
}

impl Look<'_> {
    /// The merge of each of `at_merge`, a request with its head and what its reviews said.
    fn merges(
        &mut self,
        at_merge: BTreeMap<PullRequestRef, (Option<Sha>, Said)>,
        moved: &BTreeSet<Repo>,
    ) -> BTreeMap<PullRequestRef, Merge> {
        let last = |pr: &PullRequestRef| self.last.of(pr)?.merge.as_ref();
        let due: Vec<PullRequestRef> = at_merge
            .iter()
            .filter(|(pr, (head, _))| {
                moved.contains(&pr.repo) || !last(pr).is_some_and(|merge| merge.stands(head.as_ref(), self.now))
            })
            .map(|(pr, _)| pr.clone())
            .collect();
        let read = if due.is_empty() {
            Ok(ByPr::new())
        } else {
            self.outside.github.merge_states(&due)
        };
        // A request the answer leaves out is untold; one of an answer that failed stays as it was.
        let mut untold: BTreeSet<PullRequestRef> = due.into_iter().collect();
        let mut states = read.unwrap_or_else(|error| {
            tracing::warn!(%error, "co_watch::standings::Look::merges: GitHub did not tell the merge states");
            self.whole = false;
            untold.clear();
            ByPr::new()
        });
        let judge = Judge {
            table: self.outside.merge,
            github: self.outside.github,
        };
        let mut merges = BTreeMap::new();
        for (pr, (head, said)) in at_merge {
            let kept = || {
                let merge = self.last.of(&pr)?.merge.as_ref()?;
                (merge.head == head && !untold.contains(&pr)).then(|| (merge.state.clone(), merge.read))
            };
            let Some((state, read)) = states.remove(&pr).map(|state| (state, self.now)).or_else(kept) else {
                continue;
            };
            let ruling = (state.state == PrState::Open).then(|| {
                let at = (&pr, head.as_ref());
                self.outside.files.ruling(&judge, at, (&said, &NoReviews), self.now)
            });
            let merger = match ruling {
                Some(Ok(Ruling::Company)) => Some(Merger::Manager),
                Some(Ok(Ruling::Owner(_))) => Some(Merger::Owner),
                Some(Err(error)) => {
                    tracing::warn!(%error, %pr, "co_watch::standings::Look::merges: GitHub did not list its files");
                    self.whole = false;
                    None
                }
                None => None,
            };
            let merge = Merge {
                head,
                state,
                said,
                merger,
                read,
            };
            merges.insert(pr, merge);
        }
        merges
    }

    /// The checks at the head of each of `prs`.
    fn checks(&mut self, prs: &[PullRequestRef]) -> ByPr<Ci> {
        if prs.is_empty() {
            return ByPr::new();
        }
        (self.outside.checks)(prs).unwrap_or_else(|error| {
            tracing::warn!(%error, "co_watch::standings::Look::checks: GitHub did not tell how CI stands");
            self.whole = false;
            let kept = |pr: &PullRequestRef| Some((pr.clone(), self.last.of(pr)?.ci.clone()?));
            prs.iter().filter_map(kept).collect()
        })
    }
}

/// What a carry was asked and answered in one look. It answers the same again and reads nothing.
#[derive(Clone, Debug, Default)]
pub struct Carried {
    heads: HashMap<(PullRequestRef, Sha), Option<Vec<Sha>>>,
    counts: HashMap<(PullRequestRef, Question), Option<bool>>,
}

/// A yes or no a carry gives on a verdict, by the commits that decide it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Question {
    /// Whether a verdict given at `given` on `base` counts at `at`.
    Kept {
        at: Sha,
        given: Option<Sha>,
        base: Option<Sha>,
    },
    /// Whether the base branch holds `base`; whether the verdict names its commit counts too.
    OnBase { named: bool, base: Option<Sha> },
    /// Whether `after` holds `before`, both bases of verdicts; whether the later one names its commit counts too.
    ReadsOn {
        named: bool,
        before: Option<Sha>,
        after: Option<Sha>,
    },
}

impl Question {
    fn kept(at: &Sha, verdict: &Verdict) -> Question {
        Question::Kept {
            at: at.clone(),
            given: verdict.sha.clone(),
            base: verdict.base_sha.clone(),
        }
    }

    fn on_base(verdict: &Verdict) -> Question {
        Question::OnBase {
            named: verdict.sha.is_some(),
            base: verdict.base_sha.clone(),
        }
    }

    fn reads_on(before: &Verdict, after: &Verdict) -> Question {
        Question::ReadsOn {
            named: after.sha.is_some(),
            before: before.base_sha.clone(),
            after: after.base_sha.clone(),
        }
    }
}

/// No look has told it, or GitHub did not answer the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("GitHub did not tell it yet")]
pub struct Untold;

impl Carried {
    fn counts(&self, pr: &PullRequestRef, question: Question) -> Result<bool, Untold> {
        self.counts
            .get(&(pr.clone(), question))
            .copied()
            .flatten()
            .ok_or(Untold)
    }
}

impl Carries for &Carried {
    type Error = Untold;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, Untold> {
        let told = self.heads.get(&(pr.clone(), sha.clone()));
        told.cloned().flatten().ok_or(Untold)
    }

    fn kept(&mut self, pr: &PullRequestRef, sha: &Sha, verdict: &Verdict) -> Result<bool, Untold> {
        self.counts(pr, Question::kept(sha, verdict))
    }

    fn on_base(&mut self, pr: &PullRequestRef, verdict: &Verdict) -> Result<bool, Untold> {
        self.counts(pr, Question::on_base(verdict))
    }

    fn reads_on(&mut self, pr: &PullRequestRef, before: &Verdict, after: &Verdict) -> Result<bool, Untold> {
        self.counts(pr, Question::reads_on(before, after))
    }

    /// Every answer is held.
    fn hold(&mut self, _held: bool) {}

    /// It asks GitHub nothing.
    fn expect(&mut self, _prs: &[&PullRequestRef]) {}

    /// It compares nothing.
    fn told(&mut self, _pr: &PullRequestRef, _tips: &Tips, _age: Duration) {}
}

/// A carry that keeps each answer it passes on; a failed one as untold.
struct Recorder<'c, C: ?Sized> {
    carry: &'c mut C,
    carried: Carried,
}

impl<C: Carries + ?Sized> Recorder<'_, C> {
    fn count(
        &mut self,
        pr: &PullRequestRef,
        question: Question,
        answer: impl FnOnce(&mut C) -> Result<bool, C::Error>,
    ) -> Result<bool, C::Error> {
        let answer = answer(self.carry);
        let kept = answer.as_ref().ok().copied();
        self.carried.counts.insert((pr.clone(), question), kept);
        answer
    }
}

impl<C: Carries + ?Sized> Carries for Recorder<'_, C> {
    type Error = C::Error;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, C::Error> {
        let answer = self.carry.heads(pr, sha);
        let kept = answer.as_ref().ok().cloned();
        self.carried.heads.insert((pr.clone(), sha.clone()), kept);
        answer
    }

    fn kept(&mut self, pr: &PullRequestRef, sha: &Sha, verdict: &Verdict) -> Result<bool, C::Error> {
        self.count(pr, Question::kept(sha, verdict), |carry| carry.kept(pr, sha, verdict))
    }

    fn on_base(&mut self, pr: &PullRequestRef, verdict: &Verdict) -> Result<bool, C::Error> {
        self.count(pr, Question::on_base(verdict), |carry| carry.on_base(pr, verdict))
    }

    fn reads_on(&mut self, pr: &PullRequestRef, before: &Verdict, after: &Verdict) -> Result<bool, C::Error> {
        self.count(pr, Question::reads_on(before, after), |carry| {
            carry.reads_on(pr, before, after)
        })
    }

    fn hold(&mut self, held: bool) {
        self.carry.hold(held);
    }

    fn expect(&mut self, prs: &[&PullRequestRef]) {
        self.carry.expect(prs);
    }

    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        self.carry.told(pr, tips, age);
    }
}

/// What the daemon keeps of the open requests, for every command that shows them.
pub struct OpenRequests {
    room: Arc<Room>,
    told: Mutex<Arc<Told>>,
    /// The repositories GitHub told an event of since the last look began.
    moved: Mutex<BTreeSet<Repo>>,
    /// How many events came.
    heard: AtomicU64,
    /// How many looks ended.
    looked: AtomicU64,
}

/// What the thread of [`OpenRequests`] reads.
pub struct RequestSources {
    /// The company's store.
    pub store: Arc<ReadStore>,
    /// Who merges each repo's requests.
    pub merge: MergeTable,
    /// GitHub.
    pub github: Arc<dyn GitHub + Send + Sync>,
    /// What the daemon has read of GitHub to tell which earlier verdicts count.
    pub carry: Arc<KeptCarry>,
    /// The checks at each request's head.
    pub checks: Box<Reader>,
}

impl OpenRequests {
    /// Nothing told yet; `room` tells of the store's changes.
    pub fn of(room: Arc<Room>) -> OpenRequests {
        OpenRequests {
            room,
            told: Mutex::default(),
            moved: Mutex::default(),
            heard: AtomicU64::default(),
            looked: AtomicU64::default(),
        }
    }

    /// What GitHub last told. It waits for nothing.
    pub fn told(&self) -> Arc<Told> {
        Arc::clone(&self.told.lock().whole())
    }

    /// How many looks took the place of the one before. Each wakes the room, so whoever works something out of
    /// [`OpenRequests::told`] waits there for this to move.
    pub fn looked(&self) -> u64 {
        self.looked.load(Ordering::SeqCst)
    }

    /// Looks at GitHub by `looks` from now on, on a thread of its own.
    pub fn follow(self: Arc<Self>, looks: RequestSources) -> io::Result<()> {
        let files = KeptFiles::default();
        thread::Builder::new().name("co standings".to_owned()).spawn(move || {
            loop {
                let (began, seen) = (Instant::now(), self.changes());
                let look = AssertUnwindSafe(|| self.look(&looks, &files));
                match panic::catch_unwind(look) {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => tracing::warn!(%error, "co_watch::standings: the look failed"),
                    Err(_) => tracing::error!("co_watch::standings: the look panicked"),
                }
                self.room.wait(began + REST, |_| None::<()>);
                self.room
                    .wait(Instant::now() + PERIOD, |_| (self.changes() != seen).then_some(()));
            }
        })?;
        Ok(())
    }

    /// One look at GitHub, which takes the place of the last.
    pub fn look(&self, looks: &RequestSources, files: &KeptFiles) -> Result<(), LookError> {
        looks.carry.read_ahead(&looks.store)?;
        let moved = mem::take(&mut *self.moved.lock().whole());
        let outside = Outside {
            store: &looks.store,
            merge: &looks.merge,
            github: &*looks.github,
            files,
            checks: &*looks.checks,
            now: looks.store.now(),
        };
        let last = self.told();
        let told = looks.carry.lend(|carry| Told::read(&outside, carry, &last, &moved));
        match told {
            Ok(told) => {
                *self.told.lock().whole() = Arc::new(told);
                self.looked.fetch_add(1, Ordering::SeqCst);
                self.room.wake();
                Ok(())
            }
            Err(error) => {
                self.moved.lock().whole().extend(moved);
                Err(error)
            }
        }
    }

    /// How many events and changes of the store came so far.
    fn changes(&self) -> [u64; 2] {
        [self.heard.load(Ordering::SeqCst), self.room.moves(Part::Store)]
    }
}

impl Hears for OpenRequests {
    /// Has the thread look again; the end of a run is told by an event of its own.
    fn hear(&self, event: &GitHubEvent) {
        if event.going {
            return;
        }
        self.moved.lock().whole().insert(event.repo.clone());
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}
