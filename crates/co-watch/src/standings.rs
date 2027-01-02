//! What GitHub last told of the open tasks' requests and of those the owner's list is about: how the checks stand at
//! each head, the merge state and whose merge it is, and which earlier verdicts count. One thread of the daemon reads
//! it, after an event of GitHub and after a change of the store, so a command answers from memory and waits for no
//! network. It tells and decides nothing: the gate of a merge reads GitHub itself.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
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
        atomic::{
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
    ChangeName,
    Config,
    PrState,
    PullRequestRef,
    Repo,
    Ruling,
    Sha,
    Whole as _,
    daemon::{
        CountsMemory,
        MemoryKind,
        MemoryTable,
    },
};
use co_github::{
    Activity,
    Answers,
    ByPr,
    Carried,
    Ci,
    FileDiff,
    GitHub,
    GitHubError,
    KeptCarry,
    MergeStatus,
    Part as Worker,
    Recorder,
    Unread,
};
use co_ledger::Projects;
use co_messages::{
    messages::{
        mailroom::Mailroom,
        record::Awaited,
        room::{
            Part,
            Room,
        },
    },
    msg::requests::Stood,
};
use co_store::{
    board::TellsCarried,
    settings::{
        Settings,
        SettingsSet,
    },
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Ahead as _,
        Carries,
        ChangedPaths,
        Facts,
        FilesAt,
        Judge,
        KeptFiles,
        Listing,
        MergeState,
        Merger,
        Needed,
        Needs,
        NoReviews,
        OwnChecks,
        Said,
        Task,
        Tasks as _,
    },
};
use jiff::Timestamp;

use crate::{
    callersindex::{
        ReviewBase,
        UnderReview,
    },
    event::{
        GitHubEvent,
        PrChange,
    },
    hook::Kind,
    prs::{
        Hears,
        HearsSettings,
    },
};

mod listed;
pub mod reads;
mod why;

use listed::Listed;
use why::{
    Why,
    Whys,
};

/// How long what GitHub told stands without an event where not each change is announced: a sample that repairs a notice it
/// did not deliver. Where each is, [`KeptCarry::follows`] tells how long.
pub(crate) const PERIOD: Duration = Duration::from_secs(5 * 60);
/// How soon GitHub is asked again for a merge state it was working out, whose end it does not announce, and after a read
/// that failed.
pub(crate) const SOON: Duration = Duration::from_secs(15);
/// The shortest time from the start of one look to the next, so that a burst of events is read once.
const REST: Duration = Duration::from_secs(2);

/// How long no event comes before a look begins that events call for: GitHub tells of one push or merge by several, and one
/// question answers them all.
const STILL: Duration = Duration::from_secs(3);

/// The longest that a look waits for that.
const GATHERS: Duration = Duration::from_secs(10);

/// What GitHub last told of the open requests.
#[derive(Clone, Debug, Default)]
pub struct Told {
    /// When the last look began of which every read came through, else the first; none before one.
    at: Option<Timestamp>,
    requests: BTreeMap<PullRequestRef, Standing>,
    carried: Carried,
    /// When a read of the last looks failed; none once every read came through.
    failed: Option<Timestamp>,
    /// Why GitHub did not tell all since a look that it told everything, but for a limit that is used up.
    fault: Option<String>,
    /// The events that no look answered whole.
    owed: MovedRepos,
    /// The requests the last look was not told all of, each with when the last look began that was.
    behind: ByPr<Option<Timestamp>>,
    /// Every task as the last look found it.
    tasks: Vec<Arc<Task>>,
    /// What the last looks read of each open one, by its id.
    folds: BTreeMap<String, Fold>,
    /// What GitHub lists of each repository, for the requests that no task links.
    listed: Listed,
    /// Whether files were listed since the last look, by which a request may need other reviews.
    relisted: bool,
}

/// What was read of an open task. It stands until the task, a request of it, the branch of its merge or the reviews that one
/// needs move.
#[derive(Clone, Debug)]
struct Fold {
    read: Timestamp,
    /// The reviews that each open request of it needed.
    needed: ByPr<Needed>,
    at_merge: Vec<AtMerge>,
}

/// A request at its merge turn: the head its reviews are in at, and what they said.
#[derive(Clone, Debug)]
struct AtMerge {
    pr: PullRequestRef,
    head: Option<Sha>,
    said: Said,
}

/// What GitHub's events named since a look.
#[derive(Clone, Debug, Default)]
pub struct MovedRepos {
    /// Those where the merge state of a request may have moved that the event does not name: another one opened, closed
    /// or merged, or the event names none.
    any: BTreeSet<Repo>,
    /// The requests an event named.
    named: BTreeSet<PullRequestRef>,
    /// The commits an event named.
    heads: BTreeSet<(Repo, Sha)>,
    /// The branches that were pushed to.
    pushed: BTreeSet<(Repo, String)>,
    /// The requests that an event of their own moved, on which hangs which earlier verdicts count.
    changed: BTreeSet<PullRequestRef>,
    /// The requests somebody may have written on or pushed to.
    spoken: BTreeSet<PullRequestRef>,
}

impl MovedRepos {
    /// Takes in `event`.
    pub fn hear(&mut self, event: &GitHubEvent) {
        let request = event.request();
        let head = event.head.clone().map(|head| (event.repo.clone(), head));
        let stacks = event.kind == Kind::PullRequest
            && matches!(event.change, None | Some(PrChange::State));
        if stacks || event.kind != Kind::Push && request.is_none() && head.is_none() {
            self.any.insert(event.repo.clone());
        }
        self.pushed.extend(
            event
                .branch
                .clone()
                .map(|branch| (event.repo.clone(), branch)),
        );
        self.named.extend(request.clone());
        self.heads.extend(head);
        if event.kind == Kind::PullRequest {
            self.changed.extend(request.clone());
        }
        if !matches!(
            event.kind,
            Kind::CheckRun | Kind::CheckSuite | Kind::WorkflowRun
        ) {
            self.spoken.extend(request);
        }
    }

    /// Takes in that something was done beside `pr` at the head it is known at, as a label or another text: nothing told of it
    /// says so, but whoever keeps its checks may have missed an event before this one.
    fn hear_aside(&mut self, pr: PullRequestRef) {
        self.named.insert(pr);
    }

    /// Has `pr` read once more, whatever GitHub told of it.
    fn ask(&mut self, pr: &PullRequestRef) {
        self.named.insert(pr.clone());
        self.spoken.insert(pr.clone());
    }

    /// What may have moved the checks or head of `pr`, whose last checks are `ci`; none where no event did.
    fn checks_moved(&self, pr: &PullRequestRef, ci: &Ci) -> Option<Why> {
        let pushed = || self.pushed.contains(&(pr.repo.clone(), ci.branch.clone()));
        self.moves(pr, Some(ci))
            .or_else(|| pushed().then_some(Why::Branch))
    }

    /// What may have moved `pr`, whose checks are `ci`; none where no event did.
    fn moves(&self, pr: &PullRequestRef, ci: Option<&Ci>) -> Option<Why> {
        let at = |ci: &Ci| self.heads.contains(&(pr.repo.clone(), ci.head.clone()));
        let checked = self.named.contains(pr) || ci.is_some_and(at);
        self.moves_by(pr, ci, checked)
    }

    /// The same, where `checked` says whether a check of it did.
    fn moves_by(
        &self,
        pr: &PullRequestRef,
        ci: Option<&Ci>,
        checked: bool,
    ) -> Option<Why> {
        self.shifts(pr, ci)
            .or_else(|| self.speaks(pr))
            .or_else(|| checked.then_some(Why::Check))
            .or_else(|| self.any.contains(&pr.repo).then_some(Why::Others))
    }

    /// What tells that `pr`, whose checks are `ci`, or the branch it merges into moved: any of its repository while `ci`
    /// is untold.
    fn shifts(&self, pr: &PullRequestRef, ci: Option<&Ci>) -> Option<Why> {
        let under = |(repo, branch): &(Repo, String)| {
            *repo == pr.repo && ci.is_none_or(|ci| ci.base == *branch)
        };
        if self.changed.contains(pr) {
            Some(Why::Own)
        } else {
            self.pushed.iter().any(under).then_some(Why::Base)
        }
    }

    /// Whether somebody may have written on `pr` or pushed to it.
    fn speaks(&self, pr: &PullRequestRef) -> Option<Why> {
        let why = if self.changed.contains(pr) {
            Why::Own
        } else {
            Why::Spoken
        };
        self.spoken.contains(pr).then_some(why)
    }

    /// What it names of the requests in `unread` and of their repositories.
    fn about(self, unread: &Unread) -> MovedRepos {
        let repos: BTreeSet<&Repo> = unread.prs().map(|pr| &pr.repo).collect();
        let named = |prs: BTreeSet<PullRequestRef>| {
            prs.into_iter()
                .filter(|pr| unread.why(pr).is_some())
                .collect()
        };
        MovedRepos {
            any: self
                .any
                .into_iter()
                .filter(|repo| repos.contains(repo))
                .collect(),
            named: named(self.named),
            heads: self
                .heads
                .into_iter()
                .filter(|(repo, _)| repos.contains(repo))
                .collect(),
            pushed: self
                .pushed
                .into_iter()
                .filter(|(repo, _)| repos.contains(repo))
                .collect(),
            changed: named(self.changed),
            spoken: named(self.spoken),
        }
    }

    fn add(&mut self, others: &MovedRepos) {
        self.any.extend(others.any.iter().cloned());
        self.named.extend(others.named.iter().cloned());
        self.heads.extend(others.heads.iter().cloned());
        self.pushed.extend(others.pushed.iter().cloned());
        self.changed.extend(others.changed.iter().cloned());
        self.spoken.extend(others.spoken.iter().cloned());
    }
}

/// How one open request stands; what GitHub never told of it is none.
#[derive(Clone, Debug, Default)]
pub struct Standing {
    /// The checks at its head.
    pub ci: Option<Ci>,
    /// When [`Standing::ci`] was read.
    ci_read: Option<Timestamp>,
    /// Its merge, once its reviews are in.
    pub merge: Option<Merge>,
    state: Option<Kept<MergeState>>,
    activity: Option<Kept<Arc<Activity>>>,
    listed: Option<Arc<FilesAt>>,
    /// Since when it stands as it does.
    since: Option<Timestamp>,
    /// Whether a button or an open press is about it.
    named: bool,
    /// The head at which GitHub last did not list its files, and when.
    refused: Option<(Sha, Timestamp)>,
}

/// What GitHub told, and when.
#[derive(Clone, Debug)]
struct Kept<T> {
    told: T,
    /// When it was known to be so: when GitHub was asked, or at a later look, before which each change would have come
    /// here as an event.
    read: Timestamp,
    /// When GitHub was asked.
    asked: Timestamp,
    /// Whether an event had just moved it then: the answer may be older than the event.
    lagging: bool,
}

impl<T> Kept<T> {
    /// Why it is asked for once it is old, by what `heard` tells of it.
    fn aged(&self, heard: Heard) -> Why {
        match heard {
            Heard::Moved(why) => why,
            _ if self.lagging => Why::Late,
            Heard::Nothing => Why::Untold,
            Heard::Same => Why::Lost,
        }
    }
}

impl<T> Kept<T> {
    /// What GitHub `told`, asked `at` that moment.
    fn asked(told: T, at: Timestamp) -> Kept<T> {
        Kept {
            told,
            read: at,
            asked: at,
            lagging: false,
        }
    }

    /// Whether it is younger than `long` at `now`.
    fn within(&self, long: Duration, now: Timestamp) -> bool {
        now.duration_since(self.read).unsigned_abs() < long
    }
}

/// What the events since the last look tell of an answer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Heard {
    /// One may have moved it, or something else tells that it did.
    Moved(Why),
    /// None did, and it may change without one.
    Nothing,
    /// None did, and it stands where the repository's events come here.
    Same,
}

impl Kept<MergeState> {
    /// Whether GitHub was still working out if it merges.
    fn working(&self) -> bool {
        self.told.state == PrState::Open && self.told.status == MergeStatus::Unknown
    }
}

impl ChangedPaths for Standing {
    /// Its own, whatever the request: nothing else is kept here.
    fn paths(&self, _: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError> {
        Ok(self.files())
    }
}

impl Standing {
    /// Whether it merges, and its last push with what was written on it, as GitHub last told them; none where one of the
    /// two is untold.
    pub fn told(&self) -> Option<(&MergeState, &Activity)> {
        Some((&self.state.as_ref()?.told, &self.activity.as_ref()?.told))
    }

    /// Whether it merges, as GitHub last told it.
    pub(crate) fn merges(&self) -> Option<&MergeState> {
        self.state.as_ref().map(|kept| &kept.told)
    }

    /// Whether it is open, or that is not told yet.
    pub fn open(&self) -> bool {
        self.told()
            .is_none_or(|(state, _)| state.state == PrState::Open)
    }

    /// When the older of what [`Standing::told`] and [`Standing::ci`] give was read.
    pub fn read(&self) -> Option<Timestamp> {
        let reads = [
            self.ci_read,
            self.state.as_ref().map(|kept| kept.read),
            self.activity.as_ref().map(|kept| kept.read),
        ];
        reads.into_iter().flatten().min()
    }

    /// The checks with when they were read.
    fn kept_ci(&self) -> Option<Kept<Ci>> {
        Some(Kept::asked(self.ci.clone()?, self.ci_read?))
    }

    /// Its head, as its checks were last read; none where they are not read yet.
    pub fn head(&self) -> Option<&Sha> {
        self.ci.as_ref().map(|ci| &ci.head)
    }

    /// The path of each file it changes at its head, and the old path of each it renames; none where they are not read
    /// yet, or GitHub did not tell all.
    pub fn files(&self) -> Option<Vec<String>> {
        let (ci, listed) = (self.ci.as_ref()?, self.listed.as_ref()?);
        let paths = listed.paths().filter(|_| listed.head() == Some(&ci.head));
        paths.map(<[String]>::to_vec)
    }

    /// Since when it stands as it does, and when the older part of it was read; none where a part is untold.
    pub fn stood(&self) -> Option<Stood> {
        self.told()?;
        self.ci.as_ref()?;
        Some(Stood {
            since: self.since?,
            read: self.read()?,
        })
    }

    /// The files it changes at its head; none where they are not read, and none within where GitHub may not have told
    /// all.
    pub fn whole_files(&self) -> Option<Option<&[FileDiff]>> {
        let (ci, listed) = (self.ci.as_ref()?, self.listed.as_ref()?);
        (listed.head() == Some(&ci.head)).then(|| listed.files())
    }

    /// Whether its files are to be listed soon, as seen at `now`.
    pub fn lists_soon(&self, now: Timestamp) -> bool {
        self.whole_files().is_none() && self.listable(now).is_some()
    }

    /// Whether GitHub told the same of it as `last`, but for when.
    fn same_as(&self, last: &Standing) -> bool {
        let state = |one: &Standing| one.state.as_ref().map(|kept| kept.told.clone());
        let activity =
            |one: &Standing| one.activity.as_ref().map(|kept| Arc::clone(&kept.told));
        self.ci == last.ci
            && state(self) == state(last)
            && activity(self) == activity(last)
    }

    /// The head its files are to be listed at; none for a draft that no button is about, or where GitHub refused them
    /// there within [`PERIOD`] before `now`.
    fn listable(&self, now: Timestamp) -> Option<&Sha> {
        let ci = self.ci.as_ref().filter(|ci| self.named || !ci.draft)?;
        let refused = |(head, at): &(Sha, Timestamp)| {
            *head == ci.head && now.duration_since(*at).unsigned_abs() < PERIOD
        };
        (!self.refused.as_ref().is_some_and(refused)).then_some(&ci.head)
    }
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
}

/// The checks at the head of each request asked about, or why GitHub did not tell them.
pub type ReadChecks = Result<Answers<Ci>, GitHubError>;

/// Reads them from any thread.
pub type Reader = dyn Fn(&[PullRequestRef]) -> ReadChecks + Send + Sync;

/// What a look reads.
pub struct Outside<'r> {
    /// The company's store.
    pub store: &'r ReadStore,
    /// Who merges each repo's requests, and which reviews each needs.
    pub config: &'r Config,
    /// GitHub.
    pub github: &'r dyn GitHub,
    /// The files read of it before.
    pub files: &'r KeptFiles,
    /// The checks at each request's head.
    pub checks: &'r dyn Fn(&[PullRequestRef]) -> ReadChecks,
    /// Whether an answer about a repository that was asked for this long ago stands until an event moves it.
    pub follows: &'r dyn Fn(&Repo, Duration) -> bool,
    /// The requests to read beside those of the open tasks.
    pub named: BTreeSet<PullRequestRef>,
    /// The moment.
    pub now: Timestamp,
}

/// What was told of the open requests, read by the settings: whose turn each is.
#[derive(Clone, Copy, Debug)]
pub struct ToldBy<'t> {
    told: &'t Told,
    config: &'t Config,
}

impl<'t> ToldBy<'t> {
    /// What was told, whatever the settings.
    pub fn told(self) -> &'t Told {
        self.told
    }
}

impl AsRef<Carried> for ToldBy<'_> {
    fn as_ref(&self) -> &Carried {
        &self.told.carried
    }
}

impl Needs for ToldBy<'_> {
    fn facts<'f>(
        &'f self,
        _: &Task,
        change: &ChangeName,
        sha: &Sha,
    ) -> Option<Facts<'f>> {
        self.told.facts(self.config, change, sha)
    }
}

/// The same for who keeps it: what was told, and the settings that counted then.
#[derive(Clone, Debug)]
pub struct TurnsNow {
    /// What was told.
    pub told: Arc<Told>,
    /// The settings.
    pub set: Arc<SettingsSet>,
}

impl AsRef<Carried> for TurnsNow {
    fn as_ref(&self) -> &Carried {
        &self.told.carried
    }
}

impl Needs for TurnsNow {
    fn facts<'f>(
        &'f self,
        _: &Task,
        change: &ChangeName,
        sha: &Sha,
    ) -> Option<Facts<'f>> {
        self.told.facts(&self.set.config, change, sha)
    }
}

impl Told {
    /// How old this is: when the last look began of which every read came through, else the first; none before one. What
    /// GitHub told less of is older, as [`Told::fresh`] has it.
    pub fn at(&self) -> Option<Timestamp> {
        self.at
    }

    /// How `pr` stands; none for one that neither an open task links nor a button or an open press is about, or not
    /// yet.
    pub fn of(&self, pr: &PullRequestRef) -> Option<&Standing> {
        self.requests.get(pr)
    }

    /// How `pr` stands, and since when that was told; none where it was not, or is five minutes old at `now`.
    pub fn fresh(
        &self,
        pr: &PullRequestRef,
        now: Timestamp,
    ) -> Option<(&Standing, Timestamp)> {
        let standing = self.of(pr)?;
        let since = self.looked_at(pr)?.min(standing.read()?);
        (now.duration_since(since).unsigned_abs() < PERIOD).then_some((standing, since))
    }

    /// When it was read whether `pr` merges, and when its checks were; neither where [`Told::fresh`] has it at `now`.
    pub fn old_reads(
        &self,
        pr: &PullRequestRef,
        now: Timestamp,
    ) -> (Option<Timestamp>, Option<Timestamp>) {
        match (self.of(pr), self.fresh(pr, now)) {
            (Some(standing), None) => {
                let merge = standing.state.as_ref().map(|kept| kept.read);
                (merge, standing.ci_read)
            }
            (None, _) | (Some(_), Some(_)) => (None, None),
        }
    }

    /// How `pr` stands for whoever acts on it now, as [`Told::fresh`] has it; none where a commit status is among its checks,
    /// which may have changed since.
    pub fn answers(
        &self,
        pr: &PullRequestRef,
        now: Timestamp,
    ) -> Option<(&Standing, Timestamp)> {
        let sure =
            |standing: &Standing| !standing.ci.as_ref().is_some_and(Ci::has_status);
        self.fresh(pr, now).filter(|(standing, _)| sure(standing))
    }

    /// How old what it tells of the request is that was not read whole the longest; none where each was in the last look.
    pub(crate) fn oldest(&self) -> Option<Timestamp> {
        self.behind.values().flatten().min().copied()
    }

    /// Whether it tells of a request of which no look has read all yet.
    pub(crate) fn lacks_some(&self) -> bool {
        self.behind.values().any(Option::is_none)
    }

    /// When the last look began that read all of `pr`, else the first; none before one.
    fn looked_at(&self, pr: &PullRequestRef) -> Option<Timestamp> {
        self.behind.get(pr).copied().unwrap_or(self.at)
    }

    /// Whether a look at GitHub ended, one that found no request too.
    pub(crate) fn is_read(&self) -> bool {
        self.at.is_some()
    }

    /// Each repository of which it knows a request; none before GitHub listed those that no task links.
    pub(crate) fn repositories(&self) -> BTreeSet<Repo> {
        if !self.listed.is_known() {
            return BTreeSet::new();
        }
        let linked = self.requests.keys().map(|pr| &pr.repo);
        let listed = self.listed.all().map(|(repo, _)| repo);
        linked.chain(listed).cloned().collect()
    }

    /// Each open request of `repo`, linked by a task or not; none while one of the linked is not read yet, or before GitHub
    /// listed the others. One from a fork is never ours, whoever opened it: its owner may push to it. Neither is one that no
    /// task links.
    pub(crate) fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        if self.at.is_none() || !self.listed.is_known() {
            return None;
        }
        let requests = self
            .requests
            .iter()
            .filter(|(pr, one)| pr.repo == *repo && one.open());
        let read: Option<Vec<_>> = requests
            .map(|(pr, one)| Some((pr, one.ci.as_ref()?, one.activity.as_ref())))
            .collect();
        let told = read?.into_iter().map(|(pr, ci, activity)| {
            let ours = !ci.cross && ci.opener.opened_by_us();
            UnderReview {
                name: pr.clone().into(),
                head: ci.head.clone(),
                base: ReviewBase::Branch(ci.base.clone()),
                ours,
                branch: ours.then(|| ci.branch.clone()),
                below: (ours && ci.into_default).then(|| ci.branch.clone()),
                draft: ci.draft,
                pushed: activity
                    .and_then(|kept| kept.told.pushed)
                    .map(Timestamp::from),
            }
        });
        let listed = self.listed.of(repo).iter();
        let unlinked = listed.filter(|one| {
            let pr = one.name.pull_request();
            pr.is_none_or(|pr| !self.requests.contains_key(pr))
        });
        Some(told.chain(unlinked.cloned()).collect())
    }

    /// The head of each open request that an open task links, a draft's too.
    pub fn linked_heads(&self) -> BTreeMap<PullRequestRef, Sha> {
        let open = self
            .requests
            .iter()
            .filter(|(pr, one)| one.open() && self.links(pr));
        let mut heads: BTreeMap<PullRequestRef, Sha> = open
            .filter_map(|(pr, one)| Some((pr.clone(), one.ci.as_ref()?.head.clone())))
            .collect();
        // Before the first look none is known, and a few of them would read as all.
        if !heads.is_empty() {
            let tasks = self.tasks.iter().filter(|task| task.open());
            heads.extend(tasks.flat_map(|task| {
                let owed = task.prs_to_review();
                owed.filter_map(|pr| Some((pr.clone(), task.goes_on(pr)?.clone())))
            }));
        }
        heads
    }

    /// Whether an open task links `pr`, so that [`Told::carried`] tells of its verdicts.
    pub fn links(&self, pr: &PullRequestRef) -> bool {
        self.tasks
            .iter()
            .any(|task| task.open() && task.prs.contains_key(pr))
    }

    /// What is known of `change` where its files were listed at `sha`, by the settings `config`.
    fn facts<'f>(
        &'f self,
        config: &'f Config,
        change: &ChangeName,
        sha: &Sha,
    ) -> Option<Facts<'f>> {
        let (pr, standing) = self.requests.get_key_value(change.pull_request()?)?;
        let listed = standing.listed.as_ref()?;
        if listed.head() != Some(sha) {
            return None;
        }
        let tasks = self.tasks.iter().map(|task| &**task);
        let links = tasks.filter(|task| task.prs.contains_key(pr));
        Some(Facts {
            config,
            repo: &pr.repo,
            paths: listed.paths(),
            own: OwnChecks::<()>::allowed(&config.approvals.merge, pr, links),
            is_merged: false,
        })
    }

    /// Whose turn the open requests are, where the settings are `config`.
    pub fn by<'t>(&'t self, config: &'t Config) -> ToldBy<'t> {
        ToldBy { told: self, config }
    }

    /// Which earlier verdicts count.
    pub fn carried(&self) -> &Carried {
        &self.carried
    }

    /// The request beside which `event` did something, where it is known as the event names it: by its own checks, and by the
    /// list of its repository only where none are told, as that may be newer than they are.
    fn aside(&self, event: &GitHubEvent) -> Option<PullRequestRef> {
        let pr = event.request()?;
        let is_known = match self.of(&pr).and_then(|standing| standing.ci.as_ref()) {
            Some(ci) => event.finds_as(&ci.head, &ci.base, ci.draft),
            None => self.listed.has(&pr, event),
        };
        (event.change == Some(PrChange::Aside) && is_known).then_some(pr)
    }

    /// Whether `event` starts checks anew at a head where they had ended.
    fn restarted_by(&self, event: &GitHubEvent) -> bool {
        let checks = self
            .requests
            .iter()
            .filter_map(|(pr, one)| Some((pr, one.ci.as_ref()?)));
        let mut named = checks.filter(|(pr, ci)| {
            pr.repo == event.repo && Some(&ci.head) == event.head.as_ref()
        });
        named.any(|(_, ci)| ci.ended())
    }

    /// How long until a look is due that no event calls for.
    pub fn rest(&self) -> Duration {
        let mut states = self
            .requests
            .values()
            .filter_map(|standing| standing.state.as_ref());
        let working = states.any(Kept::working);
        let untold = self.carried.untold().next().is_some();
        if self.at.is_none()
            || self.failed.is_some()
            || !self.behind.is_empty()
            || working
            || untold
            || self.relisted
        {
            SOON
        } else {
            let oldest = self.requests.values().filter_map(Standing::read).min();
            let age = self
                .at
                .zip(oldest)
                .map(|(at, read)| at.duration_since(read).unsigned_abs());
            PERIOD.saturating_sub(age.unwrap_or_default())
        }
    }

    /// The open requests of the open tasks in `listing`.
    fn open(listing: &Listing) -> BTreeSet<PullRequestRef> {
        let open = listing.iter().filter(|task| task.open());
        open.flat_map(Task::unsettled_prs).cloned().collect()
    }

    /// Logs each request that GitHub did not tell of now and had told of in `before`, the look before, where there was
    /// one; and once that it told of all, where it had not before.
    fn say_untold(&self, before: Option<&Told>) {
        let untold =
            |told: &Told| told.carried.untold().cloned().collect::<BTreeSet<_>>();
        let (now, last) = (untold(self), before.map(untold));
        for pr in now
            .iter()
            .filter(|pr| !last.as_ref().is_some_and(|last| last.contains(pr)))
        {
            tracing::warn!(%pr, "co_watch::standings: GitHub did not tell which earlier verdicts count");
        }
        if now.is_empty() && last.is_none_or(|last| !last.is_empty()) {
            tracing::info!(
                requests = self.requests.len(),
                "co_watch::standings: GitHub told of each open request"
            );
        }
    }

    /// How the open requests stand now, by `outside` and `carry`. What `last` told stands where neither its task nor its
    /// repository, by `moved`, moved since; what a failed read did not tell stays as `last` has it, with its time.
    pub fn read<C: Carries + ?Sized>(
        outside: &Outside<'_>,
        carry: &mut C,
        last: &Told,
        moved: &MovedRepos,
    ) -> Result<Told, StoreError> {
        let now = outside.now;
        let heard = moved;
        let mut moved = moved.clone();
        moved.add(&last.owed);
        let mut look = Look {
            outside,
            last,
            moved: &moved,
            heard,
            paused: last
                .failed
                .is_some_and(|at| now.duration_since(at).unsigned_abs() < SOON),
            whole: true,
            fault: None,
            unread: Unread::default(),
        };
        let listing = outside.store.tasks()?;
        let mut refs = Told::open(&listing);
        refs.extend(outside.named.iter().cloned());
        let mut listed = last.listed.clone();
        listed.moves(heard, &refs, last.requests.keys());
        let mut kept_checks = look.checks(&refs, &listing);
        let checks: ByPr<Ci> = kept_checks
            .iter()
            .map(|(pr, kept)| (pr.clone(), kept.told.clone()))
            .collect();
        let (mut activities, beside) = look.activities(&refs, carry);
        let (folds, carried) = look.folds(&listing, &refs, &checks, carry);
        let at_merge = || folds.values().flat_map(|fold| &fold.at_merge);
        let mut states = look.states(&refs, &checks, at_merge(), beside);
        let mut merges = look.merges(at_merge(), &checks, &states);
        let (whole, paused, unread) = (look.whole, look.paused, look.unread);
        let all = whole && unread.is_empty();
        let fault = look.fault.or_else(|| last.fault.clone().filter(|_| !all));
        let behind = |pr: &PullRequestRef| {
            (pr.clone(), last.of(pr).and_then(|_| last.looked_at(pr)))
        };
        let standing = |pr: PullRequestRef| {
            let before = last.of(&pr);
            let ci = kept_checks.remove(&pr);
            let mut standing = Standing {
                ci_read: ci.as_ref().map(|kept| kept.read),
                ci: ci.map(|kept| kept.told),
                merge: merges.remove(&pr),
                state: states.remove(&pr),
                activity: activities.remove(&pr),
                listed: before.and_then(|standing| standing.listed.clone()),
                refused: before.and_then(|standing| standing.refused.clone()),
                since: Some(now),
                named: outside.named.contains(&pr),
            };
            if let Some(same) = before.filter(|before| standing.same_as(before)) {
                standing.since = same.since;
            }
            (pr, standing)
        };
        Ok(Told {
            at: last.at.filter(|_| !whole).or(Some(now)),
            requests: refs.into_iter().map(standing).collect(),
            carried,
            failed: if paused { last.failed } else { Some(now) }.filter(|_| !whole),
            fault,
            owed: if whole { moved.about(&unread) } else { moved },
            behind: unread.prs().map(behind).collect(),
            tasks: listing.tasks,
            folds,
            listed,
            relisted: false,
        })
    }
}

/// One look at GitHub.
struct Look<'l> {
    outside: &'l Outside<'l>,
    last: &'l Told,
    /// What the events since the last look named, and those that it owes.
    moved: &'l MovedRepos,
    /// The events since the last look alone.
    heard: &'l MovedRepos,
    /// Whether a read failed so lately that GitHub is asked for nothing.
    paused: bool,
    /// Whether every read so far came through.
    whole: bool,
    /// The first error of a read, but for a limit that is used up.
    fault: Option<String>,
    /// The requests that a read which came through did not tell of.
    unread: Unread,
}

impl<'l> Look<'l> {
    /// What tells `why` something moved: an event since the last look, else one that it owes.
    fn moved(
        (heard, moved): (&MovedRepos, &MovedRepos),
        why: impl Fn(&MovedRepos) -> Option<Why>,
    ) -> Option<Why> {
        why(heard).or_else(|| why(moved).map(|_| Why::Owed))
    }

    /// The events since the last look, and those with what it owes.
    fn events(&self) -> (&'l MovedRepos, &'l MovedRepos) {
        (self.heard, self.moved)
    }

    /// What GitHub answers `read`; none where it fails, or is not asked.
    fn ask<T>(&mut self, read: impl FnOnce() -> Result<T, GitHubError>) -> Option<T> {
        if self.paused {
            self.whole = false;
            return None;
        }
        let answer = read();
        if let Err(error) = &answer {
            tracing::warn!(%error, "co_watch::standings::Look::ask: GitHub did not tell how the requests stand");
            self.whole = false;
            self.fails(Some(error));
        }
        answer.ok()
    }

    /// Keeps `error`, where there is one and no read failed before.
    fn fails(&mut self, error: Option<&GitHubError>) {
        if self.fault.is_none() {
            self.fault = error.map(ToString::to_string);
        }
    }

    /// What GitHub answers `read` about `asked`, and those it did not read, all of them where a limit is used up; none
    /// where it fails, or is not asked.
    fn ask_many<T>(
        &mut self,
        asked: &[PullRequestRef],
        read: impl FnOnce(&[PullRequestRef]) -> Result<Answers<T>, GitHubError>,
    ) -> Option<(ByPr<T>, Unread)> {
        let (told, unread) = self
            .ask(|| Answers::past_limit(read(asked), asked))?
            .apart();
        if !unread.is_empty() {
            tracing::warn!(%unread, "co_watch::standings::Look::ask_many: GitHub did not tell how all requests stand");
            self.fails(unread.fault());
            self.unread.extend(unread.clone());
        }
        Some((told, unread))
    }

    /// The checks at the head of each of `prs`.
    fn checks(
        &mut self,
        prs: &BTreeSet<PullRequestRef>,
        listing: &Listing,
    ) -> ByPr<Kept<Ci>> {
        let (outside, events) = (self.outside, self.events());
        let known: HashSet<*const Task> =
            self.last.tasks.iter().map(Arc::as_ptr).collect();
        let mut reviewed_at: BTreeMap<&PullRequestRef, &Sha> = BTreeMap::new();
        for task in listing
            .tasks
            .iter()
            .filter(|task| !known.contains(&Arc::as_ptr(task)))
        {
            for pr in task.unsettled_prs() {
                let thread = task.thread(&pr.into());
                if let Some(sha) = thread
                    .iter()
                    .rev()
                    .find_map(|entry| entry.verdict()?.sha.as_ref())
                {
                    reviewed_at.insert(pr, sha);
                }
            }
        }
        self.renewed(
            prs,
            Standing::kept_ci,
            |pr, kept| {
                let moved = kept.and_then(|kept| {
                    let reviewed = reviewed_at.get(pr);
                    Look::moved(events, |moved| moved.checks_moved(pr, &kept.told)).or(
                        reviewed
                            .is_some_and(|sha| **sha != kept.told.head)
                            .then_some(Why::Reviewed),
                    )
                });
                // Whoever reads them keeps them for as long as they stand.
                moved.map_or(Heard::Nothing, Heard::Moved)
            },
            |due| (outside.checks)(due),
        )
    }

    /// What `carry` tells of each open task, and all it answered on `refs`, their requests: the tasks that moved are read anew, the others stand.
    fn folds<C: Carries + ?Sized>(
        &self,
        listing: &Listing,
        refs: &BTreeSet<PullRequestRef>,
        checks: &ByPr<Ci>,
        carry: &mut C,
    ) -> (BTreeMap<String, Fold>, Carried) {
        let known: HashSet<*const Task> =
            self.last.tasks.iter().map(Arc::as_ptr).collect();
        let written = listing
            .tasks
            .iter()
            .filter(|task| !known.contains(&Arc::as_ptr(task)));
        // Each task that links a request has a say in its merge.
        let mut stale: BTreeSet<&PullRequestRef> =
            written.flat_map(|task| task.linked_prs()).collect();
        stale.extend(self.last.carried.untold());
        let (mut folds, mut due) = (BTreeMap::new(), Vec::new());
        let mut whys = Whys::default();
        for task in listing.iter().filter(|task| task.open()) {
            let fold = self.last.folds.get(&task.id);
            let why = fold.map_or(Some(Why::Unread), |fold| {
                self.moves(task, fold, &stale, checks)
            });
            match (fold, why) {
                (Some(fold), None) => {
                    folds.insert(task.id.clone(), fold.clone());
                }
                (_, why) => {
                    whys.extend(why);
                    due.push(task);
                }
            }
        }
        let asked: BTreeSet<&PullRequestRef> =
            due.iter().flat_map(|task| task.unsettled_prs()).collect();
        let mut carried = self.last.carried.clone();
        carried.keep(|pr| refs.contains(pr) && !asked.contains(pr));
        whys.ask(|| {
            carry.expect(&asked.into_iter().collect::<Vec<_>>());
            let mut recorder = Recorder { carry, carried };
            for task in due {
                folds.insert(
                    task.id.clone(),
                    self.fold(task, listing, checks, &mut recorder),
                );
            }
            (folds, recorder.carried)
        })
    }

    /// Why `task` is read anew: a request of it is `stale`, moved or has another head, or `fold` is old. None where `fold`
    /// still tells how it stands.
    fn moves(
        &self,
        task: &Task,
        fold: &Fold,
        stale: &BTreeSet<&PullRequestRef>,
        checks: &ByPr<Ci>,
    ) -> Option<Why> {
        // The files are those listed since the last look: this one lists none before it is done.
        let now = self.last.by(self.outside.config);
        let head = |ci: &Ci| (ci.head.clone(), ci.draft);
        let same = |pr: &PullRequestRef| {
            let last = self.last.of(pr).and_then(|standing| standing.ci.as_ref());
            last.map(head) == checks.get(pr).map(head)
        };
        let moved = |pr: &PullRequestRef| {
            if stale.contains(pr) {
                return Some(Why::Written);
            }
            Look::moved(self.events(), |moved| moved.shifts(pr, checks.get(pr)))
                .or_else(|| (!same(pr)).then_some(Why::Head))
                .or_else(|| {
                    let needed = task.needed_now(pr, &now);
                    (fold.needed.get(pr) != Some(&needed)).then_some(Why::Needs)
                })
        };
        let age = self.outside.now.duration_since(fold.read).unsigned_abs();
        let old = (age >= PERIOD).then_some(Why::Untold);
        task.unsettled_prs().find_map(moved).or(old)
    }

    /// Asks `recorder` all that tells whose move `task` is and what its requests lack: the reviews at the head its
    /// thread has last, and at the one GitHub names, which may be newer.
    fn fold<C: Carries + ?Sized>(
        &self,
        task: &Task,
        listing: &Listing,
        checks: &ByPr<Ci>,
        recorder: &mut Recorder<'_, C>,
    ) -> Fold {
        let mut at_merge = Vec::new();
        let mut needed = ByPr::new();
        let now = self.last.by(self.outside.config);
        let mut turns = task.turns(recorder).by(&now);
        for pr in task.unsettled_prs() {
            needed.insert(pr.clone(), task.needed_now(pr, &now));
            if let Ok(Some(turn)) = turns.turn(pr)
                && let Ok(said) = turns.said(pr, turn.sha.as_ref(), listing.iter())
                && turn.is_complete()
            {
                at_merge.push(AtMerge {
                    pr: pr.clone(),
                    head: turn.sha,
                    said,
                });
            }
            if let Some(ci) = checks.get(pr)
                && let Err(error) = turns.ballots(&pr.into(), Some(&ci.head), None)
            {
                tracing::debug!(%error, %pr, "co_watch::standings::Look::fold: the reviews at its head are untold");
            }
        }
        Fold {
            read: self.outside.now,
            needed,
            at_merge,
        }
    }

    /// What `last` holds on each of `prs`, and what `read` answers on those it holds nothing of or that moved since, by
    /// `heard`. One that is the same is as new as this look while the repository's events come here, but for one that was
    /// asked for right after an event. Once one is too old, all of its account are read that are not the same, so that
    /// they grow old together. One that the answer leaves out is untold; one that was not read stays as `last` has it, with
    /// its time.
    fn renewed<T: Clone>(
        &mut self,
        prs: &BTreeSet<PullRequestRef>,
        last: impl Fn(&Standing) -> Option<Kept<T>>,
        heard: impl Fn(&PullRequestRef, Option<&Kept<T>>) -> Heard,
        read: impl FnOnce(&[PullRequestRef]) -> Result<Answers<T>, GitHubError>,
    ) -> ByPr<Kept<T>> {
        let (told, now) = (self.last, self.outside.now);
        let follows = self.outside.follows;
        let held = |pr: &PullRequestRef| {
            let mut one = last(told.of(pr)?)?;
            let age = now.duration_since(one.asked).unsigned_abs();
            let same = !one.lagging && matches!(heard(pr, Some(&one)), Heard::Same);
            if same && follows(&pr.repo, age) {
                one.read = now;
            }
            Some((pr.clone(), one))
        };
        let mut kept: ByPr<Kept<T>> = prs.iter().filter_map(held).collect();
        let old = kept.iter().filter(|(_, one)| !one.within(PERIOD, now));
        let old: BTreeSet<&str> = old.map(|(pr, _)| pr.repo.owner()).collect();
        let moved =
            |pr: &PullRequestRef| matches!(heard(pr, kept.get(pr)), Heard::Moved(_));
        let why = |pr: &PullRequestRef| {
            let Some(one) = kept.get(pr) else {
                return Some(Why::Unread);
            };
            let heard = heard(pr, Some(one));
            let grown = one.read != now && old.contains(pr.repo.owner());
            (grown || matches!(heard, Heard::Moved(_))).then(|| one.aged(heard))
        };
        let (due, whys): (Vec<PullRequestRef>, Vec<Why>) = prs
            .iter()
            .filter_map(|pr| Some((pr.clone(), why(pr)?)))
            .unzip();
        let whys: Whys = whys.into_iter().collect();
        // One read again with its account soon after the event may still be older than it.
        let still = |one: &Kept<T>| one.lagging && one.within(PERIOD, now);
        let lags = |pr: &&PullRequestRef| moved(pr) || kept.get(*pr).is_some_and(still);
        let lagging: BTreeSet<PullRequestRef> =
            due.iter().filter(lags).cloned().collect();
        if !due.is_empty()
            && let Some((answer, unread)) =
                self.ask_many(&due, |due| whys.ask(|| read(due)))
        {
            kept.retain(|pr, _| !due.contains(pr) || unread.why(pr).is_some());
            kept.extend(answer.into_iter().map(|(pr, told)| {
                let lagging = lagging.contains(&pr);
                let one = Kept {
                    lagging,
                    ..Kept::asked(told, now)
                };
                (pr, one)
            }));
        }
        kept
    }

    /// Whether each of `prs` merges. It is asked again at another head, by `checks` or by the reviews `at_merge`, and once
    /// those checks stand otherwise that GitHub goes by: the required ones, and all of them together. The end of any other
    /// moves nothing. What this look was told `beside` another answer is asked for no more.
    fn states<'m>(
        &mut self,
        prs: &BTreeSet<PullRequestRef>,
        checks: &ByPr<Ci>,
        at_merge: impl Iterator<Item = &'m AtMerge>,
        mut beside: ByPr<MergeState>,
    ) -> ByPr<Kept<MergeState>> {
        let (outside, last, heard) = (self.outside, self.last, self.heard);
        let before =
            |pr: &PullRequestRef| last.of(pr).and_then(|standing| standing.ci.as_ref());
        let pushed = |pr: &PullRequestRef| {
            before(pr).map(|ci| &ci.head) != checks.get(pr).map(|ci| &ci.head)
        };
        let gate = |ci: &Ci| (ci.required_checks(), ci.outcome());
        let checked = |pr: &PullRequestRef| {
            !pushed(pr) && before(pr).map(gate) != checks.get(pr).map(gate)
        };
        let elsewhere = |one: &&AtMerge| {
            let merge = last
                .of(&one.pr)
                .and_then(|standing| standing.merge.as_ref());
            merge.is_some_and(|merge| merge.head != one.head)
        };
        let reviewed: BTreeSet<&PullRequestRef> =
            at_merge.filter(elsewhere).map(|one| &one.pr).collect();
        self.renewed(
            prs,
            |standing| standing.state.clone(),
            |pr, state| {
                let working = state.is_some_and(Kept::working);
                let since = state.and_then(|state| {
                    if reviewed.contains(pr) {
                        Some(Why::Reviewed)
                    } else if pushed(pr) {
                        Some(Why::Head)
                    } else {
                        (working && !state.within(SOON, outside.now))
                            .then_some(Why::Working)
                    }
                });
                let ci = checks.get(pr);
                let owed = || last.owed.moves(pr, ci).map(|_| Why::Owed);
                let moved = heard.moves_by(pr, ci, checked(pr)).or_else(owed);
                if let Some(why) = moved.or(since) {
                    Heard::Moved(why)
                } else if !working && ci.is_some_and(Ci::ended) {
                    Heard::Same
                } else {
                    Heard::Nothing
                }
            },
            |due| {
                beside.retain(|pr, _| due.contains(pr));
                let left = |pr: &&PullRequestRef| !beside.contains_key(*pr);
                let left: Vec<PullRequestRef> =
                    due.iter().filter(left).cloned().collect();
                if left.is_empty() {
                    return Ok(beside.into());
                }
                let (told, unread) =
                    Answers::past_limit(outside.github.merge_states(&left), &left)?
                        .apart();
                beside.extend(told);
                Ok(Answers::new(beside, unread))
            },
        )
    }

    /// What was pushed to and written on each of `prs`, and whether each that was asked about merges: what moves the one
    /// mostly moves the other, so one question asks for both. It tells the two ends too, which `carry` takes.
    fn activities<C: Carries + ?Sized>(
        &mut self,
        prs: &BTreeSet<PullRequestRef>,
        carry: &mut C,
    ) -> (ByPr<Kept<Arc<Activity>>>, ByPr<MergeState>) {
        let (outside, events) = (self.outside, self.events());
        let mut merges = ByPr::new();
        let activities = self.renewed(
            prs,
            |standing| standing.activity.clone(),
            |pr, _| {
                let spoken = Look::moved(events, |moved| moved.speaks(pr));
                spoken.map_or(Heard::Same, Heard::Moved)
            },
            |due| {
                // What an event moves while GitHub answers, the answer may lack.
                let asked = Instant::now();
                Ok(outside.github.looks(due)?.map(|pr, look| {
                    carry.told(pr, &look.tips, asked.elapsed());
                    merges.insert(pr.clone(), look.merge);
                    Some(Arc::new(look.activity))
                }))
            },
        );
        (activities, merges)
    }

    /// The merge of each request `at_merge`, by `states`.
    fn merges<'m>(
        &mut self,
        at_merge: impl Iterator<Item = &'m AtMerge>,
        checks: &ByPr<Ci>,
        states: &ByPr<Kept<MergeState>>,
    ) -> BTreeMap<PullRequestRef, Merge> {
        let at_merge: BTreeMap<&PullRequestRef, &AtMerge> =
            at_merge.map(|one| (&one.pr, one)).collect();
        let (last, now) = (self.last, self.outside.now);
        let last = |one: &AtMerge| {
            let merge = last.of(&one.pr)?.merge.as_ref()?;
            (merge.head == one.head).then_some(merge)
        };
        let github = self.outside.github;
        let judge = Judge {
            table: &self.outside.config.approvals.merge,
            github,
        };
        let mut merges = BTreeMap::new();
        for (pr, one) in at_merge {
            let last = last(one);
            let Some(state) = states.get(pr).map(|kept| kept.told.clone()) else {
                continue;
            };
            let merger = if state.state == PrState::Open {
                let files = self.outside.files;
                // GitHub lists the files at the head it names, whichever the reviews are in at.
                let at = checks.get(pr).map(|ci| &ci.head).or(one.head.as_ref());
                let ruling = self.ask_many(slice::from_ref(pr), |_| {
                    let ruling =
                        files.ruling(&judge, (pr, at), (&one.said, &NoReviews), now)?;
                    Ok(ByPr::from([(pr.clone(), ruling)]).into())
                });
                let ruling = ruling.and_then(|(mut told, _)| told.remove(pr));
                match ruling {
                    Some(Ruling::Company | Ruling::Manager(_)) => Some(Merger::Manager),
                    Some(Ruling::Owner(_)) => Some(Merger::Owner),
                    None => last
                        .filter(|merge| merge.said == one.said)
                        .and_then(|merge| merge.merger),
                }
            } else {
                None
            };
            let merge = Merge {
                head: one.head.clone(),
                state,
                said: one.said.clone(),
                merger,
            };
            merges.insert(pr.clone(), merge);
        }
        merges
    }
}

/// What the daemon keeps of the open requests, for every command that shows them.
pub struct OpenRequests {
    room: Arc<Room>,
    told: Mutex<Arc<Told>>,
    /// What GitHub told an event of since the last look began.
    moved: Mutex<MovedRepos>,
    /// How many events came.
    heard: AtomicU64,
    /// How many times somebody had a request read anew, or more repositories listed.
    asked: AtomicU64,
    /// The repositories of ours that somebody works in, by the duty that keeps where members work.
    worked: Mutex<BTreeSet<Repo>>,
    /// The requests that the owner's list only mentions, as their checks were read last.
    mentioned: Mutex<Mentioned>,
}

/// The requests that an item of the owner's list mentions and that are none of [`Told`]: no open task links one, and no
/// button or open press is about it. An item may link any request, also one that GitHub does not know.
#[derive(Debug, Default)]
struct Mentioned {
    prs: BTreeSet<PullRequestRef>,
    /// When their checks were asked for.
    read: Timestamp,
}

/// What the thread of [`OpenRequests`] reads.
pub struct RequestSources {
    /// The company's store.
    pub store: Arc<ReadStore>,
    /// Who merges each repo's requests.
    pub settings: Settings,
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
            asked: AtomicU64::default(),
            worked: Mutex::default(),
            mentioned: Mutex::default(),
        }
    }

    /// What GitHub last told. It waits for nothing.
    pub fn told(&self) -> Arc<Told> {
        Arc::clone(&self.told.lock().whole())
    }

    /// Whose turn the open requests are, as they and `settings` stand at each ask.
    pub fn turns(self: &Arc<Self>, settings: &Settings) -> Box<TellsCarried> {
        let (requests, settings) = (Arc::clone(self), settings.clone());
        Box::new(move || {
            Arc::new(TurnsNow {
                told: requests.told(),
                set: settings.now(),
            })
        })
    }

    /// Whether GitHub's events come here: one did since the start. Without them a push shows only at the next look.
    pub fn hears(&self) -> bool {
        self.heard.load(Ordering::SeqCst) > 0
    }

    /// How many times what is told changed: with each look, and once files are listed. Each wakes the room, so whoever works something out of
    /// [`OpenRequests::told`] waits there for this to move.
    pub fn looked(&self) -> u64 {
        self.room.moves(Part::Looks)
    }

    /// Has GitHub asked for `pr` once more soon.
    pub fn ask(&self, pr: &PullRequestRef) {
        self.moved.lock().whole().ask(pr);
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }

    /// Has the open requests of each of `repos`, and of the projects, listed from now on: soon, where one is new.
    pub(crate) fn work_goes_on_in(&self, repos: BTreeSet<Repo>) {
        let last = mem::replace(&mut *self.worked.lock().whole(), repos.clone());
        if !repos.is_subset(&last) {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.room.wake();
        }
    }

    /// Each open request of `repo`; none while they are not known.
    pub(crate) fn open_in(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        let told = self.told();
        let is_unlisted =
            self.worked.lock().whole().contains(repo) && !told.listed.knows(repo);
        match is_unlisted {
            true => None,
            false => told.under_review(repo),
        }
    }

    /// Looks at GitHub by `looks` from now on, on a thread of its own, and runs `looked` after each.
    pub fn follow(
        self: Arc<Self>,
        looks: RequestSources,
        looked: impl Fn() + Send + 'static,
    ) -> io::Result<()> {
        let files = KeptFiles::default();
        thread::Builder::new()
            .name("co standings".to_owned())
            .spawn(move || {
                loop {
                    let (began, seen) = (Instant::now(), self.changes());
                    let look = AssertUnwindSafe(|| {
                        Worker::here().does(|| {
                            self.look(&looks, &files)?;
                            self.list_open(&looks);
                            self.list(&looks, &files, seen);
                            Ok::<_, StoreError>(())
                        })
                    });
                    match panic::catch_unwind(look) {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => {
                            tracing::warn!(%error, "co_watch::standings: the look failed")
                        }
                        Err(_) => {
                            tracing::error!("co_watch::standings: the look panicked")
                        }
                    }
                    looked();
                    self.room.wait(began + REST, |_| None::<()>);
                    self.room
                        .wait(Instant::now() + self.told().rest(), |mailroom| {
                            (self.changes_in(mailroom) != seen).then_some(())
                        });
                    self.gathers(seen);
                }
            })?;
        Ok(())
    }

    /// Waits until the events that came after `seen` are over: none came for [`STILL`], [`GATHERS`] passed, or somebody asks
    /// for a request.
    fn gathers(&self, [mut heard, asked, ..]: [u64; 4]) {
        let end = Instant::now() + GATHERS;
        while self.heard.load(Ordering::SeqCst) != heard && Instant::now() < end {
            heard = self.heard.load(Ordering::SeqCst);
            let still = end.min(Instant::now() + STILL);
            let moved = self.room.wait(still, |mailroom| {
                let [now, asks, ..] = self.changes_in(mailroom);
                (now != heard || asks != asked).then_some(asks)
            });
            if moved.is_some_and(|asks| asks != asked) {
                return;
            }
        }
    }

    /// One look at GitHub, which takes the place of the last.
    pub fn look(
        &self,
        looks: &RequestSources,
        files: &KeptFiles,
    ) -> Result<(), StoreError> {
        let last = self.told();
        let first = self.looked() == 0;
        if first {
            let requests = Told::open(&looks.store.tasks()?).len();
            tracing::info!(
                requests,
                "co_watch::standings: whose move an open request is is not known until GitHub told it"
            );
        }
        // Every task is due then, so its requests are read several at once.
        if last.tasks.is_empty() {
            looks.carry.read_ahead(&looks.store)?;
        }
        let moved = mem::take(&mut *self.moved.lock().whole());
        let set = looks.settings.now();
        let outside = Outside {
            store: &looks.store,
            config: &set.config,
            github: &*looks.github,
            files,
            checks: &*looks.checks,
            follows: &|repo, age| looks.carry.follows(repo, age),
            named: self.room.read(Self::named),
            now: looks.store.now(),
        };
        let told = looks
            .carry
            .lend(|carry| Told::read(&outside, carry, &last, &moved));
        match told {
            Ok(told) => {
                told.say_untold((!first).then_some(&*last));
                self.reads_mentioned(looks, &told, &moved);
                self.tell(told);
                Ok(())
            }
            Err(error) => {
                self.moved.lock().whole().add(&moved);
                Err(error)
            }
        }
    }

    /// Lists the files of each request that `files` does not hold, one after the other, until something came after
    /// `seen`: the next look goes first, and the rest are listed after it.
    pub fn list(&self, looks: &RequestSources, files: &KeptFiles, seen: [u64; 4]) {
        let mut told = Told::clone(&self.told());
        let mut read = false;
        for (pr, standing) in &mut told.requests {
            let now = looks.store.now();
            let Some(head) = standing.listable(now).cloned() else {
                continue;
            };
            match files.list(&*looks.github, pr, Some(&head), now) {
                Ok(listed)
                    if standing
                        .listed
                        .as_ref()
                        .is_some_and(|last| Arc::ptr_eq(last, &listed)) =>
                {
                    continue
                }
                Ok(listed) => {
                    standing.listed = Some(listed);
                    standing.since = Some(now);
                }
                Err(error) => {
                    tracing::warn!(%error, %pr, "co_watch::standings::OpenRequests::list: GitHub did not list its files");
                    standing.refused = Some((head, now));
                    standing.since = Some(now);
                }
            }
            read = true;
            if self.changes() != seen {
                break;
            }
        }
        if read {
            told.relisted = true;
            self.tell(told);
        }
    }

    /// Has GitHub list the open requests of each repository of a project, and of each other one of ours that somebody works in,
    /// where one may have come or gone.
    pub fn list_open(&self, looks: &RequestSources) {
        let projects = match Projects::if_there(&looks.settings.now().build) {
            Ok(projects) => projects.unwrap_or_default(),
            Err(error) => {
                tracing::warn!(%error, "co_watch::standings: the projects do not read");
                return;
            }
        };
        let mut told = Told::clone(&self.told());
        let worked = self.worked.lock().whole().clone();
        let follows = |repo: &Repo, age| looks.carry.follows(repo, age);
        if told.listed.ask(
            &*looks.github,
            (&projects, worked),
            follows,
            looks.store.now(),
        ) {
            self.tell(told);
        } else {
            *self.told.lock().whole() = Arc::new(told);
        }
    }

    /// Puts `told` in the place of what was told, and wakes who waits for it.
    fn tell(&self, told: Told) {
        *self.told.lock().whole() = Arc::new(told);
        self.room.moved(Part::Looks);
    }

    /// How many events, asks, and changes of the store and of the owner's list came so far.
    pub fn changes(&self) -> [u64; 4] {
        self.room.read(|mailroom| self.changes_in(mailroom))
    }

    /// The same with the room's `mailroom` at hand.
    fn changes_in(&self, mailroom: &Mailroom) -> [u64; 4] {
        [
            self.heard.load(Ordering::SeqCst),
            self.asked.load(Ordering::SeqCst),
            self.room.moves(Part::Store),
            mailroom.list_changes(),
        ]
    }

    /// Has the checks of the requests read that the owner's list only mentions, for who keeps those: the page shows their
    /// sizes. Read again once `moved` names one, others are mentioned, or the last read is [`PERIOD`] old, whatever came of
    /// it: one that GitHub does not know would be asked for at each look.
    fn reads_mentioned(&self, looks: &RequestSources, told: &Told, moved: &MovedRepos) {
        let prs: BTreeSet<PullRequestRef> = self.room.read(|mailroom| {
            let items = mailroom.awaited_items().flat_map(Awaited::requests);
            items.filter(|pr| told.of(pr).is_none()).collect()
        });
        let read = looks.store.now();
        let mut last = self.mentioned.lock().whole();
        let stands = last.prs == prs
            && read.duration_since(last.read).unsigned_abs() < PERIOD
            && moved.named.is_disjoint(&prs);
        if stands {
            return;
        }
        *last = Mentioned { prs, read };
        let asked = Vec::from_iter(last.prs.iter().cloned());
        drop(last);
        if asked.is_empty() {
            return;
        }
        match (looks.checks)(&asked) {
            Ok(answers) => {
                let (_, unread) = answers.apart();
                if !unread.is_empty() {
                    tracing::warn!(%unread, "co_watch::standings: GitHub did not tell how large each request is that the owner's list mentions");
                }
            }
            Err(error) => {
                tracing::warn!(%error, "co_watch::standings: how large the requests are that the owner's list mentions is not known")
            }
        }
    }

    /// The requests that a button of the owner's list or an open press in `mailroom` is about.
    fn named(mailroom: &Mailroom) -> BTreeSet<PullRequestRef> {
        let buttons = mailroom
            .awaited_items()
            .filter_map(|item| item.button.as_ref()?.pr().cloned());
        let presses = mailroom
            .open_presses()
            .filter_map(|press| press.act()?.pr().cloned());
        buttons.chain(presses).collect()
    }
}

impl HearsSettings for OpenRequests {
    /// Looks again: a request may need other reviews.
    fn settings_moved(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}

impl Hears for OpenRequests {
    /// Has the thread look again, but for a run that goes on where checks did before: its end has an event of its own.
    fn hear(&self, event: &GitHubEvent) {
        if event.going && !self.told().restarted_by(event) {
            return;
        }
        match self.told().aside(event) {
            Some(pr) => self.moved.lock().whole().hear_aside(pr),
            None => self.moved.lock().whole().hear(event),
        }
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}

impl CountsMemory for OpenRequests {
    /// The file diffs the standings keep, one [`MemoryKind::GitHubFiles`] table: an entry for each request whose files
    /// GitHub listed whole, how many of those are open or not told yet, the owned bytes of every diff's patch and
    /// paths, and the bytes of the single request that holds the most. A request whose list GitHub cut short holds no
    /// diff and is left out. The lock is held only to take the snapshot, never through the count.
    fn held(&self) -> Vec<MemoryTable> {
        let told = self.told();
        let listed = told.requests.values().filter_map(|standing| {
            let files = standing.listed.as_ref()?;
            (files.files().is_some() || files.paths().is_some())
                .then_some((standing, files))
        });
        let (mut entries, mut open, mut bytes, mut largest) = (0, 0, 0usize, 0usize);
        for (standing, files) in listed {
            let held = files.diff_bytes();
            entries += 1;
            open += usize::from(standing.open());
            bytes += held;
            largest = largest.max(held);
        }
        if entries == 0 {
            return Vec::new();
        }
        vec![MemoryTable {
            kind: MemoryKind::GitHubFiles,
            entries,
            open: Some(open),
            bytes,
            largest: Some(largest),
        }]
    }
}
