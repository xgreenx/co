//! What GitHub last told of the open requests and issues that can wait on the owner: the board's searches, and of each
//! request they find its merge state, its comments, whether it is open and who merges it. One thread of the daemon reads
//! it, after an event of GitHub and after a change of the store, so `co needs` answers from memory and waits for no
//! network. What [`OpenRequests`] holds of a request is taken from there.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    mem,
    panic::{
        self,
        AssertUnwindSafe,
    },
    slice,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        atomic::{
            AtomicBool,
            AtomicU64,
            Ordering,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Config,
    PrState,
    PullRequestRef,
    Repo,
    Whole as _,
};
use co_github::{
    Activity,
    Answers,
    ByPr,
    FileDiff,
    GitHub,
    GitHubError,
    KeptCarry,
    MergeState,
    MergeStatus,
    Part as Worker,
    Unread,
};
use co_ledger::needs::{
    Needs,
    NeedsError,
    Reads,
    Searches,
    Tells,
};
use co_messages::messages::room::{
    Part,
    Room,
};
use co_store::{
    settings::Settings,
    store::ReadStore,
    task::{
        Judge,
        NoReviews,
        Said,
    },
};
use jiff::Timestamp;

use crate::{
    event::GitHubEvent,
    hook::Kind,
    prs::Hears,
    standings::{
        OpenRequests,
        PERIOD,
        ReadChecks,
        Reader,
        SOON,
        Standing,
        Told,
    },
};

/// The shortest time from the start of one look to the next, so that a burst of events is read once.
const REST: Duration = Duration::from_secs(10);
/// The shortest time between two rounds of the searches: GitHub's index follows an event by some seconds, and it takes
/// thirty searches a minute.
const SEARCHES: Duration = Duration::from_secs(60);
/// How long the last whole look answers. One is due every [`PERIOD`], so an older one means that GitHub fails.
const ANSWERS: Duration = Duration::from_secs(10 * 60);

/// What GitHub said of one thing.
#[derive(Clone, Debug, Default)]
enum Heard<T> {
    /// It was not asked.
    #[default]
    Unasked,
    /// It was, and left the request out, as one that is gone.
    Nothing,
    /// It was not read, as a limit was used up: the next look asks for it again.
    Unread(Arc<GitHubError>),
    Said(T),
}

impl<T> From<Option<T>> for Heard<T> {
    fn from(answer: Option<T>) -> Heard<T> {
        answer.map_or(Heard::Nothing, Heard::Said)
    }
}

/// What GitHub said of one thing, and when it was asked.
#[derive(Clone, Debug)]
struct Asked<T> {
    heard: Heard<T>,
    at: Timestamp,
    /// Whether an event had just moved it then: the answer may be older than the event.
    lagging: bool,
}

impl<T> Default for Asked<T> {
    fn default() -> Asked<T> {
        Asked {
            heard: Heard::Unasked,
            at: Timestamp::MIN,
            lagging: false,
        }
    }
}

impl<T> Asked<T> {
    /// Nothing, as an event moved it.
    fn moved() -> Asked<T> {
        Asked {
            lagging: true,
            ..Asked::default()
        }
    }

    /// Whether it was asked and is as old as [`PERIOD`] at `now`.
    fn old(&self, now: Timestamp) -> bool {
        !matches!(self.heard, Heard::Unasked) && age(self.at, now) >= PERIOD
    }

    /// Whether it is what GitHub said, not right after an event, and `follows` has it stand at its age at `now`.
    fn stands(&self, now: Timestamp, follows: impl FnOnce(Duration) -> bool) -> bool {
        !self.lagging
            && matches!(self.heard, Heard::Said(_))
            && follows(age(self.at, now))
    }

    /// Takes it out once it is old at `now`, unless it stands by `follows`.
    fn renew(&mut self, now: Timestamp, follows: impl FnOnce(Duration) -> bool) {
        if self.old(now) && !self.stands(now, follows) {
            *self = Asked::default();
        }
    }
}

/// Whether the owner merges a request.
#[derive(Clone, Debug)]
struct Ruled {
    /// What its approves say.
    said: Said,
    /// The error where a limit was used up.
    owners: Result<bool, Arc<GitHubError>>,
    at: Timestamp,
}

/// What was read of a request.
#[derive(Clone, Debug, Default)]
struct Known {
    state: Asked<MergeState>,
    activity: Asked<Activity>,
    open: Asked<PrState>,
    /// Kept for [`PERIOD`]: who merges it hangs on the merge table and on other repositories too, of which no event names it.
    owners: Vec<Ruled>,
}

impl Known {
    /// Whether nothing of it is left.
    fn is_empty(&self) -> bool {
        matches!(
            (&self.state.heard, &self.activity.heard, &self.open.heard),
            (Heard::Unasked, Heard::Unasked, Heard::Unasked)
        ) && self.owners.is_empty()
    }
}

/// How long before `now` it was `at`.
fn age(at: Timestamp, now: Timestamp) -> Duration {
    now.duration_since(at).unsigned_abs()
}

/// What was read of GitHub.
#[derive(Clone, Debug, Default)]
struct Memory {
    /// The searches, and when they were made.
    searches: Option<(Searches, Timestamp)>,
    requests: BTreeMap<PullRequestRef, Known>,
}

/// What GitHub's events named since a look.
#[derive(Debug, Default)]
struct Moved {
    /// The requests and issues an event named.
    named: BTreeSet<PullRequestRef>,
    /// Where a check ended or a branch moved, on which hangs whether a request merges.
    repos: BTreeSet<Repo>,
    /// Whether a search may find something else.
    found: bool,
}

/// What the daemon keeps of GitHub for `co needs`.
pub struct Waiting {
    /// The accounts searched.
    accounts: &'static [&'static str],
    room: Arc<Room>,
    requests: Arc<OpenRequests>,
    /// What the looks read, some of it taken out to be read again.
    memory: Mutex<Memory>,
    /// The memory as the last look that ended well left it, and when that look began: a call answers from it, so it
    /// never lacks what a look is still reading.
    whole: Mutex<Option<(Arc<Memory>, Timestamp)>>,
    moved: Mutex<Moved>,
    /// How many events came.
    heard: AtomicU64,
    /// Whether the last look did not end well.
    failed: AtomicBool,
}

/// What the thread of [`Waiting`] reads.
pub struct WaitingSources {
    /// The company's store.
    pub store: Arc<ReadStore>,
    /// Who merges each repo's requests.
    pub settings: Settings,
    /// GitHub.
    pub github: Arc<dyn GitHub + Send + Sync>,
    /// What hears whether a repository's events come here.
    pub carry: Arc<KeptCarry>,
    /// The checks at each request's head.
    pub checks: Box<Reader>,
}

/// What a look reads.
#[derive(Clone, Copy)]
pub struct Outside<'r> {
    /// The company's store.
    pub store: &'r ReadStore,
    /// Whose merge a request is, and which reviews it needs.
    pub config: &'r Config,
    /// GitHub.
    pub github: &'r (dyn GitHub + Sync),
    /// The checks at each request's head.
    pub checks: &'r (dyn Fn(&[PullRequestRef]) -> ReadChecks + Sync),
    /// Whether an answer about a repository that was asked for this long ago stands until an event moves it.
    pub follows: &'r (dyn Fn(&Repo, Duration) -> bool + Sync),
}

impl Waiting {
    /// Nothing told yet, of the repositories of `accounts`; `room` tells of the store's changes, `requests` what is
    /// known of the open tasks' requests.
    pub fn of(
        accounts: &'static [&'static str],
        room: Arc<Room>,
        requests: Arc<OpenRequests>,
    ) -> Waiting {
        Waiting {
            accounts,
            room,
            requests,
            memory: Mutex::default(),
            whole: Mutex::default(),
            moved: Mutex::default(),
            heard: AtomicU64::default(),
            failed: AtomicBool::default(),
        }
    }

    /// What waits on the owner by the tasks in `store` and the settings `config`, from memory alone. Refused until GitHub told a first time, and
    /// once no look ended well for [`ANSWERS`].
    pub fn needs(&self, store: &ReadStore, config: &Config) -> Result<Needs, NeedsError> {
        let now = store.now();
        let (memory, read) = self
            .whole
            .lock()
            .whole()
            .clone()
            .ok_or(NeedsError::Untold)?;
        if now.duration_since(read).unsigned_abs() >= ANSWERS {
            return Err(NeedsError::Behind(read.into()));
        }
        let look = Look {
            kept: self,
            source: Source::Memory(memory),
            now,
        };
        let told = self.requests.told();
        Needs::of(
            &Reads {
                store,
                github: &look,
                carried: &told.by(config),
            },
            now.into(),
        )
    }

    /// Reads GitHub by `sources` from now on, on a thread of its own.
    pub fn follow(self: Arc<Self>, sources: WaitingSources) -> io::Result<()> {
        thread::Builder::new()
            .name("co needs".to_owned())
            .spawn(move || {
                loop {
                    let (began, seen) = (Instant::now(), self.changes());
                    let set = sources.settings.now();
                    let outside = Outside {
                        store: &sources.store,
                        config: &set.config,
                        github: &*sources.github,
                        checks: &*sources.checks,
                        follows: &|repo, age| sources.carry.follows(repo, age),
                    };
                    let looked = panic::catch_unwind(AssertUnwindSafe(|| {
                        Worker::here().does(|| self.look(outside))
                    }));
                    match looked {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => {
                            tracing::warn!(%error, "co_watch::waiting: the look failed")
                        }
                        Err(_) => tracing::error!("co_watch::waiting: the look panicked"),
                    }
                    self.room.wait(began + REST, |_| None::<()>);
                    self.room.wait(began + self.rest(), |_| {
                        (self.changes() != seen).then_some(())
                    });
                }
            })?;
        Ok(())
    }

    /// One look: forgets what moved or is old, and reads what `co needs` then lacks.
    pub fn look(&self, outside: Outside<'_>) -> Result<(), NeedsError> {
        let now = outside.store.now();
        self.failed.store(true, Ordering::SeqCst);
        self.forget(outside, now);
        let look = Look {
            kept: self,
            source: Source::GitHub(outside),
            now,
        };
        let told = self.requests.told();
        let reads = Reads {
            store: outside.store,
            github: &look,
            carried: &told.by(outside.config),
        };
        Needs::of(&reads, now.into())?;
        let memory = Arc::new(self.memory().clone());
        *self.whole.lock().whole() = Some((memory, now));
        self.failed.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// How long after the start of a look the next one is due that nothing calls for.
    pub fn rest(&self) -> Duration {
        let working = |known: &Known| matches!(&known.state.heard, Heard::Said(state) if state.status == MergeStatus::Unknown);
        if self.memory().requests.values().any(working) {
            SOON
        } else if self.failed.load(Ordering::SeqCst) || self.moved.lock().whole().found {
            SEARCHES
        } else {
            PERIOD
        }
    }

    /// Takes out what an event moved, and what is older than [`PERIOD`] at `now` where not each change of it is announced.
    fn forget(&self, outside: Outside<'_>, now: Timestamp) {
        let Moved {
            named,
            repos,
            found,
        } = mem::take(&mut *self.moved.lock().whole());
        let mut memory = self.memory();
        for pr in &named {
            let moved = Known {
                state: Asked::moved(),
                activity: Asked::moved(),
                open: Asked::moved(),
                owners: Vec::new(),
            };
            memory.requests.insert(pr.clone(), moved);
        }
        for (pr, known) in &mut memory.requests {
            if repos.contains(&pr.repo) {
                known.state = Asked::moved();
            }
        }
        if let Some((_, read)) = &mut memory.searches {
            // The last ones stand until new ones came: none is taken out.
            match found {
                true if age(*read, now) >= SEARCHES => *read = Timestamp::MIN,
                found => self.moved.lock().whole().found |= found,
            }
        }
        drop(memory);
        let settled = self.settled(outside, now);
        self.memory().requests.retain(|pr, known| {
            let follows = |age| (outside.follows)(&pr.repo, age);
            known
                .state
                .renew(now, |age| settled.contains(pr) && follows(age));
            known.activity.renew(now, follows);
            known.open.renew(now, follows);
            known.owners.retain(|ruled| age(ruled.at, now) < PERIOD);
            // What this look asks of one that an event moved keeps that it was moved.
            named.contains(pr) || repos.contains(&pr.repo) || !known.is_empty()
        });
    }

    /// The requests with an old merge state at whose heads every check ended.
    fn settled(&self, outside: Outside<'_>, now: Timestamp) -> BTreeSet<PullRequestRef> {
        let old = |(pr, known): (&PullRequestRef, &Known)| {
            let state = &known.state;
            let stands = state.old(now)
                && state.stands(now, |age| (outside.follows)(&pr.repo, age));
            stands.then(|| pr.clone())
        };
        let old: Vec<PullRequestRef> =
            self.memory().requests.iter().filter_map(old).collect();
        if old.is_empty() {
            return BTreeSet::new();
        }
        match (outside.checks)(&old) {
            Ok(checks) => {
                let (checks, _) = checks.apart();
                let ended = checks.into_iter().filter(|(_, ci)| ci.ended());
                ended.map(|(pr, _)| pr).collect()
            }
            Err(error) => {
                tracing::warn!(%error, "co_watch::waiting: no checks, so the merge states are read again");
                BTreeSet::new()
            }
        }
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().whole()
    }

    /// How many events and changes of the store came so far.
    fn changes(&self) -> [u64; 2] {
        [
            self.heard.load(Ordering::SeqCst),
            self.room.moves(Part::Store),
        ]
    }
}

impl Hears for Waiting {
    fn hear(&self, event: &GitHubEvent) {
        if event.going {
            return;
        }
        let mut moved = self.moved.lock().whole();
        moved.repos.insert(event.repo.clone());
        moved.named.extend(event.request());
        let searched = |account: &&str| event.repo.is_of(account);
        moved.found |= self.accounts.iter().any(searched)
            && !matches!(
                event.kind,
                Kind::CheckSuite | Kind::CheckRun | Kind::WorkflowRun | Kind::Push
            );
        drop(moved);
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}

/// Where a [`Look`] finds what GitHub says.
enum Source<'w> {
    /// In what the last whole look left, alone.
    Memory(Arc<Memory>),
    /// In what the looks keep; what is missing there is asked of GitHub and kept.
    GitHub(Outside<'w>),
}

/// One reading of what is kept.
struct Look<'w> {
    kept: &'w Waiting,
    source: Source<'w>,
    now: Timestamp,
}

impl Look<'_> {
    /// What it asks, where it asks.
    fn asks(&self) -> Option<Outside<'_>> {
        match &self.source {
            Source::Memory(_) => None,
            Source::GitHub(outside) => Some(*outside),
        }
    }

    /// What `read` takes from the memory it reads.
    fn remembers<T>(&self, read: impl FnOnce(&Memory) -> T) -> T {
        match &self.source {
            Source::Memory(memory) => read(memory),
            Source::GitHub(_) => read(&self.kept.memory()),
        }
    }

    /// What `held` finds of `pr` in `requests`: while it is fresh, or where nothing else is known of `pr` and GitHub is
    /// not asked.
    fn standing<'t, T>(
        &self,
        requests: &'t Told,
        pr: &PullRequestRef,
        known: &Heard<T>,
        held: impl FnOnce((&'t MergeState, &'t Activity)) -> T,
    ) -> Option<T> {
        let standing = match (self.asks(), known) {
            (None, Heard::Unasked) => requests.of(pr),
            _ => requests.fresh(pr, self.now).map(|(standing, _)| standing),
        };
        standing.and_then(Standing::told).map(held)
    }

    /// What `held` finds for each of `prs`, and where this look asks, what `read` tells of the others, kept where `keeps` says.
    fn each<T: Clone>(
        &self,
        prs: &[PullRequestRef],
        held: impl Fn(&PullRequestRef, Option<&Known>) -> Heard<T>,
        read: impl FnOnce(&dyn GitHub, &[PullRequestRef]) -> Result<Answers<T>, GitHubError>,
        keeps: impl Fn(&mut Known) -> &mut Asked<T>,
    ) -> Result<Answers<T>, GitHubError> {
        let mut told = ByPr::default();
        let mut unread = Unread::default();
        let mut missing = Vec::new();
        let asks = self.asks();
        self.remembers(|memory| {
            for pr in prs {
                match held(pr, memory.requests.get(pr)) {
                    Heard::Said(one) => drop(told.insert(pr.clone(), one)),
                    Heard::Nothing => {}
                    Heard::Unread(error) if asks.is_none() => {
                        unread.extend(Unread::all(
                            slice::from_ref(pr),
                            GitHubError::Kept(error),
                        ));
                    }
                    Heard::Unasked if asks.is_none() => {
                        unread.extend(Unread::all(
                            slice::from_ref(pr),
                            GitHubError::Unasked,
                        ));
                    }
                    Heard::Unread(_) | Heard::Unasked => missing.push(pr.clone()),
                }
            }
        });
        if let Some(outside) = asks.filter(|_| !missing.is_empty()) {
            let (news, lacking) =
                Answers::past_limit(read(outside.github, &missing), &missing)?.apart();
            for pr in &missing {
                let heard = match lacking.why(pr) {
                    Some(error) => Heard::Unread(Arc::clone(error)),
                    None => news.get(pr).cloned().into(),
                };
                self.keep(pr, |known| {
                    let one = keeps(known);
                    (one.heard, one.at) = (heard, self.now);
                });
            }
            told.extend(news);
            unread.extend(lacking);
        }
        Ok(Answers::new(told, unread))
    }

    fn keep(&self, pr: &PullRequestRef, keep: impl FnOnce(&mut Known)) {
        let mut memory = self.kept.memory();
        keep(memory.requests.entry(pr.clone()).or_default());
    }
}

impl Tells for Look<'_> {
    fn searches(&self) -> Result<Searches, NeedsError> {
        let held = self.remembers(|memory| memory.searches.clone());
        let Some(outside) = self.asks() else {
            return held.map(|(searches, _)| searches).ok_or(NeedsError::Untold);
        };
        let young = |read: &Timestamp| age(*read, self.now) < PERIOD;
        if let Some((searches, _)) = held.filter(|(_, read)| young(read)) {
            return Ok(searches);
        }
        let searches = Searches::of(outside.github, self.kept.accounts)?;
        self.kept.memory().searches = Some((searches.clone(), self.now));
        Ok(searches)
    }

    /// One that GitHub was still working out is asked for again at each look: nothing announces its end.
    fn merge_states(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<MergeState>, GitHubError> {
        let requests = self.kept.requests.told();
        let held = |pr: &PullRequestRef, known: Option<&Known>| {
            let known = known
                .map(|known| known.state.heard.clone())
                .unwrap_or_default();
            if let Some(state) =
                self.standing(&requests, pr, &known, |(state, _)| state.clone())
            {
                return Heard::Said(state);
            }
            match known {
                Heard::Said(state)
                    if self.asks().is_some() && state.status == MergeStatus::Unknown =>
                {
                    Heard::Unasked
                }
                state => state,
            }
        };
        self.each(
            prs,
            held,
            |github, prs| github.merge_states(prs),
            |known| &mut known.state,
        )
    }

    fn activity(&self, prs: &[PullRequestRef]) -> Result<Answers<Activity>, GitHubError> {
        let requests = self.kept.requests.told();
        let held = |pr: &PullRequestRef, known: Option<&Known>| {
            let known = known
                .map(|known| known.activity.heard.clone())
                .unwrap_or_default();
            let there =
                self.standing(&requests, pr, &known, |(_, activity)| activity.clone());
            there.map_or(known, Heard::Said)
        };
        self.each(
            prs,
            held,
            |github, prs| github.activity(prs),
            |known| &mut known.activity,
        )
    }

    fn pr_states(&self, prs: &[PullRequestRef]) -> Result<Answers<PrState>, GitHubError> {
        let held = |_: &PullRequestRef, known: Option<&Known>| {
            known
                .map(|known| known.open.heard.clone())
                .unwrap_or_default()
        };
        self.each(
            prs,
            held,
            |github, prs| github.pr_states(prs),
            |known| &mut known.open,
        )
    }

    /// From memory a request whose merger nobody worked out yet is untold: the next look, seconds away, tells.
    fn owner_merges(
        &self,
        pr: &PullRequestRef,
        said: &Said,
    ) -> Result<bool, GitHubError> {
        let held = self.remembers(|memory| {
            let mut owners = memory.requests.get(pr)?.owners.iter();
            owners
                .find(|ruled| ruled.said == *said)
                .map(|ruled| ruled.owners.clone())
        });
        let outside = match (self.asks(), held) {
            (_, Some(Ok(owners))) => return Ok(owners),
            (None, None) => return Err(GitHubError::Unasked),
            (None, Some(held)) => return held.map_err(GitHubError::Kept),
            (Some(outside), _) => outside,
        };
        let judge = Judge {
            table: &outside.config.approvals.merge,
            github: outside.github,
        };
        let requests = self.kept.requests.told();
        let listed = requests
            .fresh(pr, self.now)
            .and_then(|(standing, _)| standing.whole_files());
        let owners = |files: Option<&[FileDiff]>| {
            let ruling = judge.over(pr, said, files, &NoReviews)?;
            // A role that did not approve this commit yet may still leave it to the company.
            Ok(ruling.is_owners() && judge.awaited(pr, said, files).is_empty())
        };
        let owners = match listed {
            Some(files) => owners(files),
            None => outside
                .github
                .whole_files(pr)
                .and_then(|files| owners(files.as_deref())),
        };
        let owners = match owners {
            Ok(owners) => Ok(owners),
            Err(error) if error.limited() => Err(Arc::new(error)),
            Err(error) => return Err(error),
        };
        self.keep(pr, |known| {
            known.owners.retain(|ruled| ruled.said != *said);
            known.owners.push(Ruled {
                said: said.clone(),
                owners: owners.clone(),
                at: self.now,
            });
        });
        owners.map_err(GitHubError::Kept)
    }
}
