//! The daemon's `watch.github` route: it takes each event the listener hands on at once and queues it by pull request
//! and by what it may be news of, a workflow's run that is no PR's by its commit. A worker re-reads what GitHub holds
//! now and tells the member who linked the PR, once per merge, per review, per comment, per person's commit on a PR of
//! ours, and per head and CI outcome, a red one again once a rerun fails. A PR's state is read only where its event
//! may have moved it: a title, a label or an asked review reads none, and a push only where a reviewer judged the PR.
//! A merge's notice rides; it wakes only a member whose own open PR was stacked on the merged one, as a close unmerged
//! wakes that member.
//! Passed CI rides too, and is told to each reviewer whose verdict the head left behind: one with an open ask for the
//! PR's review wakes. A push to a head that runs no check is told to them a minute later, in a notice that rides
//! ([`Pushed`]). The author hears that every review is in, once the last came and CI passed, and wakes. The end of a
//! release's runs wakes the release operator who approved its commit ([`Approved`]). Of a PR no open task links it
//! reads only, where its state moved, whether it requests the owner's review ([`Requests`]). A PR an ask is parked until
//! is read for its merge or close first, linked or not, and its settle logged returns those asks to their queues; the
//! same read, and an approval by the owner, takes the items that wait on the PR off the owner's list. A PR the owner
//! merged where he alone merges is told to the managers too. The same read records the PR's merge, close or reopening in
//! each open task linking it, and the worker's start takes as moved each PR that merged or closed with an ask or an item
//! still waiting on it or its task still holding it open, for what no webhook said; that read is tried again at each
//! event until GitHub answers. Of a comment or a review from outside the repository it reads
//! nothing: the member who linked the PR gets its link from the event alone, one in an [`HOUR`] for each PR. News a
//! failed read or notice left untold is kept, each once, and told first at the next event the worker takes. What it took
//! and has not told is in a file, so the next start tells it. A panic while telling drops the news it held, and the
//! worker goes on to the next.

mod ci;
mod merges;
mod posts;
mod pushes;
mod rooms;
mod runs;
mod told;
mod waiting;

pub use rooms::{
    GitHubSettlements,
    Notify,
    RoomNotices,
    Settles,
    TaskSettles,
};
pub use waiting::Full;

use crate::{
    event::{
        ApprovedRoute,
        GitHubEvent,
        GitHubRoute,
        PrChange,
    },
    headchecks::HeadChecks,
    hook::{
        delivery::Kind,
        linked::{
            Linked,
            Present,
        },
        logged::{
            Logged,
            Untold,
        },
        notices::{
            told::{
                Once,
                Told,
            },
            waiting::{
                Item,
                News,
                Waiting,
            },
        },
        reach::Reach,
        reports::{
            Reports,
            Watch,
        },
        requests::{
            Requests,
            Reviews,
        },
        trunk::{
            Trunk,
            Watched,
        },
    },
    mergelooks::HearsComplete,
    prs::Hears,
    unsaid::KnowsYes,
    watched::WatchedRows,
};
use co_core::{
    At,
    Build,
    Clock,
    Home,
    Live,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    daemon::Serves,
};
use co_github::{
    Activity,
    Carry,
    GitHub,
    GitHubError,
    KeptCarry,
    Note,
    Part,
    Settlement,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    members::KeptStaff,
    messages::record::Wake,
    queue::{
        HeldPr,
        UnholdPr,
        UnholdRoute,
    },
    send::{
        Secrets as _,
        Sending,
    },
};
use co_store::{
    index::Index,
    roster::Absent,
    settings::Settings,
    store::ReadStore,
    task::Task,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use lru::LruCache;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        VecDeque,
    },
    io,
    mem,
    num::NonZeroUsize,
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::PathBuf,
    slice,
    sync::Arc,
    thread,
    time::Duration,
};

/// The most news a failed read or notice keeps for the next event; past it the oldest is dropped untold.
const KEPT: usize = 1024;
/// How many things told are kept, so a redelivery or another event about the same news tells nothing again.
const TOLD: NonZeroUsize = NonZeroUsize::new(4096).expect("4096 is not zero");
/// How long after a link from outside the repository the next one on the same PR is told.
const HOUR: SignedDuration = SignedDuration::from_hours(1);

/// The `watch.approved` route's handler, which hands the worker of [`Notices`] each approve.
pub struct Approves {
    waiting: Arc<Waiting>,
}

impl Serves for Approves {
    type Route = ApprovedRoute;
    type Error = Full;

    fn serve(&self, pr: PullRequestRef) -> Result<(), Full> {
        self.waiting.add(Item::Pr(pr, News::Approve))
    }
}

/// Ends holds as [`Sending`] does, and has the worker of [`Notices`] look at the request: one of a person that was held as it opened
/// makes its task then, since no event of GitHub tells of the end.
pub struct Unholds {
    sending: Sending,
    waiting: Arc<Waiting>,
}

impl Answer<UnholdRoute> for Unholds {
    fn answer(&self, asking: &Asking, ask: UnholdPr) -> Result<Vec<HeldPr>, Refusal> {
        let pr = ask.pr.clone();
        let ended = Answer::<UnholdRoute>::answer(&self.sending, asking, ask)?;
        // The hold has ended all the same.
        if let Err(error) = self.waiting.add(Item::Pr(pr.clone(), News::Aside)) {
            tracing::warn!(%pr, %error, "co watch.github: a request that is held no more is looked at only at its next event");
        }
        Ok(ended)
    }
}

/// The `watch.github` route's handler: it queues each event's news for the worker and answers at once.
pub struct Notices {
    waiting: Arc<Waiting>,
    /// The main branches at whose pushes their checks are read.
    watched: Watched,
    /// The checks an event moves, before its news is queued.
    checks: Arc<dyn Hears>,
}

/// What the route's worker reads and writes through.
pub struct GitHubPorts<G> {
    /// What it reads.
    pub reads: WorkerReads<G>,
    /// What it writes to.
    pub ledgers: Ledgers,
    /// What is told of the PRs and the issues no task holds, and of the main branches.
    pub unlinked: Unlinked,
}

/// What the route's worker reads.
pub struct WorkerReads<G> {
    /// The tasks and the roster: the daemon's one copy of them.
    pub staff: Arc<KeptStaff>,
    /// The plans, whose rows say whom a merge asks to end one.
    pub plans: Arc<ReadStore>,
    /// The checks of the PRs, and the GitHub all else is read from, again for each event.
    pub checks: Arc<HeadChecks<G>>,
    /// Who merges each repo's PRs, and which reviews each needs: the managers hear of the owner's merges where he alone
    /// merges.
    /// The members whom its limits keep off get no notice.
    pub settings: Settings,
    /// The build folder, whose table of what needs a yes is read at each push.
    pub build: Build,
    /// The members' sessions: a notice goes past a member it finds none for.
    pub reach: Arc<dyn Reach>,
    /// Which earlier verdicts count at a head, kept by the events that come.
    pub carry: Arc<KeptCarry>,
    /// What the owner's decisions say of the requests that name them.
    pub yes: Arc<dyn KnowsYes>,
    /// The time the links from outside a repository are told by.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl<G> WorkerReads<G> {
    /// What `read` finds in the tasks and the staff, whom notices reach where a look at the machine says so.
    fn present<T>(
        &self,
        read: impl FnOnce(&Index, &Present<'_>) -> T,
    ) -> Result<T, Refusal> {
        let reached = self.reach.look();
        let set = self.settings.now();
        self.staff.read(|index, roster| {
            let present = Present {
                roster,
                limits: &set.limits,
                reached: &*reached,
            };
            read(index, &present)
        })
    }
}

/// What the route's worker writes to.
pub struct Ledgers {
    /// Its notices.
    pub notices: Arc<dyn Notify>,
    /// A PR's merge or close, for the asks parked until it.
    pub settles: Arc<dyn Settles>,
    /// A linked PR's merge, close or reopening, in its tasks.
    pub records: Arc<dyn TaskSettles>,
    /// What hears of the requests whose reviews are all in.
    pub complete: Arc<dyn HearsComplete>,
    /// The file of the news not told yet, which the next start tells.
    pub untold: PathBuf,
}

/// What the route's worker looks for beside the linked PRs; none in a store that is a copy.
pub struct Unlinked {
    /// The PRs that request the owner's review.
    pub reviews: Option<Reviews>,
    /// The issues somebody is to be told of.
    pub reports: Option<Reports>,
    /// The main branches whose checks are watched.
    pub mains: Live<WatchedRows>,
}

impl Notices {
    /// The route, with its worker started on `ports`. `home` holds the co a notice names.
    pub fn start<G: GitHub + Send + Sync + 'static>(
        ports: GitHubPorts<G>,
        home: &Home,
    ) -> io::Result<Notices> {
        let GitHubPorts {
            reads,
            ledgers:
                Ledgers {
                    notices,
                    settles,
                    records,
                    complete,
                    untold,
                },
            unlinked,
        } = ports;
        let github = reads.checks.github();
        let heard: Arc<dyn Hears> = reads.checks.clone();
        let waiting = Arc::new(Waiting::of(untold));
        let queue = Arc::clone(&waiting);
        let reports = unlinked
            .reports
            .map(|reports| Watch::of(reports, Arc::clone(&github)));
        let trunk = Trunk::of(
            unlinked.mains,
            Arc::clone(&github),
            Arc::clone(&reads.staff),
            reads.settings.clone(),
            Arc::clone(&reads.reach),
        );
        let watched = trunk.watched();
        let requests = unlinked.reviews.map(|reviews| {
            Requests::of(
                reviews,
                Arc::clone(&reads.staff),
                reads.settings.clone(),
                Arc::clone(&github),
            )
        });
        let mut teller = Teller {
            reads,
            github,
            log: Logged::of(notices),
            co: home.co(),
            settles,
            records,
            complete,
            requests,
            reports,
            trunk,
            told: LruCache::new(TOLD),
            outside: LruCache::new(TOLD),
            insiders: LruCache::new(TOLD),
            behind: true,
            kept: VecDeque::new(),
            fresh: BTreeMap::new(),
            unchecked: BTreeMap::new(),
        };
        thread::Builder::new()
            .name("co watch.github".to_owned())
            .spawn(move || {
                teller.guarded("the start's reads", |teller| teller.awaited_runs());
                teller.guarded("the start's reads", |teller| teller.catch_up());
                teller.guarded("the start's reads", |teller| teller.search());
                teller.guarded("the start's reads", |teller| teller.mains());
                loop {
                    let news = queue.next(teller.rests());
                    teller.guarded("news", |teller| {
                        if let Some(news) = news {
                            teller.heard(news);
                        }
                        teller
                            .trunk
                            .overdue(&mut teller.log, teller.reads.clock.now());
                        teller.waited();
                        teller.mains();
                    });
                    queue.told(teller.untold());
                }
            })?;
        Ok(Notices {
            waiting,
            watched,
            checks: heard,
        })
    }

    /// What ends holds by `sending` and hands the same worker each request that was let go.
    pub fn unholds(&self, sending: Sending) -> Unholds {
        Unholds {
            sending,
            waiting: Arc::clone(&self.waiting),
        }
    }

    /// What hands the same worker each approve of a member's.
    pub fn approves(&self) -> Approves {
        Approves {
            waiting: Arc::clone(&self.waiting),
        }
    }

    /// Queues the news `event` may bring: of the PR it names, else, for a workflow's run alone, of its commit's runs;
    /// and for any workflow's run, going on or ended, of the runs of its repository somebody waits on, since an approval
    /// has a run go on. One of a kind no notice follows, or of CI that goes on, brings nothing else. A workflow's end is
    /// no news of a PR: its suite's end is.
    fn take(&self, event: &GitHubEvent) -> Result<(), Full> {
        if event.kind == Kind::WorkflowRun {
            self.queue(event, Item::Awaited(event.repo.clone()))?;
        }
        if event.going {
            return Ok(());
        }
        // The run of a merge queue ends before its commit comes to the branch, and none may follow.
        let landed = event.kind == Kind::Push
            && event
                .branch
                .as_ref()
                .is_some_and(|branch| self.watched.holds(&event.repo, branch));
        if landed || event.kind == Kind::WorkflowRun && event.number.is_none() {
            self.queue(event, Item::Main(event.repo.clone()))?;
        }
        let repo = event.repo.clone();
        let news = match (News::of(event.kind), event.number, &event.head) {
            (Some(news), Some(number), _) => {
                let pr = PullRequestRef { repo, number };
                match (event.outside, event.change) {
                    (Some(outside), _) => Item::Outside(pr, news, outside),
                    (None, Some(PrChange::Pushed)) => Item::Pr(pr, News::Pushed),
                    (None, Some(PrChange::Ready)) => Item::Pr(pr, News::Ready),
                    (None, Some(PrChange::Edited | PrChange::Aside)) => {
                        Item::Pr(pr, News::Aside)
                    }
                    (None, Some(PrChange::State) | None) => Item::Pr(pr, news),
                }
            }
            _ if event.kind == Kind::Issues => Item::Issues(repo),
            (None, None, Some(head)) if event.kind == Kind::WorkflowRun => {
                Item::Runs(repo, head.clone())
            }
            _ => {
                tracing::debug!(delivery = event.delivery.as_ref().map(display), kind = %event.kind, "co watch.github: no news to read");
                return Ok(());
            }
        };
        self.queue(event, news)
    }

    /// Queues `news`, which `event` brought.
    fn queue(&self, event: &GitHubEvent, news: Item) -> Result<(), Full> {
        self.waiting.add(news).inspect_err(|full| {
            tracing::warn!(delivery = event.delivery.as_ref().map(display), error = %full, "co watch.github: refused");
        })
    }
}

impl Serves for Notices {
    type Route = GitHubRoute;
    type Error = Full;

    fn serve(&self, event: GitHubEvent) -> Result<(), Full> {
        self.checks.hear(&event);
        self.take(&event)
    }
}

/// The worker: the staff it reads tasks and the roster through, what its members never take, the GitHub it re-reads, who
/// merges each repo's PRs, the parents every `co` process keeps, the `co` a notice names, the log it tells through, what
/// hears of complete reviews, the review requests and the issues it looks for, the member and thing of each notice it told, when it last told a link
/// from outside on each PR, whether each contributor is one of a repository's own people, whether what ended while no
/// daemon ran is still to be read, the news a failed read or notice left untold, oldest first, and the PRs whose head
/// waits for its first workflow, by when that wait ends, and those pushed to, by when their head has a check if any.
struct Teller<G> {
    reads: WorkerReads<G>,
    github: Arc<G>,
    co: PathBuf,
    log: Logged,
    settles: Arc<dyn Settles>,
    records: Arc<dyn TaskSettles>,
    complete: Arc<dyn HearsComplete>,
    requests: Option<Requests<G>>,
    reports: Option<Watch<G>>,
    trunk: Trunk<G>,
    told: LruCache<Once, ()>,
    outside: LruCache<PullRequestRef, Timestamp>,
    insiders: LruCache<(Repo, u64), bool>,
    behind: bool,
    kept: VecDeque<Item>,
    fresh: BTreeMap<PullRequestRef, At>,
    unchecked: BTreeMap<PullRequestRef, At>,
}

impl<G: GitHub> Teller<G> {
    /// Runs `work` on the teller; a panic in it is logged and drops the news it held, and the worker goes on.
    fn guarded(&mut self, what: &'static str, work: impl FnOnce(&mut Self)) {
        if panic::catch_unwind(AssertUnwindSafe(|| Part::here().does(|| work(self))))
            .is_err()
        {
            tracing::error!(
                what,
                "co watch.github: telling panicked; what it held is dropped untold, the worker goes on"
            );
        }
    }

    /// Searches for the review requests and the watched issues no webhook said, where somebody is told of them.
    fn search(&mut self) {
        if let Some(requests) = &mut self.requests {
            requests.search(&mut self.log);
        }
        if let Some(reports) = &mut self.reports {
            reports.catch_up(&mut self.log);
        }
    }

    /// Reads the checks on each main branch watched since the last call.
    fn mains(&mut self) {
        for repo in self.trunk.begins() {
            self.heard(Item::Main(repo));
        }
    }

    /// How long the worker rests without news, until a red main branch is due to its team lead or a head's wait for its
    /// first workflow or check ends; none for no such.
    fn rests(&self) -> Option<Duration> {
        let settles = self.fresh.values().chain(self.unchecked.values()).min();
        let settles = settles.map(|at| Timestamp::from(*at));
        let next = self.trunk.next().into_iter().chain(settles).min()?;
        Some(
            Duration::try_from(next.duration_since(self.reads.clock.now()))
                .unwrap_or_default(),
        )
    }

    /// Reads the checks of each PR again whose head's wait for its first workflow or check ended: no event tells of that.
    fn waited(&mut self) {
        let now = self.reads.clock.now().into();
        let due: Vec<_> = self
            .fresh
            .extract_if(.., |_, settles| *settles <= now)
            .collect();
        let pushed: Vec<_> = self
            .unchecked
            .extract_if(.., |_, due| *due <= now)
            .collect();
        let due = due.into_iter().map(|(pr, _)| Item::Pr(pr, News::Ci));
        for news in due.chain(
            pushed
                .into_iter()
                .map(|(pr, _)| Item::Pr(pr, News::Unchecked)),
        ) {
            if self.follow(&news).is_err() {
                self.keep(news);
            }
        }
    }

    /// What the next daemon tells if this one ends now: the kept news, and the CI of each head that waits for its first
    /// workflow or check.
    fn untold(&self) -> VecDeque<Item> {
        let fresh = self.fresh.keys().map(|pr| Item::Pr(pr.clone(), News::Ci));
        let pushed = self
            .unchecked
            .keys()
            .map(|pr| Item::Pr(pr.clone(), News::Unchecked));
        self.kept
            .iter()
            .cloned()
            .chain(fresh)
            .chain(pushed)
            .collect()
    }

    /// Tells the kept news, oldest first, then `news`, an event having come: news that fails again is kept for the next
    /// event. The kept stop at the first that fails again, which goes last, since what failed it likely still fails. A
    /// start's search that failed runs again first. News from outside the repository has none of that read again.
    fn heard(&mut self, news: Item) {
        if let Item::Outside(pr, _, outside) = &news {
            let told = match self.insider(pr, outside) {
                Ok(true) => None,
                Ok(false) => Some(self.link(pr, outside)),
                Err(untold) => Some(Err(untold)),
            };
            if let Some(told) = told {
                if told.is_err() {
                    self.keep(news);
                }
                return;
            }
        }
        self.catch_up();
        self.search();
        self.kept.retain(|kept| !kept.same(&news));
        while let Some(kept) = self.kept.pop_front() {
            if self.follow(&kept).is_err() {
                self.kept.push_back(kept);
                break;
            }
        }
        if self.follow(&news).is_err() {
            self.keep(news);
        }
    }

    /// Keeps `news` for the next event, once.
    fn keep(&mut self, news: Item) {
        self.kept.retain(|kept| !kept.same(&news));
        if self.kept.len() >= KEPT
            && let Some(dropped) = self.kept.pop_front()
        {
            tracing::warn!(news = ?dropped, "co watch.github: kept news dropped untold, {KEPT} kept already");
        }
        self.kept.push_back(news);
    }

    /// Tells what `news` names, read again on GitHub. Untold when a read or a notice failed.
    fn follow(&mut self, news: &Item) -> Result<(), Untold> {
        match news {
            Item::Pr(pr, news) => self.tell(pr, *news),
            Item::Outside(pr, news, outside) => match self.insider(pr, outside)? {
                true => self.tell(pr, *news),
                false => self.link(pr, outside),
            },
            Item::Runs(repo, sha) => self.released(repo, sha),
            Item::Awaited(repo) => self.awaited(repo),
            Item::Main(repo) => {
                self.trunk
                    .moved(&mut self.log, repo, self.reads.clock.now())
            }
            Item::Issues(repo) => match &mut self.reports {
                Some(reports) => reports.moved(&mut self.log, repo),
                None => Ok(()),
            },
        }
    }

    /// Tells `news` of `pr` to the member an open task names for it, after reading it again on GitHub. A PR no open
    /// task links is read once where its state moved, for a review it requests of the owner, and costs no other GitHub
    /// call. Untold when a read or a notice failed.
    fn tell(&mut self, pr: &PullRequestRef, news: News) -> Result<(), Untold> {
        let url = pr.to_string();
        let linked = match self.linked(pr) {
            Ok(linked) => linked,
            Err(e) => {
                tracing::warn!(%url, error = %e, "co watch.github: who hears of it was not read");
                return Err(Untold);
            }
        };
        match news {
            News::Moved => self.moved(pr, linked.as_ref())?,
            News::Pushed => self.pushed_to(pr, linked.as_ref())?,
            News::Review => self.approved(pr)?,
            News::Unchecked => return self.unchecked(pr),
            News::Ready if linked.is_some() => self.made_ready(pr),
            News::Ready | News::Aside | News::Comment | News::Ci | News::Approve => {}
        }
        let Some(linked) = linked else {
            tracing::debug!(%url, "co watch.github: no open task links it");
            return match news {
                News::Moved | News::Pushed | News::Ready | News::Aside => {
                    self.requested(pr)
                }
                News::Review
                | News::Comment
                | News::Ci
                | News::Unchecked
                | News::Approve => Ok(()),
            };
        };
        let told = match news {
            News::Approve => return self.complete(pr, &linked),
            News::Ci => return self.ended(pr, &linked),
            News::Moved | News::Pushed | News::Ready | News::Aside | News::Unchecked => {
                Ok(Vec::new())
            }
            News::Review => self.reviewed(pr),
            News::Comment => self.commented(pr),
        };
        let told = match told {
            Ok(told) => told,
            Err(e) => {
                tracing::warn!(%url, error = %e, "co watch.github: GitHub was not read");
                return Err(Untold);
            }
        };
        let mut untold = Ok(());
        // The duty `coworkers` asks the lead for an answer to a coworker's words, and for nothing else that people write there.
        let is_coworkers = self.linking(pr).iter().any(|task| task.is_coworkers(pr));
        for told in &told {
            let left = match is_coworkers {
                true => told.beside_words(),
                false => Some(told.clone()),
            };
            let Some(told) = left else {
                continue;
            };
            let lead = is_coworkers.then(|| self.lead_of(pr)).flatten();
            let hears = lead.as_ref().unwrap_or(&linked);
            untold = self.say(hears, &url, &told).and(untold);
        }
        self.tell_reviewers(pr, &told).and(untold)
    }

    /// Tells that `pr`, which no open task links, asks the owner's review, where somebody is told of such requests.
    fn requested(&mut self, pr: &PullRequestRef) -> Result<(), Untold> {
        match &self.requests {
            Some(requests) => requests.tell(&mut self.log, slice::from_ref(pr)),
            None => Ok(()),
        }
    }

    /// The members who were fired or are off.
    fn gone(&self) -> Result<Absent, Untold> {
        self.reads
            .staff
            .read(|_, roster| roster.gone(&self.reads.settings.now().limits))
            .map_err(|e| {
                tracing::warn!(error = %e, "co watch.github: who was fired or is off was not read");
                Untold
            })
    }

    /// Logs what `told` tells of `url` to the member `linked` names, unless it was told.
    fn say(&mut self, linked: &Linked, url: &str, told: &Told) -> Result<(), Untold> {
        self.say_as(linked, url, told, told.wake())
    }

    /// The same, reaching its reader as `wake` says. Of comments those alone that were not told, in one notice where it holds
    /// them.
    fn say_as(
        &mut self,
        linked: &Linked,
        url: &str,
        told: &Told,
        wake: Wake,
    ) -> Result<(), Untold> {
        let on = told.on(url);
        let new;
        let told = match told {
            Told::Commented(notes) => {
                let lacks = self.log.lacks(&linked.to, &on, notes)?;
                if lacks.is_empty() {
                    return Ok(());
                }
                new = Told::Commented(lacks);
                &new
            }
            told => told,
        };
        let key = told.key(linked, url);
        if self.told.contains(&key) {
            return Ok(());
        }
        for text in told.texts(linked, url) {
            self.log.once_on(&linked.to, &on, &text, wake)?;
        }
        tracing::info!(%url, told = ?key.what, "co watch.github: told");
        self.told.put(key, ());
        Ok(())
    }

    /// Takes as moved each pull request that merged or closed while no webhook could say so, before this daemon started,
    /// with an ask or an item waiting on it or its open task holding it open: one read of GitHub for them all, none when
    /// there is none, and one more for each that did. Once: a read that fails is tried again at the next event.
    fn catch_up(&mut self) {
        if !mem::take(&mut self.behind) {
            return;
        }
        let open = self.reads.staff.read(|index, _| {
            let awaited = index.open().flat_map(Task::awaited_prs);
            awaited.cloned().collect::<Vec<PullRequestRef>>()
        });
        let open = open.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "co watch.github: the tasks were not read for their linked PRs");
            Vec::new()
        });
        let listed = self.settles.listed();
        let asked = self.settles.waited().into_iter();
        let prs: BTreeSet<PullRequestRef> =
            asked.chain(open).chain(listed.iter().cloned()).collect();
        if prs.is_empty() {
            return;
        }
        let read = match self
            .github
            .settlements(&Vec::from_iter(prs.iter().cloned()))
        {
            Ok(answers) => answers,
            Err(e) => {
                tracing::warn!(prs = prs.len(), error = %e, "co watch.github: the PRs waited on or linked were not read");
                self.behind = true;
                return;
            }
        };
        let (read, unread) = read.apart();
        for pr in prs.into_iter().filter(|pr| unread.why(pr).is_none()) {
            let settled = read.get(&pr);
            if settled.is_some_and(|settled| settled.state != PrState::Open) {
                self.heard(Item::Pr(pr, News::Moved));
            } else if listed.contains(&pr) && self.approved(&pr).is_err() {
                self.kept.push_back(Item::Pr(pr, News::Review));
            }
        }
        if !unread.is_empty() {
            tracing::warn!(%unread, "co watch.github: some PRs waited on or linked were not read");
            // Only now: each one heard above would begin this look anew. Hearing one again at the next changes nothing.
            self.behind = true;
        }
    }

    /// How GitHub reads `pr` to stand now; none where it names no such PR.
    fn settlement(&self, pr: &PullRequestRef) -> Result<Option<Settlement>, GitHubError> {
        Ok(self
            .github
            .settlements(slice::from_ref(pr))?
            .whole()?
            .into_values()
            .next())
    }

    /// The commits, reviews and threads of `pr`; none where GitHub names no such PR.
    fn activity(&self, pr: &PullRequestRef) -> Result<Option<Activity>, GitHubError> {
        Ok(self
            .github
            .activity(slice::from_ref(pr))?
            .whole()?
            .into_values()
            .next())
    }

    /// A read of the verdicts that count at a head.
    fn carry(&self) -> Carry<'_> {
        self.reads.carry.carry()
    }

    /// Each open task linking `pr`; none when the tasks do not read.
    fn linking(&self, pr: &PullRequestRef) -> Vec<Task> {
        self.holding(pr, |task| task.prs.contains_key(pr))
    }

    /// Each open task whose rows' change went into `pr`, which another task links; none when the tasks do not read.
    fn joining(&self, pr: &PullRequestRef) -> Vec<Task> {
        self.holding(pr, |task| task.joined_prs().any(|joined| joined == pr))
    }

    /// Each open task that holds `pr` as `how` says.
    fn holding(&self, pr: &PullRequestRef, how: impl Fn(&Task) -> bool) -> Vec<Task> {
        self.reads
            .staff
            .read(|index, _| index.open().filter(|task| how(task)).cloned().collect())
            .unwrap_or_else(|e| {
                tracing::warn!(url = %pr, error = %e, "co watch.github: the tasks holding it were not read");
                Vec::new()
            })
    }

    /// `note` without its words where they hold a credential.
    fn cleaned(&self, note: Note) -> Note {
        note.cleaned(|text| self.reads.settings.secret(text).is_some())
    }

    /// The open task linking `pr` and its lead; none where they do not read.
    fn lead_of(&self, pr: &PullRequestRef) -> Option<Linked> {
        let lead = self.reads.present(|index, present| {
            let (task, _) = Linked::find(index.open(), pr)?;
            Linked::lead(task, present)
        });
        lead.unwrap_or_else(|error| {
            tracing::warn!(%pr, %error, "co watch.github: the lead of its task was not read");
            None
        })
    }

    /// The open task linking `pr` and who hears of it.
    fn linked(&self, pr: &PullRequestRef) -> Result<Option<Linked>, Refusal> {
        self.reads.present(|index, present| {
            let (task, by) = Linked::find(index.open(), pr)?;
            Linked::of(task, by, present)
        })
    }
}
