//! The duty that keeps the index of who calls whom at the newest state of main.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    mem,
    ops::Range,
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::{
        Arc,
        Condvar,
        Mutex,
        atomic::{
            AtomicU64,
            Ordering,
        },
        mpsc,
    },
    thread,
    time::{
        Duration,
        SystemTime,
    },
};

use co_callers::{
    Answer,
    Asked,
    Count,
    Index,
    Limits,
    MAKER,
    ReadBy,
    Shelf,
    TraceShelf,
    Traces,
    Why,
};
use co_core::{
    Build,
    ChangeId,
    Home,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    System,
    TaskId,
    attached::Sum,
    company,
    daemon::Serves as _,
};
use co_fixtures::{
    clock::{
        Hands,
        StoppedAt,
    },
    github::{
        FakeGitHub,
        Repo as _,
    },
    tasks::linked,
};
use co_github::{
    FetchLogin,
    Hooks,
    KeptCarry,
    Known,
    Mirror,
    Mirrors,
    OpenPull,
    Source,
};
use co_messages::msg::traffic::{
    Judgements,
    Works,
};
use co_run::{
    Lane,
    Runs,
    What,
};
use co_watch::{
    callersindex::{
        CallersIndex,
        CallersIndexError,
        Compiles,
        IndexHeard,
        IndexNews,
        KeepsNothing,
        Left,
        MadeWay,
        Place,
        ReviewBase,
        Reviewed,
        ToRead,
        UnderReview,
        Unmade,
    },
    duty::{
        Duty as _,
        news::Bell,
    },
    event::GitHubEvent,
    hook::Kind,
    mainnames::MainNames,
    openchanges::{
        Here,
        ReviewName,
    },
    pointed::Pointed,
    prs::Hears,
    pushed::BranchFolder,
    turns::{
        Head,
        MergeTurnServed,
        OrderlyEnd,
        TurnServed,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::{
    moves::room,
    openchanges::Shop,
};

/// The requests under review.
pub(crate) struct Open(pub(crate) Vec<UnderReview>);

impl Reviewed for Open {
    fn repositories(&self) -> BTreeSet<Repo> {
        self.0
            .iter()
            .map(|request| request.name.repo().clone())
            .collect()
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        let of_it = self.0.iter().filter(|request| request.name.repo() == repo);
        Some(of_it.cloned().collect())
    }
}

/// The same once a build began, and until then the first alone.
pub(crate) struct Comes {
    pub(crate) open: Open,
    pub(crate) compiler: Noted,
}

impl Reviewed for Comes {
    fn repositories(&self) -> BTreeSet<Repo> {
        self.open.repositories()
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        let mut open = self.open.under_review(repo)?;
        if self.compiler.asked().is_empty() {
            open.retain(|request| *request == self.open.0[0]);
        }
        Some(open)
    }
}

/// None of a repository until a build began, as after a start of the daemon.
struct NotYetTold(Comes);

impl Reviewed for NotYetTold {
    fn repositories(&self) -> BTreeSet<Repo> {
        match self.0.compiler.asked().is_empty() {
            true => BTreeSet::new(),
            false => self.0.repositories(),
        }
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        let is_told = !self.0.compiler.asked().is_empty();
        is_told.then(|| self.0.under_review(repo)).flatten()
    }
}

/// A compiler that notes what it is asked for.
#[derive(Clone, Default)]
pub(crate) struct Noted(Arc<Mutex<Given>>, Arc<Condvar>);

#[derive(Default)]
struct Given {
    busy: bool,
    /// Why it makes no index.
    refuses: Option<String>,
    /// The one commit that gives none; without it all do.
    refused: Option<Sha>,
    /// Whether that may pass.
    may_pass: bool,
    /// The commits whose readings are lost, as when the machine goes away.
    lost: BTreeSet<Sha>,
    /// By which the settings are known; none where they do not read.
    sum: Option<Sum>,
    /// Whether each index lacks a part that another try may give.
    lacks: bool,
    /// Whether the machine is lost before such a part of each index came.
    cuts: bool,
    /// Whether each index is of compiled code, with a list of its tests where the build may keep one.
    is_compiled: bool,
    /// Whether the daemon dies as a build begins.
    dies: bool,
    /// The commit whose build it dies at.
    dies_at: Option<Sha>,
    /// What stands in each index that it makes.
    items: String,
    /// The first letters of each commit it was asked for, with its repository.
    asked: Vec<(String, String)>,
    /// The folder of each.
    places: Vec<Place>,
    /// What each was read by.
    read_by: Vec<ReadBy>,
    /// The commit of main that each changes, where GitHub may not know it.
    bases: Vec<Option<Sha>>,
    /// Whether the builds of several branches go side by side.
    beside: bool,
    /// What the settings say of each repository; none where they do not read.
    settings: Option<ReadBy>,
    /// The commit whose build goes on until it is let go, and what it gives.
    halts: Option<Sha>,
    /// What clippy says of each commit that it compiles, as a file holds it.
    remarks: Option<String>,
    /// Whether the next build of a main branch is stopped.
    stops_main: bool,
    /// Whether the build of what a command points at is stopped.
    stops_pointed: bool,
    /// Whether a build goes on that a daemon before began.
    builds_for_one_before: bool,
    /// How often a push wanted the place.
    yielded: usize,
    /// A clock, and how far each build of ours moves it on, one of a main branch too.
    moves: Option<(Hands, Duration)>,
    /// The repositories of which the folder of a change went that a command pointed at.
    let_go: Vec<String>,
    /// The repositories whose builds alone it was last told to keep, with their requests.
    kept: Option<BTreeMap<Repo, Option<BTreeSet<Place>>>>,
    /// The requests whose runs it was last told to keep, of each repository.
    runs_kept: BTreeMap<Repo, BTreeSet<u64>>,
    /// What it was told to keep of the builds, as it was when each began.
    kept_at: Vec<Option<BTreeMap<Repo, Option<BTreeSet<Place>>>>>,
}

impl Noted {
    /// Has each index be of compiled code from now on.
    pub(crate) fn compiles_code(&self) {
        self.set(|given| given.is_compiled = true);
    }

    fn set(&self, change: impl FnOnce(&mut Given)) {
        change(&mut self.0.lock().expect("it"));
        self.1.notify_all();
    }

    /// Has each index hold that clippy says `remarks`, as a file holds them.
    pub(crate) fn remarks(&self, remarks: &str) {
        self.set(|given| given.remarks = Some(remarks.to_owned()));
    }

    /// Has the build of `commit` go on until it is asked for none.
    pub(crate) fn halts(&self, commit: Option<&Sha>) {
        self.set(|given| given.halts = commit.cloned());
    }

    /// Has the next build of what a command points at be stopped.
    pub(crate) fn stops_pointed(&self) {
        self.set(|given| given.stops_pointed = true);
    }

    /// Has a build go on that a daemon before began, or end.
    pub(crate) fn builds_for_one_before(&self, goes_on: bool) {
        self.set(|given| given.builds_for_one_before = goes_on);
    }

    /// What it was last told to keep of each repository.
    pub(crate) fn kept(&self) -> BTreeMap<Repo, Option<BTreeSet<Place>>> {
        self.0.lock().expect("it").kept.clone().unwrap_or_default()
    }

    /// How often a push wanted the place of what is built.
    pub(crate) fn yielded(&self) -> usize {
        self.0.lock().expect("it").yielded
    }

    /// Waits until the builds that it was asked for are `enough`, by their places.
    pub(crate) fn begun(&self, enough: impl Fn(&[Place]) -> bool) {
        let given = self.0.lock().expect("it");
        let more = |given: &mut Given| !enough(&given.places);
        drop(self.1.wait_while(given, more).expect("it"));
    }

    /// Waits until it was asked for a build of `commit`.
    pub(crate) fn begins(&self, commit: &Sha) {
        let given = self.0.lock().expect("it");
        let is_to_come =
            |given: &mut Given| given.asked.iter().all(|(_, one)| one != commit.as_str());
        let long = Duration::from_secs(10);
        let waited = self.1.wait_timeout_while(given, long, is_to_come);
        let (_given, waited) = waited.expect("it");
        assert!(!waited.timed_out(), "no build of {commit}");
    }

    pub(crate) fn asked(&self) -> Vec<(String, String)> {
        self.0.lock().expect("it").asked.clone()
    }

    /// The folder of each build.
    pub(crate) fn places(&self) -> Vec<Place> {
        self.0.lock().expect("it").places.clone()
    }

    /// What each build was read by.
    pub(crate) fn read_by(&self) -> Vec<ReadBy> {
        self.0.lock().expect("it").read_by.clone()
    }

    /// The commit of main that each build was told of as its commit's start.
    pub(crate) fn bases(&self) -> Vec<Option<Sha>> {
        self.0.lock().expect("it").bases.clone()
    }

    /// Has the builds of several branches go side by side.
    pub(crate) fn goes_beside(&self) {
        self.set(|given| given.beside = true);
    }

    /// Has the settings say `read_by` of each repository, or not read.
    pub(crate) fn says(&self, read_by: Option<ReadBy>) {
        self.set(|given| given.settings = read_by);
    }

    pub(crate) fn let_go(&self) -> Vec<String> {
        self.0.lock().expect("it").let_go.clone()
    }

    /// Has each build fail for something in the commit.
    pub(crate) fn refuses(&self, why: &str) {
        self.set(|given| given.refuses = Some(why.to_owned()));
    }

    /// Has each build fail for something that may pass.
    pub(crate) fn lacks(&self, why: &str) {
        self.set(|given| {
            (given.refuses, given.may_pass) = (Some(why.to_owned()), true);
        });
    }

    /// Has the readings of `commits` alone be lost.
    fn loses(&self, commits: &[&Sha]) {
        self.set(|given| given.lost = commits.iter().copied().cloned().collect());
    }

    /// Has `commit` alone get no index for now, and say `why`.
    pub(crate) fn lacks_at(&self, commit: &Sha, why: &str) {
        self.lacks(why);
        self.set(|given| given.refused = Some(commit.clone()));
    }
}

impl Compiles for Noted {
    fn settings(&self, repos: &BTreeSet<Repo>) -> BTreeMap<Repo, ReadBy> {
        let given = self.0.lock().expect("it");
        let told = given.settings.iter();
        told.flat_map(|read_by| repos.iter().map(|repo| (repo.clone(), read_by.clone())))
            .collect()
    }

    fn settings_sum(&self) -> Option<Sum> {
        self.0.lock().expect("it").sum.clone()
    }

    fn is_busy(&self) -> bool {
        self.0.lock().expect("it").busy
    }

    fn goes_beside(&self, _: &Repo) -> bool {
        self.0.lock().expect("it").beside
    }

    fn index(
        &self,
        repo: &Repo,
        place: Place,
        copy: &Path,
        ToRead { commit, base, by }: ToRead<'_>,
    ) -> Result<Index, Unmade> {
        // The copy holds the commit.
        copy.to_owned().run(&["cat-file", "-e", commit.as_str()]);
        let mut given = self.0.lock().expect("it");
        given.asked.push((repo.to_string(), commit.to_string()));
        given.places.push(place);
        given.read_by.push(by.clone());
        given.bases.push(base.cloned());
        let kept = given.kept.clone();
        given.kept_at.push(kept);
        self.1.notify_all();
        if given.dies || given.dies_at.as_ref() == Some(commit) {
            drop(given);
            panic!("the daemon dies");
        }
        let halted = |given: &mut Given| given.halts.as_ref() == Some(commit);
        let long = Duration::from_secs(10);
        let (mut given, waited) =
            self.1.wait_timeout_while(given, long, halted).expect("it");
        assert!(!waited.timed_out(), "nobody let it go");
        if place == Place::Main && mem::take(&mut given.stops_main) {
            return Err(Unmade::Stopped);
        }
        if matches!(place, Place::Pointed { .. }) && mem::take(&mut given.stops_pointed) {
            return Err(Unmade::Stopped);
        }
        if let Some(remarks) = &given.remarks {
            let text = Desk::index(commit, "");
            let text = format!("{},\"remarks\":{remarks}}}", &text[..text.len() - 1]);
            return Ok(Index::read(text.as_bytes()).expect("an index"));
        }
        if let (Place::Request(_) | Place::Main, Some((clock, long))) =
            (place, &given.moves)
        {
            clock.pass(*long);
        }
        if given.lost.contains(commit) {
            return Err(Unmade::Lost("the machine was lost".to_owned()));
        }
        let gives_none = given.refused.as_ref().is_none_or(|one| one == commit);
        match given.refuses.as_ref().filter(|_| gives_none) {
            Some(why) => Err(match given.may_pass {
                true => Unmade::ForNow(why.clone()),
                false => Unmade::ByCommit(why.clone()),
            }),
            None if given.is_compiled => {
                let index = Desk::index_with_tests(commit);
                Ok(match place {
                    Place::Pointed {
                        left: Left::ByOthers | Left::ByItself,
                    } => index,
                    _ => index.without_tests(),
                })
            }
            None if given.cuts => Ok(Desk::index_of_part(commit).after_loss()),
            None => Ok(match given.lacks {
                true => Desk::index_of_part(commit),
                false => Index::read(Desk::index(commit, &given.items).as_bytes())
                    .expect("an index"),
            }),
        }
    }

    fn builds_for_one_before(&self) -> bool {
        self.0.lock().expect("it").builds_for_one_before
    }

    fn yields(&self, _: &Repo) {
        self.set(|given| {
            given.yielded += 1;
            if matches!(given.places.last(), Some(Place::Pointed { .. })) {
                given.stops_pointed = given.halts.take().is_some();
            }
        });
    }

    fn keeps_reviewed(&self) -> SignedDuration {
        SignedDuration::from_hours(2)
    }

    fn let_pointed_go(&self, repo: &Repo) {
        self.set(|given| given.let_go.push(repo.to_string()));
    }

    fn keep_only(&self, open: &BTreeMap<Repo, Option<BTreeSet<Place>>>) {
        self.set(|given| given.kept = Some(open.clone()));
    }

    fn keep_runs_of(&self, open: &BTreeMap<Repo, BTreeSet<u64>>) {
        self.set(|given| given.runs_kept.clone_from(open));
    }
}

/// The repositories of one task, and those of its rows that members hold.
#[derive(Clone, Default)]
struct Tasks {
    named: Vec<Repo>,
    held: BTreeSet<Repo>,
    judged: BTreeMap<Repo, BTreeMap<u64, Judgements>>,
}

impl Works for Tasks {
    fn repos(&self) -> Result<BTreeMap<TaskId, Vec<Repo>>, Refusal> {
        Ok([("T-0001".parse().expect("an id"), self.named.clone())].into())
    }

    fn held(&self) -> Result<BTreeSet<Repo>, Refusal> {
        Ok(self.held.clone())
    }

    fn judged(&self) -> Result<BTreeMap<Repo, BTreeMap<u64, Judgements>>, Refusal> {
        Ok(self.judged.clone())
    }
}

/// A folder of indexes, and the repositories they are made of.
pub(crate) struct Desk {
    pub(crate) compiler: Noted,
    pub(crate) state: TempDir,
    repo: Repo,
    tasks: Tasks,
}

impl Desk {
    pub(crate) fn new() -> Desk {
        Desk {
            tasks: Tasks::default(),
            compiler: Noted::default(),
            state: tempfile::tempdir().expect("a folder"),
            repo: "o/r".parse().expect("a repository"),
        }
    }

    pub(crate) fn commit(name: &str) -> Sha {
        name.repeat(40).parse().expect("a commit")
    }

    /// The repository `repo` at GitHub, with one commit on its main branch.
    pub(crate) fn main_of(&self, repo: &str) -> (PathBuf, Sha) {
        let origin = self.state.path().join(format!("origin/{repo}.git"));
        fs::create_dir_all(origin.join("src")).expect("a folder");
        origin.init("trunk");
        for file in ["Cargo.toml", "Cargo.lock"] {
            fs::write(origin.join(file), "").expect("written");
        }
        (origin.clone(), Desk::merged(&origin, 1))
    }

    /// The project `o/r`, whose main branch has an index, and a head that begins from there.
    pub(crate) fn head_beside_main(&self) -> (PathBuf, Sha) {
        let (origin, main) = self.main_of("o/r");
        self.project(&["o/r"]);
        let index = Index::read(Desk::index(&main, "").as_bytes()).expect("an index");
        self.shelf().keep(&index, None).expect("kept");
        let head = Desk::head(&origin, 2);
        (origin, head)
    }

    /// The commit that has `size` give `n`.
    pub(crate) fn merged(origin: &Path, n: u32) -> Sha {
        let text = format!("fn size() {{\n    {n};\n}}\n");
        fs::write(origin.join("src/lib.rs"), text).expect("written");
        let origin = origin.to_owned();
        origin.commit_all("a change").parse().expect("a commit")
    }

    /// Makes `repos` those of a project.
    pub(crate) fn project(&self, repos: &[&str]) {
        let build = self.state.path().join("build");
        fs::create_dir_all(&build).expect("a folder");
        fs::write(build.join("projects.toml"), format!("shop = {repos:?}\n"))
            .expect("written");
    }

    pub(crate) fn at(minutes: u64) -> Timestamp {
        Timestamp::UNIX_EPOCH + Duration::from_secs(minutes * 60)
    }

    fn shelf(&self) -> Shelf {
        Shelf::of(self.state.path(), &self.repo)
    }

    /// Why the newest commit has no index.
    fn missing(&self) -> Option<String> {
        let shelf = self.shelf();
        let newest = shelf.main().expect("a look")?;
        let why = shelf.why(&newest).expect("a look");
        why.map(|why| why.to_string())
    }

    pub(crate) fn origin(&self) -> Source {
        Source {
            address: format!("file://{}/", self.state.path().join("origin").display()),
            protocol: "file",
            login: FetchLogin::Nobody,
            checkouts: Default::default(),
        }
    }

    /// What hears a push, and what the duty takes from it.
    pub(crate) fn hears(&self) -> (IndexNews, IndexHeard) {
        self.hears_beside(Bell::hung().0)
    }

    /// The same, which rings `drafts` once a build gave its answer.
    pub(crate) fn hears_beside(&self, drafts: Bell) -> (IndexNews, IndexHeard) {
        // A daemon that starts anew has a room of its own.
        let folder = tempfile::tempdir_in(&self.state).expect("a folder");
        IndexNews::of(room(&folder.keep()), drafts)
    }

    /// The repository `this.computer/shop`, whose checkout `shop` has one commit on its main branch.
    fn shop(&self) -> (company::Place, PathBuf, Sha) {
        let (checkout, main) = self.main_of("shop");
        let place = company::Place {
            repo: "this.computer/shop".parse().expect("a repository"),
            checkout: "origin/shop.git".to_owned(),
            main: "trunk".to_owned(),
        };
        (place, checkout, main)
    }

    /// The change `C-0001` of `place`, from `base` to `head`.
    fn change(place: &company::Place, base: &Sha, head: &Sha) -> UnderReview {
        UnderReview {
            name: ReviewName::Change(place.repo.clone(), ChangeId::after(0)),
            head: head.clone(),
            base: ReviewBase::Commit(base.clone()),
            below: None,
            ours: true,
            branch: None,
            draft: false,
            pushed: None,
        }
    }

    /// Sends `()` each time that `duty` is to look.
    fn rings(duty: &CallersIndex<FakeGitHub>) -> mpsc::Receiver<()> {
        let mut news = duty.news().expect("news").expect("a bell");
        let (rang, rings) = mpsc::channel();
        thread::spawn(move || while news.wait().is_ok() && rang.send(()).is_ok() {});
        rings
    }

    /// The duty with `changes` of the repository `place`, whose checkout alone holds them.
    fn duty_here(
        &self,
        place: &company::Place,
        changes: Vec<UnderReview>,
    ) -> CallersIndex<FakeGitHub> {
        let places = vec![place.clone()];
        let home = Home::at(self.state.path());
        let mut duty = self.duty(FakeGitHub::new(), &[]);
        for mirrors in [&mut duty.mirrors, &mut duty.beside] {
            mirrors.source = mirrors.source.clone().with_places(&places, &home);
        }
        duty.here = Here { places };
        duty.reviewed = Arc::new(Open(changes));
        duty
    }

    /// The duty with one request, that GitHub told at the start of a main branch called `as-it-was`.
    fn duty_as_it_was(&self) -> CallersIndex<FakeGitHub> {
        let head = Desk::commit("b");
        self.settle(&head);
        let mut duty = self.duty(FakeGitHub::new(), slice::from_ref(&head));
        duty.mains
            .keep(self.repo.clone(), "as-it-was".to_owned(), Desk::at(0));
        duty
    }

    /// Has a command point at a change of `repo` in the clone at `path`.
    fn points_at(&self, repo: &str, path: &Path) {
        let pointed = Pointed {
            repo: repo.parse().expect("a repository"),
            base: Desk::head(path, 7),
            head: Desk::head(path, 8),
        };
        let members = self.state.path().join("members");
        pointed
            .hand_over(path, &members, &System::default())
            .expect("handed over");
    }

    pub(crate) fn duty(
        &self,
        github: FakeGitHub,
        heads: &[Sha],
    ) -> CallersIndex<FakeGitHub> {
        let open = heads.iter().map(|head| self.request(head));
        let (_, heard) = self.hears();
        let build = self.state.path().join("build");
        if !build.exists() {
            fs::create_dir(&build).expect("a folder");
        }
        CallersIndex {
            github: Arc::new(github),
            state: self.state.path().to_owned(),
            members: self.state.path().join("members"),
            mirrors: Mirrors {
                folder: self.state.path().join("copies"),
                source: self.origin(),
                forks: Arc::default(),
            },
            beside: Mirrors {
                folder: self.state.path().join("beside"),
                source: self.origin(),
                forks: Arc::default(),
            },
            newest: BTreeMap::new(),
            build: Build::at(build),
            works: Arc::new(self.tasks.clone()),
            hooks: Hooks::default(),
            reviewed: Arc::new(Open(open.collect())),
            here: Here { places: Vec::new() },
            runs: self.runs(),
            heard,
            compiler: Arc::new(self.compiler.clone()),
            mains: MainNames::default(),
            carry: self.carry(|| Duration::ZERO),
            fetched: BTreeMap::new(),
            looked: BTreeMap::new(),
            waits: BTreeMap::new(),
            clock: Arc::new(StoppedAt(Desk::at(0))),
            made_way: MadeWay::default(),
        }
    }

    /// The queue.
    fn runs(&self) -> Runs {
        Runs::at(self.state.path().join("runs")).expect("a queue")
    }

    /// Adds a run in a clone of `repo` to it.
    fn run(&self, repo: &str, minutes: u64) {
        let what = What {
            repo: Some(repo.parse().expect("a repository")),
            lane: Lane::Away,
            ..What::of("ada", "/work/clone", ["cargo", "test"])
        };
        drop(
            self.runs()
                .add(what, Desk::at(minutes).into())
                .expect("a place"),
        );
    }

    /// Request 7 of ours at `head`.
    pub(crate) fn request(&self, head: &Sha) -> UnderReview {
        UnderReview {
            name: self.pr().into(),
            head: head.clone(),
            base: ReviewBase::Branch("trunk".to_owned()),
            below: None,
            ours: true,
            branch: None,
            draft: false,
            pushed: None,
        }
    }

    /// What hears GitHub's events, by `clock`.
    fn carry(
        &self,
        clock: impl Fn() -> Duration + Send + Sync + 'static,
    ) -> Arc<KeptCarry> {
        let known = Known::new(self.state.path().join("known"));
        Arc::new(KeptCarry::new(
            Arc::new(FakeGitHub::new()),
            known,
            Box::new(clock),
        ))
    }

    /// The same push, as GitHub delivers it to the daemon.
    fn delivered(repo: &str, branch: &str) -> GitHubEvent {
        let delivery = "0a1b2c3d-0000-4000-8000-000000000001";
        GitHubEvent {
            delivery: Some(delivery.parse().expect("a delivery id")),
            ..Desk::push(repo, branch)
        }
    }

    /// What GitHub tells of a push to `branch` of `repo`.
    pub(crate) fn push(repo: &str, branch: &str) -> GitHubEvent {
        GitHubEvent {
            delivery: None,
            kind: Kind::Push,
            repo: repo.parse().expect("a repository"),
            number: None,
            head: None,
            outside: None,
            going: false,
            change: None,
            branch: Some(branch.to_owned()),
            workflow: None,
            base: None,
            draft: None,
        }
    }

    fn pr(&self) -> PullRequestRef {
        "https://github.com/o/r/pull/7".parse().expect("a request")
    }

    fn traces(&self) -> TraceShelf {
        TraceShelf::of(self.state.path(), &self.pr())
    }

    /// The index of `commit` with `items`, as it is written.
    fn index(commit: &Sha, items: &str) -> String {
        format!(r#"{{"commit":"{commit}","items":[{items}]}}"#)
    }

    /// The index of `commit`, whose code was compiled, with a list of its tests that holds none.
    pub(crate) fn index_with_tests(commit: &Sha) -> Index {
        Desk::index_said(commit, "null")
    }

    /// The same of one of which clippy says `remarks`, as a file holds them.
    pub(crate) fn index_said(commit: &Sha, remarks: &str) -> Index {
        let text = format!(
            r#"{{"commit":"{commit}","items":[],"files":[],"tests":{{"commit":"{commit}","files":[],"left_out":[],"lacks":[],
                "scripts":{{}},"links":{{"packages":{{}},"pieces":[]}}}},"remarks":{remarks}}}"#
        );
        Index::read(text.as_bytes()).expect("an index")
    }

    /// The index of `commit` without its Rust, which another try may give.
    fn index_of_part(commit: &Sha) -> Index {
        let text = format!(
            r#"{{"commit":"{commit}","items":[],"gaps":["No Rust."],"later":true}}"#
        );
        Index::read(text.as_bytes()).expect("an index")
    }

    /// Keeps all that the duty makes for a request at `head`.
    fn settle(&self, head: &Sha) {
        self.traces().keep(&Desk::traces_of(head)).expect("kept");
        let index = Index::read(Desk::index(head, "").as_bytes()).expect("an index");
        self.shelf().keep(&index, None).expect("kept");
    }

    /// The commit of request 7, whose branch leaves the main one of `origin` where that stands, and that gives `n`.
    pub(crate) fn head(origin: &Path, n: u32) -> Sha {
        let origin = origin.to_owned();
        origin.run(&["checkout", "--quiet", "-B", "wider"]);
        let head = Desk::merged(&origin, n);
        origin.run(&["update-ref", "refs/pull/7/head", head.as_str()]);
        origin.run(&["checkout", "--quiet", "trunk"]);
        head
    }

    /// A commit on `branch` of `origin`, which request 7 has for its head, that changes a text and the version of a dependency.
    fn texts(origin: &Path, branch: &str) -> Sha {
        let origin = origin.to_owned();
        if branch != "trunk" {
            origin.run(&["checkout", "--quiet", "-B", branch]);
        }
        for file in ["README.md", "Cargo.lock"] {
            let text = fs::read_to_string(origin.join(file)).unwrap_or_default();
            fs::write(origin.join(file), text + "# more\n").expect("written");
        }
        let commit: Sha = origin.commit_all("texts").parse().expect("a commit");
        if branch != "trunk" {
            origin.run(&["update-ref", "refs/pull/7/head", commit.as_str()]);
            origin.run(&["checkout", "--quiet", "trunk"]);
        }
        commit
    }

    fn traces_of(head: &Sha) -> Traces {
        let text = format!(
            r#"{{"form":1,"head":"{head}","index":"{head}","items":[],"calls":[]}}"#
        );
        Traces::read(text.as_bytes()).expect("traces")
    }

    /// Two requests whose heads leave the main branch of `o/r`, which has an index; the second one is a draft.
    fn two_heads(&self) -> [UnderReview; 2] {
        let (origin, first) = self.head_beside_main();
        let second = Desk::head(&origin, 3);
        origin.run(&["update-ref", "refs/pull/7/head", first.as_str()]);
        origin.run(&["update-ref", "refs/pull/8/head", second.as_str()]);
        let draft = UnderReview {
            name: "https://github.com/o/r/pull/8".parse().expect("a request"),
            draft: true,
            ..self.request(&second)
        };
        [self.request(&first), draft]
    }
}

/// Breaks: build a branch; build a commit that has its index; leave out what merged since; or build it at once, minutes
/// after the last build.
#[test]
fn the_newest_main_is_compiled_once() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::commit("b");
    desk.settle(&head);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let mut pass = |minutes| {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass")
    };
    pass(0);
    let second = Desk::merged(&origin, 4);
    pass(9);
    let made = |commit: &Sha| ("o/r".to_owned(), commit.to_string());
    assert_eq!(
        desk.compiler.asked(),
        [made(&first)],
        "ten minutes after a build"
    );
    pass(10);
    pass(20);
    assert_eq!(desk.compiler.asked(), [made(&first), made(&second)]);
    Desk::merged(&origin, 2);
    let last = Desk::merged(&origin, 3);
    pass(29);
    assert_eq!(desk.compiler.asked().len(), 2, "ten minutes after a look");
    pass(30);
    let all = [made(&first), made(&second), made(&last)];
    assert_eq!(desk.compiler.asked(), all);
    assert!(desk.shelf().holds(&first).expect("a look"));
    assert!(desk.shelf().holds(&last).expect("a look"));
}

/// A main branch that is looked at, and what tells of its pushes.
struct Told {
    desk: Desk,
    origin: PathBuf,
    /// The minutes of the clock by which events are heard.
    minutes: Arc<AtomicU64>,
    /// How many of them pass after each look at that clock.
    pace: Arc<AtomicU64>,
    carry: Arc<KeptCarry>,
    duty: CallersIndex<FakeGitHub>,
}

impl Told {
    fn new() -> Told {
        let desk = Desk::new();
        let (origin, _) = desk.main_of("o/r");
        desk.project(&["o/r"]);
        let head = Desk::commit("b");
        desk.settle(&head);
        let minutes = Arc::new(AtomicU64::new(0));
        let pace = Arc::new(AtomicU64::new(0));
        let (clock, passes) = (Arc::clone(&minutes), Arc::clone(&pace));
        let carry = desk.carry(move || {
            let passed = passes.load(Ordering::Relaxed);
            Duration::from_secs(60 * clock.fetch_add(passed, Ordering::Relaxed))
        });
        let duty = CallersIndex {
            carry: Arc::clone(&carry),
            ..desk.duty(FakeGitHub::new(), &[head])
        };
        Told {
            desk,
            origin,
            minutes,
            pace,
            carry,
            duty,
        }
    }

    /// GitHub tells at `minute` that `branch` moved.
    fn push(&self, minute: u64, branch: &str) {
        self.minutes.store(minute, Ordering::Relaxed);
        Hears::hear(&*self.carry, &Desk::delivered("o/r", branch));
    }

    /// The newest commit that a pass knows which began at `began` and looks at `minute`.
    fn newest(&mut self, began: u64, minute: u64) -> Sha {
        self.minutes.store(minute, Ordering::Relaxed);
        self.duty
            .pass(&mut KeepsNothing, Desk::at(began))
            .expect("a pass");
        let newest = self.desk.shelf().main().expect("a look");
        newest.expect("a newest commit")
    }
}

/// Breaks: fetch a branch that no event moved; or read the copy where a push was told, where no event came yet, where one may
/// be lost, or an hour after the fetch.
#[test]
fn a_main_branch_is_fetched_where_a_push_may_have_moved_it() {
    let mut told = Told::new();
    told.newest(0, 0);
    let second = Desk::merged(&told.origin, 4);
    assert_eq!(told.newest(10, 10), second, "no event came yet");
    told.push(12, "other");
    assert_eq!(told.newest(20, 20), second);
    let third = Desk::merged(&told.origin, 5);
    assert_eq!(told.newest(30, 30), second, "an event would have told");
    told.push(35, "trunk");
    assert_eq!(told.newest(40, 40), third);
    let fourth = Desk::merged(&told.origin, 6);
    assert_eq!(told.newest(50, 50), third);
    told.carry.missed();
    assert_eq!(told.newest(60, 60), fourth, "one may be lost");
    told.push(62, "other");
    assert_eq!(told.newest(70, 70), fourth);
    let fifth = Desk::merged(&told.origin, 7);
    assert_eq!(told.newest(120, 120), fourth);
    assert_eq!(told.newest(130, 130), fifth, "an hour after the fetch");
}

/// Break: tell the time of a fetch by when its pass began.
#[test]
fn a_push_during_a_long_pass_has_main_fetched_at_the_next_look() {
    let mut told = Told::new();
    told.push(0, "other");
    told.newest(0, 5);
    let second = Desk::merged(&told.origin, 4);
    told.push(8, "trunk");
    assert_eq!(told.newest(10, 30), second);
}

/// Break: tell the time of a fetch by its end.
#[test]
fn a_push_while_main_is_fetched_has_it_fetched_at_the_next_look() {
    let mut told = Told::new();
    told.push(0, "other");
    told.pace.store(1, Ordering::Relaxed);
    told.newest(0, 5);
    let second = Desk::merged(&told.origin, 4);
    told.push(5, "trunk");
    assert_eq!(told.newest(10, 10), second);
}

/// Breaks: take the fetch of a branch for its place in the copy; or that of one branch for another's.
#[test]
fn a_main_branch_that_the_copy_let_go_is_fetched_again() {
    let mut told = Told::new();
    told.push(0, "other");
    let first = told.newest(0, 5);
    let copy = told.duty.mirrors.of(&told.desk.repo).git_dir().to_owned();
    copy.run(&["update-ref", "-d", "refs/heads/trunk"]);
    assert_eq!(told.newest(10, 15), first);
    told.origin.run(&["branch", "-m", "trunk", "next"]);
    // The copy knows the other branch from before.
    copy.run(&["update-ref", "refs/heads/next", first.as_str()]);
    let second = Desk::merged(&told.origin, 4);
    told.duty
        .mains
        .keep(told.desk.repo.clone(), "next".to_owned(), Desk::at(20));
    assert_eq!(told.newest(20, 25), second);
}

/// Breaks: let go of what the opening of a review brought, as main is fetched alone, and its reader finds the commit no more; or
/// take open requests that are not known, as after a start of the daemon, for none.
#[test]
fn the_head_of_an_open_request_stays_as_main_is_fetched() {
    let mut told = Told::new();
    let head = Desk::head(&told.origin, 2);
    told.desk.settle(&head);
    told.duty.reviewed = Arc::new(Open(vec![told.desk.request(&head)]));
    told.newest(0, 0);
    let copy = told.duty.mirrors.of(&told.desk.repo);
    assert!(copy.adds(&[&head]).expect("the head"));
    let second = Desk::merged(&told.origin, 4);
    assert_eq!(told.newest(10, 10), second);
    let copy = told.duty.mirrors.of(&told.desk.repo).git_dir().to_owned();
    let held = || copy.run(&["for-each-ref"]);
    assert!(held().contains(head.as_str()), "{}", held());

    told.duty.reviewed = Arc::new(Unread(Some(told.desk.repo.clone())));
    let third = Desk::merged(&told.origin, 5);
    assert_eq!(told.newest(20, 20), third);
    assert!(held().contains(head.as_str()), "{}", held());
}

/// The open requests are not known, as after a start of the daemon. Break: read the commit that the copy kept under the old name
/// for the newest one, until that name is asked for again.
#[test]
fn a_main_branch_that_was_renamed_is_read_by_its_new_name() {
    let mut told = Told::new();
    told.duty.reviewed = Arc::new(Unread(Some(told.desk.repo.clone())));
    told.newest(0, 0);
    told.origin.run(&["branch", "-m", "trunk", "next"]);
    let second = Desk::merged(&told.origin, 4);
    let old = told.duty.pass(&mut KeepsNothing, Desk::at(10));
    assert!(old.is_err(), "the old name is gone");
    told.duty
        .mains
        .keep(told.desk.repo.clone(), "next".to_owned(), Desk::at(20));
    assert_eq!(told.newest(20, 20), second);
}

/// GitHub tells of no push to it. Break: take the events of other repositories for its own.
#[test]
fn the_main_branch_of_a_repository_on_this_computer_is_fetched_at_each_look() {
    let desk = Desk::new();
    let (place, checkout, main) = desk.shop();
    checkout.run(&["checkout", "--quiet", "-b", "brakes"]);
    let head = Desk::merged(&checkout, 2);
    checkout.run(&["checkout", "--quiet", "trunk"]);
    let carry = desk.carry(|| Duration::ZERO);
    Hears::hear(&*carry, &Desk::delivered("o/r", "other"));
    let mut duty = CallersIndex {
        carry,
        ..desk.duty_here(&place, vec![Desk::change(&place, &main, &head)])
    };
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let second = Desk::merged(&checkout, 3);
    duty.pass(&mut KeepsNothing, Desk::at(10)).expect("a pass");
    let shelf = Shelf::of(desk.state.path(), &place.repo);
    let newest = shelf.main().expect("a look");
    assert_eq!(newest, Some(second));
}

/// Breaks: end each pass at an index that was cut short or altered, so that its commit is never read again; or answer whoever
/// asks by it with an error for good.
#[test]
fn a_damaged_index_is_made_anew() {
    // So large that its first line still reads from the half.
    let items: Vec<_> = (0..9000_u64)
        .map(|n| {
            let name = n.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            format!(
                r#"{{"name":"f{name:x}","at":{{"file":"src/lib.rs","line":{n}}},"first":{n},"last":{n},"what":"function","test":false,"entry":null,"tested":false,"callers":[]}}"#
            )
        })
        .collect();
    let altered = |index: &mut Vec<u8>, place: Range<usize>| {
        index[place].iter_mut().for_each(|byte| *byte ^= 0xff);
    };
    for part in [
        "empty",
        "its first half",
        "another beginning",
        "another first line",
        "another middle",
        "zeros",
    ] {
        let desk = Desk::new();
        let (origin, main) = desk.main_of("o/r");
        desk.project(&["o/r"]);
        desk.compiler.set(|given| given.items = items.join(","));
        let head = Desk::commit("b");
        desk.settle(&head);
        let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
        duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
        assert_eq!(desk.compiler.asked().len(), 1);

        let folder = desk.state.path().join("indexes/o/r");
        let file = fs::read_dir(folder)
            .expect("the folder")
            .map(|file| file.expect("a file").path())
            .find(|file| file.to_string_lossy().contains(main.as_str()))
            .expect("an index");
        let mut index = fs::read(&file).expect("read");
        let half = index.len() / 2;
        match part {
            "empty" => index.clear(),
            "its first half" => index.truncate(half),
            "another beginning" => altered(&mut index, 0..4),
            "another first line" => altered(&mut index, 40..60),
            "another middle" => altered(&mut index, half..half + 40),
            _ => index.fill(0),
        }
        fs::write(&file, index).expect("written");
        let shelf = desk.shelf();
        let asked = Asked {
            clone: &origin,
            base: main.clone(),
            head: main,
        };
        let answer = || {
            shelf
                .reaches(&asked, &System::default())
                .expect("an answer")
        };
        assert!(matches!(answer(), Answer::NoIndex { .. }), "{part}");
        duty.pass(&mut KeepsNothing, Desk::at(60)).expect("a pass");
        assert_eq!(desk.compiler.asked().len(), 2, "{part}: it is read again");
        assert!(matches!(answer(), Answer::Reaches(_)), "{part}");
        duty.pass(&mut KeepsNothing, Desk::at(120)).expect("a pass");
        assert_eq!(desk.compiler.asked().len(), 2, "{part}: once");
    }
}

/// Breaks: compile beside the queue's runs at once; or never while some go on.
#[test]
fn a_build_waits_an_hour_for_the_queue() {
    let desk = Desk::new();
    desk.main_of("o/r");
    desk.project(&["o/r"]);
    desk.compiler.set(|given| given.busy = true);
    desk.settle(&Desk::commit("c"));
    let mut duty = desk.duty(FakeGitHub::new(), &[Desk::commit("b")]);
    for (minutes, asked) in [(0, 0), (30, 0), (59, 0), (60, 1)] {
        // The request's own head is at no repository, so its traces fail.
        let _ = duty.pass(&mut KeepsNothing, Desk::at(minutes));
        assert_eq!(desk.compiler.asked().len(), asked, "after {minutes}");
    }
}

/// Breaks: have a build on another machine wait for this one's runs; or take one of a repository with submodules, which this
/// machine makes, for such a one.
#[test]
fn a_build_elsewhere_waits_for_no_run_here() {
    let there = ReadBy {
        target: Some("x86_64-unknown-linux-gnu".to_owned()),
        ..ReadBy::default()
    };
    for (has_submodule, asked) in [(false, 1), (true, 0)] {
        let desk = Desk::new();
        let (origin, main) = desk.main_of("o/r");
        if has_submodule {
            let info = format!("160000,{main},lib");
            origin.run(&["update-index", "--add", "--cacheinfo", &info]);
            origin.run(&["commit", "-q", "-m", "a library"]);
        }
        desk.project(&["o/r"]);
        desk.compiler.set(|given| {
            given.busy = true;
            given.settings = Some(there.clone());
        });
        desk.settle(&Desk::commit("c"));
        let mut duty = desk.duty(FakeGitHub::new(), &[Desk::commit("b")]);
        for minutes in [0, 10] {
            // The request's own head is at no repository, so its traces fail.
            let _ = duty.pass(&mut KeepsNothing, Desk::at(minutes));
        }
        assert_eq!(desk.compiler.asked().len(), asked, "{has_submodule}");
        let target = desk.shelf().read_by().target.clone();
        assert_eq!(target.is_none(), has_submodule);
    }
}

/// Break: count the wait of a commit that needs no build any more for the next one, which then goes beside the queue.
#[test]
fn a_wait_ends_with_the_need_for_its_build() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    desk.compiler.set(|given| given.busy = true);
    let head = Desk::commit("b");
    desk.settle(&head);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let mut asked = |minutes| {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        desk.compiler.asked().len()
    };
    assert_eq!(asked(0), 0);
    let index = Index::read(Desk::index(&first, "").as_bytes()).expect("an index");
    desk.shelf().keep(&index, None).expect("kept");
    assert_eq!(asked(10), 0);
    Desk::merged(&origin, 2);
    for (minutes, builds) in [(70, 0), (129, 0), (130, 1)] {
        assert_eq!(asked(minutes), builds, "after {minutes}");
    }
}

/// Break: let the commit that mends main wait out the hour of the one that broke it.
#[test]
fn a_newer_commit_is_compiled_within_the_hour_of_a_failed_one() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::commit("b");
    desk.settle(&head);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    desk.compiler
        .set(|given| given.refuses = Some("error: no".to_owned()));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    desk.compiler.set(|given| given.refuses = None);
    let mended = Desk::merged(&origin, 2);
    duty.pass(&mut KeepsNothing, Desk::at(10)).expect("a pass");
    assert!(desk.shelf().holds(&mended).expect("a look"));
}

/// Breaks: trace a head by the index of main; or fetch at each pass for one that has no index.
#[test]
fn a_head_without_an_index_has_no_traces_and_is_not_fetched() {
    let desk = Desk::new();
    let (origin, head) = desk.head_beside_main();

    desk.compiler
        .set(|given| given.refuses = Some("error: no".to_owned()));
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    assert!(desk.traces().read(&head).expect("a look").is_none());
    fs::rename(&origin, origin.with_extension("away")).expect("moved");
    duty.pass(&mut KeepsNothing, Desk::at(1))
        .expect("nothing is fetched again");
}

/// Requests that nobody read yet, as after the start of the daemon.
pub(crate) struct Unread(pub(crate) Option<Repo>);

impl Reviewed for Unread {
    /// The one that it is told of.
    fn repositories(&self) -> BTreeSet<Repo> {
        self.0.iter().cloned().collect()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        None
    }
}

/// Requests at whose look the daemon dies.
struct Dies;

impl Reviewed for Dies {
    fn repositories(&self) -> BTreeSet<Repo> {
        BTreeSet::new()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        panic!("the daemon dies")
    }
}

/// Breaks: leave what the builds of a repository out of work left; or remove any before the open requests are known.
#[test]
fn builds_are_kept_for_the_repositories_in_work_alone() {
    let desk = Desk::new();
    desk.main_of("o/r");
    let head = Desk::commit("b");
    desk.settle(&head);
    let kept = || desk.compiler.0.lock().expect("it").kept.clone();
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    // The daemon starts with no repository, and reads the requests of each later.
    let known = mem::replace(&mut duty.reviewed, Arc::new(Open(Vec::new())));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    assert_eq!(kept(), None);
    duty.reviewed = Arc::new(Unread(Some(desk.repo.clone())));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    assert_eq!(kept(), None);
    duty.reviewed = known;
    duty.pass(&mut KeepsNothing, Desk::at(1)).expect("a pass");
    assert_eq!(
        kept(),
        Some([(desk.repo.clone(), Some([Place::Request(7)].into()))].into())
    );
}

/// The requests of `o/r` are read, and those of `o/unread` not.
struct UnreadBeside(Open);

impl Reviewed for UnreadBeside {
    fn repositories(&self) -> BTreeSet<Repo> {
        let mut repos = self.0.repositories();
        repos.insert("o/unread".parse().expect("a repository"));
        repos
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        let read = self.0.repositories().contains(repo);
        read.then(|| self.0.under_review(repo)).flatten()
    }
}

/// Breaks: keep what the closed requests of every repository left while those of one are not known; or take that one for out
/// of work.
#[test]
fn a_repository_whose_requests_are_not_known_keeps_no_other_s_builds() {
    let desk = Desk::new();
    desk.main_of("o/r");
    let head = Desk::commit("b");
    desk.settle(&head);
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    let ours = UnderReview {
        branch: Some("mend".to_owned()),
        ..desk.request(&head)
    };
    duty.reviewed = Arc::new(UnreadBeside(Open(vec![ours])));
    // The other one's main branch is at no repository.
    let _ = duty.pass(&mut KeepsNothing, Desk::at(0));
    let kept = desk.compiler.0.lock().expect("it").kept.clone();
    let unread = "o/unread".parse().expect("a repository");
    let folder = Place::Branch(BranchFolder::of("mend"));
    let known = (desk.repo, Some([folder].into()));
    assert_eq!(kept, Some([known, (unread, None)].into()));
}

/// Breaks: try a commit again that itself gives none, a day later too; leave it alone after a cause that may pass, or try it
/// before an hour went; keep the reason once an index is there; or call the pass failed, which a lead would hear of.
#[test]
fn a_commit_that_does_not_compile_is_told_and_tried_once() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::commit("b");
    desk.settle(&head);
    desk.compiler
        .set(|given| given.refuses = Some("error: no".to_owned()));
    let day = 24 * 60;
    for (minutes, may_pass, asked) in [
        (0, true, 1),
        (59, true, 1),
        (60, false, 2),
        (day, false, 2),
        (2 * day, false, 2),
    ] {
        desk.compiler.set(|given| given.may_pass = may_pass);
        // Each after a start of the daemon.
        let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        assert_eq!(desk.compiler.asked().len(), asked, "after {minutes}");
        let why = desk.missing().expect("a reason");
        assert!(why.starts_with("error: no"), "{why}");
        assert_eq!(why.contains("the next try is at"), asked == 1, "{why}");
    }
    desk.compiler.set(|given| given.refuses = None);
    Desk::merged(&origin, 2);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    duty.pass(&mut KeepsNothing, Desk::at(3 * day))
        .expect("a pass");
    assert_eq!(desk.missing(), None);
}

/// Breaks: try a commit each hour for ever whose build ends for something that may pass; wait no longer after each try; or
/// end without a word of how often it was tried.
#[test]
fn a_commit_is_tried_five_times_with_growing_waits() {
    let desk = Desk::new();
    desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::commit("b");
    desk.settle(&head);
    desk.compiler.set(|given| {
        given.refuses = Some("error: no package".to_owned());
        given.may_pass = true;
    });
    for (hours, asked) in [
        (0, 1),
        (1, 2),
        (2, 2),
        (3, 3),
        (6, 3),
        (7, 4),
        (14, 4),
        (15, 5),
        (200, 5),
    ] {
        // Each after a start of the daemon.
        let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
        duty.pass(&mut KeepsNothing, Desk::at(hours * 60))
            .expect("a pass");
        assert_eq!(desk.compiler.asked().len(), asked, "after {hours} hours");
        let why = desk.missing().expect("a reason");
        assert_eq!(why.contains("the next try is at"), asked < 5, "{why}");
        assert_eq!(why.contains("it was tried 5 times"), asked == 5, "{why}");
    }
}

/// Breaks: leave a lost head to its hour though another one of its repository was read since; try it again with none read; or
/// read the draft's again before that of the ready request.
#[test]
fn a_lost_head_is_read_again_once_another_reading_ends_well() {
    let desk = Desk::new();
    let [ready, draft] = desk.two_heads();
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    let mut pass = |open: &[&UnderReview], minutes| {
        let before = desk.compiler.asked().len();
        duty.reviewed = Arc::new(Open(open.iter().copied().cloned().collect()));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        let asked = desk.compiler.asked().split_off(before).into_iter();
        asked.map(|(_, commit)| commit).collect::<Vec<_>>()
    };
    let [one, two] = [&ready.head, &draft.head].map(ToString::to_string);
    desk.compiler.loses(&[&ready.head, &draft.head]);
    assert_eq!(pass(&[&ready, &draft], 0), [one.clone(), two.clone()]);
    assert!(pass(&[&ready, &draft], 10).is_empty(), "nothing was read");
    desk.shelf().ended_well().expect("kept");
    desk.compiler.loses(&[&ready.head]);
    let again = [one.clone(), two, one];
    assert_eq!(pass(&[&ready, &draft], 20), again, "the draft's ends well");
    assert!(pass(&[&ready, &draft], 30).is_empty(), "none since");
    desk.compiler.loses(&[]);
    // Its hour stays as it was.
    assert_eq!(pass(&[&ready, &draft], 60).len(), 1);
}

/// Breaks: leave a lost head to its hour though the settings changed; take the first look at them for a change; or try one again
/// whose commit may be the cause.
#[test]
fn a_lost_head_is_read_again_once_the_settings_change() {
    let sum = |byte: u8| Some(Sum::from([byte; 32]));
    for (is_lost, asked) in [(true, 2), (false, 1)] {
        let desk = Desk::new();
        let (_, head) = desk.head_beside_main();
        match is_lost {
            true => desk.compiler.loses(&[&head]),
            false => desk.compiler.lacks_at(&head, "a folder is not there"),
        }
        desk.compiler.says(Some(ReadBy::default()));
        // Each after a start of the daemon.
        for (minutes, settings, asked) in [
            (0, None, 1),
            (1, sum(1), 1),
            (2, sum(1), 1),
            (3, sum(2), asked),
            (4, None, asked),
            (5, sum(2), asked),
        ] {
            desk.compiler.set(|given| given.sum = settings);
            let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
            duty.pass(&mut KeepsNothing, Desk::at(minutes))
                .expect("a pass");
            assert_eq!(desk.compiler.asked().len(), asked, "after {minutes}");
        }
    }
}

/// Breaks: read a commit again and again that loses the machine each time; take a try before its time for one of the five, or wait
/// longer after it; or leave a commit that was given up, once the cause is gone.
#[test]
fn tries_before_their_time_leave_the_timed_ones() {
    let often = [
        (0, false, 1),
        (59, false, 1),
        (60, false, 2),
        (61, true, 3),
        (62, true, 4),
        (63, true, 5),
        (64, true, 6),
        (65, true, 7),
        (66, true, 7),
        (180, false, 8),
        (420, false, 9),
        (900, false, 10),
        (901, true, 10),
    ];
    let given_up = [
        (0, false, 1),
        (60, false, 2),
        (180, false, 3),
        (420, false, 4),
        (900, false, 5),
        (5_000, false, 5),
        (5_001, true, 6),
    ];
    for tries in [&often[..], &given_up] {
        let desk = Desk::new();
        let (_, head) = desk.head_beside_main();
        desk.compiler.loses(&[&head]);
        let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
        for &(minutes, is_mended, asked) in tries {
            if is_mended {
                desk.shelf().ended_well().expect("kept");
            }
            duty.pass(&mut KeepsNothing, Desk::at(minutes))
                .expect("a pass");
            assert_eq!(desk.compiler.asked().len(), asked, "after {minutes}");
        }
        let why = desk.shelf().why(&head).expect("a look").expect("a reason");
        assert!(why.to_string().contains("it was tried 5 times"), "{why}");
    }
}

/// Breaks: take a reading for a good one whose code was lost on the way, which frees the others; throw its index away; or leave it
/// to its hour though the cause is gone.
#[test]
fn an_index_whose_code_was_lost_is_made_again_once_the_cause_is_gone() {
    let desk = Desk::new();
    let (_, head) = desk.head_beside_main();
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    desk.compiler.set(|given| given.cuts = true);
    for (minutes, asked, gaps) in [(0, 1, 1), (1, 1, 1), (2, 2, 0), (3, 2, 0)] {
        if minutes == 2 {
            assert_eq!(desk.shelf().conditions().expect("a look").mended, None);
            desk.shelf().ended_well().expect("kept");
            desk.compiler.set(|given| given.cuts = false);
        }
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        assert_eq!(desk.compiler.asked().len(), asked, "after {minutes}");
        let traces = desk.traces().read(&head).expect("a look");
        assert_eq!(traces.expect("traces").gaps.len(), gaps, "after {minutes}");
    }
}

/// Breaks: keep an index for good that lacks what another try may give; try it before an hour went; throw it away where that
/// try gives nothing; go on after one that gave all; or leave the request with the traces of the first.
#[test]
fn an_index_that_lacks_a_part_serves_and_is_made_again() {
    let desk = Desk::new();
    let (_, head) = desk.head_beside_main();
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    desk.compiler.set(|given| given.may_pass = true);
    let no = "error: no";
    for (minutes, refuses, lacks, asked, gaps) in [
        (0, None, true, 1, 1),
        (59, None, false, 1, 1),
        (60, Some(no), false, 2, 1),
        (179, None, false, 2, 1),
        (180, None, false, 3, 0),
        (24 * 60, None, true, 3, 0),
    ] {
        desk.compiler.set(|given| {
            given.refuses = refuses.map(str::to_owned);
            given.lacks = lacks;
        });
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        assert_eq!(desk.compiler.asked().len(), asked, "after {minutes}");
        assert!(desk.shelf().holds(&head).expect("a look"));
        let traces = desk.traces().read(&head).expect("a look");
        let traces = traces.expect("traces");
        assert_eq!(traces.gaps.len(), gaps, "after {minutes}");
    }
}

/// Breaks: leave a part out for good that a setting mended; or build a commit that changes neither code nor a setting.
#[test]
fn a_setting_counts_where_main_s_index_lacks_a_part() {
    for (file, lacks, asked) in [
        ("Cargo.toml", true, 1),
        ("README.md", true, 0),
        ("Cargo.toml", false, 0),
    ] {
        let desk = Desk::new();
        let (origin, main) = desk.main_of("o/r");
        desk.project(&["o/r"]);
        let head = Desk::commit("b");
        desk.settle(&head);
        let unread = if lacks { r#""No Rust":"error""# } else { "" };
        let index = format!(r#"{{"commit":"{main}","items":[],"unread":{{{unread}}}}}"#);
        let index = Index::read(index.as_bytes()).expect("an index");
        desk.shelf().keep(&index, None).expect("kept");
        fs::write(origin.join(file), "# changed\n").expect("written");
        origin.commit_all("no code");
        let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
        duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
        assert_eq!(desk.compiler.asked().len(), asked, "{file}, {lacks}");
    }
}

/// Breaks: leave main's index without a part though no code merged since; or build a commit without code for it before its
/// hour.
#[test]
fn main_s_index_that_lacks_a_part_is_made_again() {
    let desk = Desk::new();
    let (_, main) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::commit("b");
    desk.settle(&head);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    for (minutes, lacks, asked) in [
        (0, true, 1),
        (50, false, 1),
        (60, false, 2),
        (120, false, 2),
    ] {
        desk.compiler.set(|given| given.lacks = lacks);
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        assert_eq!(desk.compiler.asked().len(), asked, "after {minutes}");
        assert!(desk.shelf().holds(&main).expect("a look"));
    }
}

/// The request's branch began at a commit that gives no index. Breaks: build that commit again for each later head; leave
/// it alone where its cause may pass, since the head has its index; or build the head again with it.
#[test]
fn the_commit_that_a_branch_began_from_is_read_once_as_any_other() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::head(&origin, 2);
    let main = Desk::merged(&origin, 3);
    let index = Index::read(Desk::index(&main, "").as_bytes()).expect("an index");
    desk.shelf().keep(&index, None).expect("kept");
    desk.compiler.set(|given| {
        given.refuses = Some("error: no".to_owned());
        given.refused = Some(first.clone());
        given.may_pass = true;
    });
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let mut pass = |head: &Sha, minutes| {
        duty.reviewed = Arc::new(Open(vec![desk.request(head)]));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        let asked = desk.compiler.asked().into_iter();
        asked.map(|(_, commit)| commit).collect::<Vec<_>>()
    };
    let [first, whole] = [&first, &head].map(ToString::to_string);
    assert_eq!(pass(&head, 0), [first.clone(), whole.clone()]);
    assert_eq!(pass(&head, 59).len(), 2, "within the hour");
    desk.compiler.set(|given| given.may_pass = false);
    let again = [first.clone(), whole, first];
    assert_eq!(pass(&head, 60), again);
    assert_eq!(pass(&head, 200).len(), 3, "it gives none for good");
    let next = Desk::head(&origin, 4);
    assert_eq!(pass(&next, 201).last(), Some(&next.to_string()));
    assert_eq!(desk.compiler.asked().len(), 4, "the next head alone");
}

/// Breaks: have the compiler try a commit without a workspace of cargo, or tell a reviewer of code in another language as of
/// a fault; or leave the repository alone once a workspace came, with a lock file or without one.
#[test]
fn a_commit_without_a_workspace_is_not_compiled() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::commit("b");
    desk.settle(&head);
    // A run of the queue keeps a build waiting, and no answer that needs none.
    desk.compiler.set(|given| given.busy = true);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let mut pass = |minutes| {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass")
    };
    for file in ["Cargo.toml", "Cargo.lock"] {
        fs::remove_file(origin.join(file)).expect("gone");
    }
    Desk::merged(&origin, 2);
    pass(0);
    desk.compiler.set(|given| given.busy = false);
    let why = |commit: &Sha| desk.shelf().why(commit).expect("a look");
    let nobody_s = Desk::commit("c");
    assert_eq!(why(&nobody_s), Some(Why::NoCode), "of all its commits");
    assert_eq!(desk.compiler.asked(), []);
    for (nth, file, minutes) in [(3, "Cargo.toml", 10), (4, "Cargo.lock", 20)] {
        fs::write(origin.join(file), "").expect("written");
        let whole = Desk::merged(&origin, nth);
        pass(minutes);
        let asked = desk.compiler.asked();
        let last = asked.last().map(|(_, commit)| commit.clone());
        assert_eq!(last, Some(whole.to_string()), "{file}");
    }
    assert_eq!(desk.missing(), None);
}

/// Breaks: compile a head whose request changes a text or the version of a dependency alone, or the commit that it began from;
/// say nothing of why it has no index; look at it at each pass; or leave the next head alone, which changes code.
#[test]
fn a_head_that_changes_no_code_is_not_compiled() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::texts(&origin, "wider");
    let main = Desk::merged(&origin, 3);
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    let mut pass = |head: &Sha, minutes| {
        duty.reviewed = Arc::new(Open(vec![desk.request(head)]));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        let asked = desk.compiler.asked().into_iter();
        asked.map(|(_, commit)| commit).collect::<Vec<_>>()
    };
    assert_eq!(pass(&head, 0), [main.to_string()], "not even {first}");
    let why = desk.shelf().why(&head).expect("a look");
    assert_eq!(why, Some(Why::Untouched));
    assert!(desk.traces().read(&head).expect("a look").is_none());

    fs::rename(&origin, origin.with_extension("away")).expect("moved");
    assert_eq!(pass(&head, 1).len(), 1, "nothing is fetched again");
    fs::rename(origin.with_extension("away"), &origin).expect("moved");
    let next = Desk::head(&origin, 2);
    assert_eq!(pass(&next, 2), [&main, &next].map(ToString::to_string));
}

/// The head names more paths than are read of a change. Break: take that for a head that touches no code.
#[test]
fn a_head_whose_changes_git_does_not_tell_is_compiled() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let tree_of = |mode: &str, names: &[String], id: &str| {
        let id: Vec<u8> = id
            .as_bytes()
            .chunks(2)
            .map(|two| {
                let two = str::from_utf8(two).expect("letters");
                u8::from_str_radix(two, 16).expect("a byte")
            })
            .collect();
        let entry = |name: &String| [format!("{mode} {name}\0").as_bytes(), &id].concat();
        fs::write(
            origin.join(".git/tree"),
            names.iter().flat_map(entry).collect::<Vec<u8>>(),
        )
        .expect("written");
        origin.run(&["hash-object", "-w", "-t", "tree", ".git/tree"])
    };
    let blob = origin.run(&["hash-object", "-w", "src/lib.rs"]);
    let files: Vec<String> = (100..200)
        .map(|n| format!("{n}{}", "a".repeat(4000)))
        .collect();
    let folders: Vec<String> = (100..150).map(|n| n.to_string()).collect();
    let tree = tree_of("40000", &folders, &tree_of("100644", &files, &blob));
    let head = origin.run(&["commit-tree", &tree, "-p", "trunk", "-m", "long"]);
    origin.run(&["update-ref", "refs/pull/7/head", &head]);

    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    let request = desk.request(&head.parse().expect("a commit"));
    duty.reviewed = Arc::new(Open(vec![request]));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let asked = desk.compiler.asked();
    assert!(asked.iter().any(|(_, commit)| *commit == head), "{asked:?}");
}

/// Breaks: compile main for a text or for the version of a dependency; leave it alone for good, and a request with code has
/// nothing to be compared with; or leave it alone though code changed before the last commit.
#[test]
fn main_is_compiled_for_code_or_once_a_request_with_code_needs_it() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let rests = Desk::commit("b");
    desk.settle(&rests);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&rests));
    let mut pass = |head: &Sha, minutes| {
        duty.reviewed = Arc::new(Open(vec![desk.request(head)]));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        let asked = desk.compiler.asked().into_iter();
        asked.map(|(_, commit)| commit).collect::<Vec<_>>()
    };
    let mut all = vec![first.to_string()];
    assert_eq!(pass(&rests, 0), all);
    let texts = Desk::texts(&origin, "trunk");
    assert_eq!(pass(&rests, 10), all, "a text and a version");
    assert_eq!(desk.missing(), None);

    let head = Desk::head(&origin, 2);
    all.extend([&texts, &head].map(ToString::to_string));
    assert_eq!(pass(&head, 11), all, "a request with code begins there");

    let code = Desk::merged(&origin, 3);
    let last = Desk::texts(&origin, "trunk");
    all.push(last.to_string());
    assert_eq!(pass(&head, 20), all, "code came before {last}, in {code}");
}

/// Breaks: leave a repository without Rust alone; or take scripts beside a `Cargo.toml` without a lock file for nothing.
#[test]
fn a_repository_of_scripts_is_read_with_rust_beside_them_or_not() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::commit("b");
    desk.settle(&head);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    fs::remove_file(origin.join("Cargo.lock")).expect("gone");
    for file in ["package.json", "page.js"] {
        fs::write(origin.join(file), "").expect("written");
    }
    let unlocked = Desk::merged(&origin, 2);
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    fs::remove_file(origin.join("Cargo.toml")).expect("gone");
    let alone = Desk::merged(&origin, 3);
    duty.pass(&mut KeepsNothing, Desk::at(10)).expect("a pass");
    assert_eq!(
        desk.compiler.asked(),
        [unlocked, alone].map(|commit| ("o/r".to_owned(), commit.to_string()))
    );
}

/// Breaks: ask for a project of the settings before a request is built, or before main is; or fail without the file of them.
#[test]
fn an_open_request_is_built_in_a_repository_that_no_setting_names() {
    let desk = Desk::new();
    let (origin, main) = desk.main_of("o/r");
    let head = Desk::head(&origin, 2);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let made = |commit: &Sha| ("o/r".to_owned(), commit.to_string());
    assert_eq!(desk.compiler.asked(), [made(&main), made(&head)]);
}

/// Breaks: trace it by the index of main; or leave it to the pass after that of its build.
#[test]
fn a_request_is_traced_by_the_index_of_its_head() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let size = r#"{"name":"size","at":{"file":"src/lib.rs","line":1},"first":1,"last":3,"what":"function","test":false,
        "entry":["command","fit"],"tested":true,"callers":[]}"#;
    desk.compiler.set(|given| given.items = size.to_owned());
    let head = Desk::head(&origin, 2);

    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let traces = desk
        .traces()
        .newest()
        .expect("a look")
        .expect("they are kept");
    assert_eq!((&traces.head, &traces.index), (&head, &head));
    assert_eq!(traces.count("size"), Count::All(1));
}

/// The branch leaves main at a commit that has no index. Breaks: build the head in main's folder, or before the commit where
/// its branch began; build either behind all else, though the author waits; build it again; or wait for the queue.
#[test]
fn a_head_is_built_once_in_the_folder_of_its_request() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::head(&origin, 2);
    let main = Desk::merged(&origin, 3);
    let index = Index::read(Desk::index(&main, "").as_bytes()).expect("an index");
    desk.shelf().keep(&index, None).expect("kept");
    desk.compiler.set(|given| given.busy = true);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    for minutes in [0, 1] {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
    }
    let made = |commit: &Sha| ("o/r".to_owned(), commit.to_string());
    assert_eq!(desk.compiler.asked(), [made(&first), made(&head)]);
    let places = desk.compiler.places();
    assert_eq!(places, [Place::Main, Place::Request(7)]);

    let next = Desk::head(&origin, 4);
    duty.reviewed = Arc::new(Open(vec![desk.request(&next)]));
    duty.pass(&mut KeepsNothing, Desk::at(2)).expect("a pass");
    let shelf = desk.shelf();
    assert!(shelf.holds(&next).expect("a look"));
    let note = shelf.note(&next).expect("a look").expect("it is read");
    assert_eq!(note.base, Some(main), "what it is compared with");
}

/// The index of a head tells nothing without that of the commit it is compared with. Breaks: go on with the head once a push
/// cut the build of that commit off; leave both to the next pass; or pass over a head that has its own index alone.
#[test]
fn a_head_whose_base_was_cut_off_is_built_with_it_in_the_same_pass() {
    for is_read in [false, true] {
        let desk = Desk::new();
        let (origin, first) = desk.main_of("o/r");
        desk.project(&["o/r"]);
        let head = Desk::head(&origin, 2);
        let main = Desk::merged(&origin, 3);
        let index =
            |commit| Index::read(Desk::index(commit, "").as_bytes()).expect("an index");
        desk.shelf().keep(&index(&main), None).expect("kept");
        if is_read {
            let shelf = desk.shelf();
            shelf.keep(&index(&head), Some(&first)).expect("kept");
        }
        desk.compiler.set(|given| given.stops_main = true);
        let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
        duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
        let asked = desk.compiler.asked();
        let built: Vec<_> = asked.iter().map(|(_, commit)| &**commit).collect();
        let due = [&first, &first, &head].map(Sha::as_str);
        assert_eq!(built, due[..if is_read { 2 } else { 3 }]);
        assert!(desk.shelf().holds(&first).expect("a look"));
    }
}

/// Break: build the head of a request in another folder than the push of its branch did, which compiles all of it again.
#[test]
fn a_request_of_ours_is_built_in_the_folder_of_its_branch() {
    let desk = Desk::new();
    let (_, head) = desk.head_beside_main();
    let request = UnderReview {
        branch: Some("mend".to_owned()),
        ..desk.request(&head)
    };
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Open(vec![request]));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let place = Place::Branch(BranchFolder::of("mend"));
    assert_eq!(desk.compiler.places(), [place]);
}

/// Break: take a build of the main branch that a push stopped for one that was made, and leave the commit without an index
/// until the next look at the branch.
#[test]
fn a_build_of_main_that_a_push_stopped_begins_again_at_the_next_pass() {
    let desk = Desk::new();
    let (_, main) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    desk.compiler.set(|given| given.stops_main = true);
    let head = Desk::commit("b");
    desk.settle(&head);
    let mut duty = desk.duty(FakeGitHub::new(), &[head]);
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    assert_eq!(desk.compiler.asked().len(), 1);
    assert!(!desk.shelf().holds(&main).expect("a look"));
    duty.pass(&mut KeepsNothing, Desk::at(1)).expect("a pass");
    assert!(desk.shelf().holds(&main).expect("a look"));
    assert_eq!(desk.compiler.asked().len(), 2);
}

/// Break: ring nothing after a build that failed, and a draft in line waits on for its end.
#[test]
fn the_end_of_a_head_s_build_rings_whether_or_not_it_compiles() {
    for refuses in [None, Some("error: no".to_owned())] {
        let desk = Desk::new();
        let (_, head) = desk.head_beside_main();
        desk.compiler
            .set(|given| given.refuses.clone_from(&refuses));
        let (bell, rung) = Bell::hung();
        let mut news = rung.taken().expect("what waits on it");
        let (_, heard) = IndexNews::of(room(desk.state.path()), bell);
        let mut duty = CallersIndex {
            heard,
            ..desk.duty(FakeGitHub::new(), slice::from_ref(&head))
        };
        duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
        news.wait().expect("it rings");
    }
}

/// Breaks: forget what the compiler said of it; try it again; or take it for a fault of main.
#[test]
fn a_head_that_does_not_compile_keeps_the_reason() {
    let desk = Desk::new();
    let (_, head) = desk.head_beside_main();
    desk.compiler
        .set(|given| given.refuses = Some("error: no".to_owned()));
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    for minutes in [0, 1] {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
    }
    assert_eq!(desk.compiler.asked().len(), 1);
    let why = desk.shelf().why(&head).expect("a look");
    assert_eq!(why, Some(Why::Hindered("error: no".to_owned())));
    assert_eq!(desk.missing(), None);
}

/// The ref of a request moves a moment after its head can be read, and another copy told already where the two part. Break:
/// take that for a sign that this copy holds the head, and the build finds no commit.
#[test]
fn a_head_that_the_copy_lacks_is_built_once_it_came() {
    let desk = Desk::new();
    let (origin, main) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::head(&origin, 2);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let others = Mirrors {
        folder: desk.state.path().join("others"),
        ..duty.mirrors.clone()
    };
    let other = others.of(&desk.repo);
    other
        .fetch(&["trunk".to_owned()].into(), &[7].into())
        .expect("it is fetched");
    let began = other.fork(&main, &head).expect("git tells");
    assert_eq!(began.as_ref(), Some(&main));
    let refers = |commit: &Sha| {
        origin.run(&["update-ref", "refs/pull/7/head", commit.as_str()]);
    };

    refers(&main);
    let lacks = duty.pass(&mut KeepsNothing, Desk::at(0));
    assert!(matches!(lacks, Err(CallersIndexError::NoHead(_, lacked)) if lacked == head));
    let made = |commit: &Sha| ("o/r".to_owned(), commit.to_string());
    assert_eq!(desk.compiler.asked(), [made(&main)]);

    refers(&head);
    duty.pass(&mut KeepsNothing, Desk::at(1)).expect("a pass");
    assert_eq!(desk.compiler.asked(), [made(&main), made(&head)]);
}

/// Breaks: build the head of a stranger's request, or the commit that it is compared with, for it; or keep its folder.
#[test]
fn nothing_of_a_stranger_s_request_is_built() {
    let mut yard = Yard::new();
    // Main went on since the branch began, and nobody read the commit where it did.
    Desk::merged(&yard.origin, 3);
    let ours = yard.request(2, 2);
    let newest = Desk::merged(&yard.origin, 4);
    let index = Index::read(Desk::index(&newest, "").as_bytes()).expect("an index");
    yard.desk.shelf().keep(&index, None).expect("kept");
    let theirs = UnderReview {
        ours: false,
        ..ours.clone()
    };
    for minutes in [0, 60, 10_000] {
        assert_eq!(yard.pass(minutes, slice::from_ref(&theirs)), []);
    }
    let kept = yard.desk.compiler.kept();
    assert_eq!(kept.get(&yard.desk.repo), Some(&Some(BTreeSet::new())));
    // Once a task links it, it is one of ours.
    let both = [Place::Main, Place::Request(2)];
    assert_eq!(yard.pass(10_001, &[ours]), both);
}

/// Requests of ours, each at a head of its own.
struct Yard {
    desk: Desk,
    origin: PathBuf,
    duty: CallersIndex<FakeGitHub>,
}

impl Yard {
    /// One whose main branch is read.
    fn new() -> Yard {
        let desk = Desk::new();
        let (origin, first) = desk.main_of("o/r");
        desk.project(&["o/r"]);
        let index = Index::read(Desk::index(&first, "").as_bytes()).expect("an index");
        desk.shelf().keep(&index, None).expect("kept");
        let duty = desk.duty(FakeGitHub::new(), &[]);
        Yard { desk, origin, duty }
    }

    /// The request `number` at a new head that gives `n`.
    fn request(&self, number: u64, n: u32) -> UnderReview {
        let head = Desk::head(&self.origin, n);
        let at = format!("refs/pull/{number}/head");
        self.origin.run(&["update-ref", &at, head.as_str()]);
        UnderReview {
            name: format!("https://github.com/o/r/pull/{number}")
                .parse()
                .expect("a request"),
            ..self.desk.request(&head)
        }
    }

    /// The places of the builds of a pass with `open`.
    fn pass(&mut self, minutes: u64, open: &[UnderReview]) -> Vec<Place> {
        let before = self.desk.compiler.places().len();
        self.duty.reviewed = Arc::new(Open(open.to_vec()));
        self.duty
            .pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        self.desk.compiler.places().split_off(before)
    }
}

/// Breaks: let the index of a head go that a review was given at while its request is open or shortly after, a push later too;
/// keep it for good; or keep one that nobody judged.
#[test]
fn the_index_of_a_judged_head_outlives_its_request_for_a_while() {
    let mut yard = Yard::new();
    let [judged, pushed, last] = [3, 4, 5].map(|n| {
        let request = yard.request(7, n);
        yard.pass(0, slice::from_ref(&request));
        request
    });
    let judgements = Judgements {
        heads: [judged.head.clone()].into(),
        last: Desk::at(60).into(),
    };
    let of_repo = BTreeMap::from([(7, judgements)]);
    yard.duty.works = Arc::new(Tasks {
        judged: [("o/r".parse().expect("a repository"), of_repo)].into(),
        ..yard.desk.tasks.clone()
    });
    // Too old to stay for nothing.
    let folder = yard.desk.state.path().join("indexes/o/r");
    for file in fs::read_dir(folder).expect("the folder") {
        let file = fs::File::options()
            .write(true)
            .open(file.expect("a file").path());
        let long_ago = SystemTime::now() - Duration::from_secs(200 * 3600);
        file.and_then(|file| file.set_modified(long_ago))
            .expect("set back");
    }
    // A repository without an open request is out of work, and nobody looks at its indexes.
    let other = yard.request(8, 6);
    let mut stay = |minutes, open: &[&UnderReview]| {
        let open: Vec<_> = open.iter().map(|one| (*one).clone()).collect();
        yard.pass(minutes, &open);
        [&judged, &pushed, &last]
            .map(|one| yard.desk.shelf().holds(&one.head).expect("a look"))
    };
    assert_eq!(stay(1000, &[&last, &other]), [true, false, true], "open");
    assert_eq!(stay(179, &[&other]), [true, false, false], "it closed");
    assert_eq!(stay(180, &[&other]), [false; 3], "two hours later");
}

/// Break: ask for the name of a main branch only as a pass begins, and a head of ours waits for the end of all that commands
/// pointed at.
#[test]
fn a_head_of_ours_that_is_known_once_the_first_pass_goes_on_is_built_in_it() {
    let mut yard = Yard::new();
    let open = Open(vec![yard.request(5, 3)]);
    yard.desk.points_at("o/r", &yard.origin);
    let (elsewhere, _) = yard.desk.main_of("z/z");
    yard.desk.points_at("z/z", &elsewhere);
    let compiler = yard.desk.compiler.clone();
    yard.duty.reviewed = Arc::new(NotYetTold(Comes { open, compiler }));
    yard.duty
        .pass(&mut KeepsNothing, Desk::at(0))
        .expect("a pass");
    let places = yard.desk.compiler.places();
    let [first, second] =
        [Left::ByOthers, Left::ByItsStart].map(|left| Place::Pointed { left });
    let ours = Place::Request(5);
    assert_eq!(places, [first, second, ours, first, second]);
}

/// The branch begins at a commit of another branch. Breaks: build that as one of main; or compare the head with nothing.
#[test]
fn no_commit_of_another_branch_is_built_in_main_s_folder() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let below = Desk::head(&origin, 2);
    origin.run(&["branch", "below", below.as_str()]);
    origin.run(&["checkout", "--quiet", "wider"]);
    let head = Desk::merged(&origin, 3);
    origin.run(&["update-ref", "refs/pull/7/head", head.as_str()]);
    origin.run(&["checkout", "--quiet", "trunk"]);
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Open(vec![UnderReview {
        base: ReviewBase::Branch("below".to_owned()),
        ..desk.request(&head)
    }]));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let note = desk.shelf().note(&head).expect("a look");
    assert_eq!(note.expect("it is read").base.as_ref(), Some(&first));
    let made = |commit: &Sha| ("o/r".to_owned(), commit.to_string());
    assert_eq!(desk.compiler.asked(), [made(&first), made(&head)]);
}

/// Break: leave a head alone that touched no code, once its request goes into an older branch and holds the code of main since;
/// keep the branch that it was looked at for of no head, so that each pass looks again.
#[test]
fn a_head_of_texts_is_looked_at_again_once_its_request_goes_into_another_branch() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    origin.run(&["branch", "older", first.as_str()]);
    let main = Desk::merged(&origin, 3);
    origin.run(&["branch", "newer", main.as_str()]);
    let head = Desk::texts(&origin, "wider");
    let (request, shelf) = (desk.request(&head), desk.shelf());
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    let mut pass = |into: &str, minutes| {
        duty.reviewed = Arc::new(Open(vec![UnderReview {
            base: ReviewBase::Branch(into.to_owned()),
            ..request.clone()
        }]));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        let mut asked = desk.compiler.asked().into_iter();
        asked.any(|(_, commit)| commit == head.to_string())
    };
    assert!(!pass("trunk", 0) && !pass("newer", 1), "it touches none");
    fs::rename(&origin, origin.with_extension("away")).expect("moved");
    assert!(!pass("newer", 2), "nothing is fetched again");
    fs::rename(origin.with_extension("away"), &origin).expect("moved");
    assert!(pass("older", 3));
    assert!(shelf.holds(&head).expect("a look"));
    let note = shelf.note(&head).expect("a look").expect("it is read");
    assert_eq!(note.base, Some(first));
}

/// Break: keep that a head touches no code for the last branch alone, and each of two open requests with it is due for ever.
#[test]
fn a_head_of_texts_that_goes_into_two_branches_is_looked_at_once_for_each() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let main = Desk::merged(&origin, 3);
    origin.run(&["branch", "newer", main.as_str()]);
    let head = Desk::texts(&origin, "wider");
    origin.run(&["update-ref", "refs/pull/8/head", head.as_str()]);
    let into = |number: u32, branch: &str| UnderReview {
        name: format!("https://github.com/o/r/pull/{number}")
            .parse()
            .expect("a request"),
        base: ReviewBase::Branch(branch.to_owned()),
        ..desk.request(&head)
    };
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Open(vec![into(7, "trunk"), into(8, "newer")]));
    let mut pass = |minutes| {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
    };
    pass(0);
    let note = desk.shelf().note(&head).expect("a look");
    let note = note.expect("it is looked at");
    for branch in ["trunk", "newer"] {
        assert!(!note.is_untouched_elsewhere(branch), "{branch}: {note:?}");
    }
    assert!(note.is_untouched_elsewhere("older"), "{note:?}");
}

/// Break: compare a request that stands on another one with that one's branch. A text on top of code then has no index, also once
/// the other is merged and the request goes into main.
#[test]
fn a_text_on_a_branch_with_code_is_built_and_stays_read_when_it_goes_into_main() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let below = Desk::head(&origin, 2);
    origin.run(&["branch", "below", below.as_str()]);
    origin.run(&["checkout", "--quiet", "below"]);
    let head = Desk::texts(&origin, "wider");
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    for (minutes, into) in [(0, "below"), (1, "trunk")] {
        duty.reviewed = Arc::new(Open(vec![UnderReview {
            base: ReviewBase::Branch(into.to_owned()),
            ..desk.request(&head)
        }]));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        assert!(desk.shelf().holds(&head).expect("a look"), "{into}");
    }
    let made = |commit: &Sha| ("o/r".to_owned(), commit.to_string());
    assert_eq!(desk.compiler.asked(), [made(&first), made(&head)]);
}

/// Break: end the pass at the first repository that does not answer.
#[test]
fn a_repository_that_does_not_come_keeps_no_other_back() {
    let desk = Desk::new();
    let (_, there) = desk.main_of("p/q");
    desk.project(&["o/r", "p/q"]);
    let request = |repo: &str| UnderReview {
        name: format!("https://github.com/{repo}/pull/7")
            .parse()
            .expect("a request"),
        head: Desk::commit("b"),
        base: ReviewBase::Branch("trunk".to_owned()),
        below: None,
        ours: true,
        branch: None,
        draft: false,
        pushed: None,
    };
    let mut duty = CallersIndex {
        reviewed: Arc::new(Open(vec![request("o/r"), request("p/q")])),
        ..desk.duty(FakeGitHub::new(), &[])
    };
    duty.pass(&mut KeepsNothing, Desk::at(0))
        .expect_err("o/r stands nowhere");
    assert_eq!(
        desk.compiler.asked(),
        [("p/q".to_owned(), there.to_string())]
    );
}

/// Break: fail where the base of a request is gone, as it is once a merge deleted it, in place of comparing with main.
#[test]
fn a_request_whose_base_is_gone_is_compared_with_main() {
    let desk = Desk::new();
    let (_, head) = desk.head_beside_main();
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    let stacked = UnderReview {
        base: ReviewBase::Branch("gone".to_owned()),
        ..desk.request(&head)
    };
    duty.reviewed = Arc::new(Open(vec![stacked]));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let kept = desk
        .shelf()
        .note(&head)
        .expect("a look")
        .expect("it is read");
    assert!(kept.base.is_some(), "a commit of main");
    let traces = TraceShelf::of(desk.state.path(), &desk.pr());
    assert!(traces.read(&head).expect("a look").is_some());
}

/// Two repositories whose main branches have no index, each with one request.
struct Two {
    desk: Desk,
    /// Their main commits.
    mains: [Sha; 2],
    /// Request 7 of `a/b`, a stranger's draft.
    draft: UnderReview,
    /// Request 7 of `p/q`, one of ours.
    ours: UnderReview,
}

impl Two {
    fn new() -> Two {
        let desk = Desk::new();
        let repos = ["a/b", "p/q"];
        let [first, second] = repos.map(|repo| desk.main_of(repo));
        desk.project(&repos);
        let request = |repo: &str, origin: &Path| UnderReview {
            name: format!("https://github.com/{repo}/pull/7")
                .parse()
                .expect("a request"),
            ..desk.request(&Desk::head(origin, 2))
        };
        let draft = UnderReview {
            ours: false,
            draft: true,
            ..request("a/b", &first.0)
        };
        let ours = request("p/q", &second.0);
        for UnderReview { name, head, .. } in [&draft, &ours] {
            Shelf::of(desk.state.path(), name.repo())
                .stranger_s(name.number())
                .keep_untouched(head, None, "trunk".to_owned())
                .expect("kept");
        }
        Two {
            mains: [first.1, second.1],
            desk,
            draft,
            ours,
        }
    }

    /// The repository of each build, and its commit.
    fn asked(&self) -> Vec<(String, String)> {
        self.desk.compiler.asked()
    }
}

/// Break: build the main branch of the first repository by name before the request of the second.
#[test]
fn a_request_goes_before_every_main_branch() {
    let two = Two::new();
    let mut duty = two.desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Open(vec![two.draft.clone(), two.ours.clone()]));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let [first, second] = &two.mains;
    let made = |repo: &str, commit: &Sha| (repo.to_owned(), commit.to_string());
    assert_eq!(
        two.asked(),
        [
            made("p/q", second),
            made("p/q", &two.ours.head),
            made("a/b", first)
        ]
    );
}

/// The main branch of `a/b` that was never read, the head of ours at `p/q` whose index the version before made, and one there
/// that has none.
struct NewVersion {
    queue: Queue,
    open: Vec<UnderReview>,
    fresh: Sha,
}

impl NewVersion {
    fn new() -> NewVersion {
        let mut queue = Queue::new();
        let fresh = queue.draft("p/q", 8, None);
        // The two main branches begin with the same commit.
        let new = queue.two.desk.state.path().join("origin/a/b.git");
        queue.two.mains[0] = Desk::merged(&new, 9);
        let Queue { two, .. } = &queue;
        let shelf = Shelf::of(two.desk.state.path(), two.ours.name.repo());
        let [_, main] = &two.mains;
        for (commit, base) in [(main, None), (&two.ours.head, Some(main))] {
            let index = Index::read(Desk::index(commit, "").as_bytes());
            shelf.keep(&index.expect("an index"), base).expect("kept");
        }
        // The new head took the ref of request 7.
        let origin = two.desk.state.path().join("origin/p/q.git");
        origin.run(&["update-ref", "refs/pull/7/head", two.ours.head.as_str()]);
        NewVersion::made_before(&two.desk, "p/q");
        NewVersion {
            open: vec![two.draft.clone(), two.ours.clone(), fresh.clone()],
            fresh: fresh.head,
            queue,
        }
    }

    /// Has the indexes of `repo` be those that the version before made.
    fn made_before(desk: &Desk, repo: &str) {
        let folder = desk.state.path().join(format!("indexes/{repo}"));
        for file in fs::read_dir(&folder).expect("the folder") {
            let name = file.expect("a file").file_name();
            let name = name.to_str().expect("a name");
            fs::rename(
                folder.join(name),
                folder.join(name.replace(MAKER, "before")),
            )
            .expect("renamed");
        }
    }

    /// What a daemon that starts anew builds: each by its name.
    fn pass(&self) -> Vec<&'static str> {
        self.pass_with(Arc::new(Open(self.open.clone())))
    }

    /// The same where `reviewed` tells the requests.
    fn pass_with(&self, reviewed: Arc<dyn Reviewed>) -> Vec<&'static str> {
        let two = &self.queue.two;
        let before = two.asked().len();
        let mut duty = two.desk.duty(FakeGitHub::new(), &[]);
        duty.reviewed = reviewed;
        let pass = || duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
        drop(panic::catch_unwind(AssertUnwindSafe(pass)));
        let [new, main] = &two.mains;
        let named = [
            (new, "new"),
            (main, "main"),
            (&two.ours.head, "again"),
            (&self.fresh, "fresh"),
        ];
        let asked = two.asked().split_off(before).into_iter();
        asked
            .map(|(_, commit)| {
                let mut of = named.iter().filter(|(sha, _)| sha.as_str() == commit);
                of.next().map_or("pointed", |(_, name)| *name)
            })
            .collect()
    }
}

/// Breaks: build each head again for a new version before a main branch that was never read; that branch before a head without
/// any index; have it wait for the queue, whose hour each start of the daemon begins anew; or take it for read since no
/// project named it before.
#[test]
fn a_main_branch_never_read_goes_before_what_is_only_built_again() {
    for refused in [false, true] {
        let version = NewVersion::new();
        let two = &version.queue.two;
        two.desk.compiler.set(|given| given.busy = true);
        if refused {
            let repo = two.draft.name.repo();
            let folder = two.desk.state.path().join(format!("indexes/{repo}"));
            fs::create_dir_all(&folder).expect("a folder");
            let unread = r#"{"v1":{"unread":"in no project"}}"#;
            fs::write(folder.join("main.json"), unread).expect("written");
        }
        assert_eq!(version.pass(), ["main", "fresh", "new", "again"]);
    }
}

/// Break: ask only as a pass begins which main branches there are. A start knows no request yet, so all heads would be built
/// again before that branch.
#[test]
fn a_main_branch_never_read_goes_first_where_the_first_pass_learns_of_it_late() {
    let version = NewVersion::new();
    let desk = &version.queue.two.desk;
    let (elsewhere, _) = desk.main_of("z/z");
    desk.points_at("z/z", &elsewhere);
    let late = NotYetTold(Comes {
        open: Open(version.open.clone()),
        compiler: desk.compiler.clone(),
    });
    let order = ["pointed", "pointed", "main", "fresh", "new", "again"];
    assert_eq!(version.pass_with(Arc::new(late)), order);
}

/// Break: take the main branch for read since the version before read it, and every push and request there is compared with
/// nothing until the last head of any other repository is built again.
#[test]
fn a_main_branch_that_only_the_version_before_read_goes_first_too() {
    let version = NewVersion::new();
    let two = &version.queue.two;
    let shelf = Shelf::of(two.desk.state.path(), two.draft.name.repo());
    let index = Index::read(Desk::index(&two.mains[0], "").as_bytes());
    shelf.keep(&index.expect("an index"), None).expect("kept");
    shelf.keep_main(&two.mains[0]).expect("kept");
    NewVersion::made_before(&two.desk, "a/b");
    assert_eq!(version.pass(), ["main", "fresh", "new", "again"]);
}

/// Break: build a main branch first at each start that ends the daemon each time, and nothing is built again.
#[test]
fn a_main_branch_never_read_whose_build_was_cut_goes_behind() {
    let version = NewVersion::new();
    let compiler = &version.queue.two.desk.compiler;
    let new = version.queue.two.mains[0].clone();
    compiler.set(|given| given.dies_at = Some(new));
    assert_eq!(version.pass(), ["main", "fresh", "new"]);
    assert_eq!(version.pass(), ["again", "new"]);
}

/// Break: have a merge that waits for its index alone wait for a main branch, since an older version read its head.
#[test]
fn a_head_that_is_asked_for_goes_before_a_main_branch_never_read() {
    let version = NewVersion::new();
    let ours = Head::of(&version.queue.two.ours);
    version
        .queue
        .served(&version.open)
        .merge_waits(&ours, Desk::at(0))
        .expect("kept");
    assert_eq!(version.pass(), ["main", "again", "fresh", "new"]);
}

/// Requests of ours at `p/q`, each at a head of its own, and one at `a/b`.
struct Queue {
    two: Two,
    /// How many heads were made.
    made: u32,
}

impl Queue {
    fn new() -> Queue {
        Queue {
            two: Two::new(),
            made: 2,
        }
    }

    /// The draft `number` of `repo`, pushed at a minute.
    fn draft(&mut self, repo: &str, number: u64, pushed: Option<u64>) -> UnderReview {
        self.made += 1;
        let origin = self
            .two
            .desk
            .state
            .path()
            .join(format!("origin/{repo}.git"));
        let head = Desk::head(&origin, self.made);
        let at = format!("refs/pull/{number}/head");
        origin.run(&["update-ref", &at, head.as_str()]);
        UnderReview {
            name: format!("https://github.com/{repo}/pull/{number}")
                .parse()
                .expect("a request"),
            draft: true,
            pushed: pushed.map(Desk::at),
            ..self.two.desk.request(&head)
        }
    }

    /// What answers the author of one of `open`.
    fn served(&self, open: &[UnderReview]) -> TurnServed {
        TurnServed {
            state: self.two.desk.state.path().to_owned(),
            reviewed: Arc::new(Open(open.to_vec())),
            here: Here { places: Vec::new() },
            writes: Mutex::default(),
        }
    }

    /// The numbers of the requests of `open`, in the order their heads are built in a pass.
    fn pass(&self, open: &[UnderReview]) -> Vec<u64> {
        let before = self.two.asked().len();
        let mut duty = self.two.desk.duty(FakeGitHub::new(), &[]);
        duty.reviewed = Arc::new(Open(open.to_vec()));
        duty.pass(&mut KeepsNothing, Desk::at(100)).expect("a pass");
        let asked = self.two.asked().split_off(before);
        let number = |commit: &String| {
            let mut of = open.iter().filter(|one| one.head.as_str() == commit);
            of.next().map(|one| one.name.number())
        };
        asked
            .iter()
            .filter_map(|(_, commit)| number(commit))
            .collect()
    }
}

/// Breaks, each in turn: build a draft that rests before a finished request; the finished ones or the drafts by their oldest
/// push; or keep the order that an older version left.
#[test]
fn a_finished_request_is_built_first_and_a_draft_that_rests_last() {
    let mut queue = Queue::new();
    let rests = queue.draft("a/b", 1, None);
    let older = queue.draft("p/q", 2, Some(1));
    let newer = queue.draft("a/b", 3, Some(9));
    let ready = |draft| UnderReview {
        draft: false,
        ..draft
    };
    let first = ready(queue.draft("p/q", 4, Some(2)));
    let second = ready(queue.draft("a/b", 5, Some(3)));
    let open = [rests, older, newer, second, first];
    let links: Vec<_> = open.iter().map(|one| one.name.to_string()).collect();
    let kept = format!(r#"{{"requests": {links:?}, "mains": []}}"#);
    let state = queue.two.desk.state.path();
    fs::write(state.join("index-turns.json"), kept).expect("written");
    assert_eq!(queue.pass(&open), [5, 4, 3, 2, 1]);
}

/// Breaks, each in turn: build the draft whose author was refused as any other; take a later refusal for the first one; or
/// keep the place for a head that was pushed since.
#[test]
fn drafts_whose_authors_were_refused_go_by_the_first_refusal() {
    let mut queue = Queue::new();
    let newest = queue.draft("p/q", 1, Some(90));
    let refused = queue.draft("p/q", 2, Some(1));
    let later = queue.draft("a/b", 3, Some(2));
    let moved = queue.draft("p/q", 4, Some(3));
    let open = [newest, later.clone(), refused.clone(), moved.clone()];
    let served = queue.served(&open);
    let before = |request: &UnderReview| {
        let wait = served.serve(Head::of(request)).expect("an answer");
        wait.expect("it waits").before
    };
    assert_eq!((before(&refused), before(&later)), (0, 1));
    assert_eq!(before(&refused), 0, "it asked first");
    assert_eq!(before(&moved), 2);
    let moved = queue.draft("p/q", 4, Some(4));
    let [newest, later, refused, _] = open;
    assert_eq!(queue.pass(&[moved, newest, later, refused]), [2, 3, 1, 4]);
}

/// Two authors push and ask at once, and the daemon reads the heads only then. Break: let an ask go whose head is not the one
/// that the daemon read last.
#[test]
fn an_ask_at_a_head_that_is_not_read_yet_keeps_its_place() {
    let mut queue = Queue::new();
    let old = queue.draft("p/q", 1, Some(1));
    let second = queue.draft("p/q", 2, Some(2));
    let rests = queue.draft("p/q", 3, Some(90));
    let served = queue.served(&[old, second.clone(), rests.clone()]);
    let first = queue.draft("p/q", 1, Some(3));
    let early = served.serve(Head::of(&first)).expect("an answer");
    assert_eq!(early, None, "it is not read yet");
    served.serve(Head::of(&second)).expect("an answer");
    assert_eq!(queue.pass(&[rests, second, first]), [1, 2, 3]);
}

/// Break: keep the ask of a request that is open no more.
#[test]
fn an_ask_goes_with_its_request() {
    let mut queue = Queue::new();
    let closes = queue.draft("p/q", 1, Some(1));
    let stays = queue.draft("p/q", 2, Some(2));
    let last = queue.draft("a/b", 3, Some(3));
    let open = [closes.clone(), stays.clone(), last.clone()];
    let served = queue.served(&open);
    for request in [&closes, &stays] {
        served.serve(Head::of(request)).expect("an answer");
    }
    let served = queue.served(&[stays.clone(), last.clone()]);
    served.serve(Head::of(&last)).expect("an answer");
    let kept = queue.two.desk.state.path().join("index-asks.json");
    let kept = fs::read_to_string(kept).expect("the asks");
    let [closed, stays, last] =
        [closes, stays, last].map(|one| kept.contains(&one.name.to_string()));
    assert_eq!((closed, stays, last), (false, true, true), "{kept}");
}

/// All indexes are made anew, as a new version does. Breaks: build the finished requests, whose readers alone may ask, before
/// the draft whose author was refused just now; or take a finished one for asked, since its author was refused once.
#[test]
fn a_refused_author_waits_for_no_finished_request() {
    let mut queue = Queue::new();
    let drafts = [1, 2, 3].map(|number| queue.draft("a/b", number, Some(number)));
    let once = queue.served(&drafts);
    once.serve(Head::of(&drafts[1])).expect("an answer");
    let refused = queue.draft("p/q", 4, Some(90));
    let finished = drafts.map(|draft| UnderReview {
        draft: false,
        ..draft
    });
    let open: Vec<_> = finished.into_iter().chain([refused.clone()]).collect();
    let wait = queue.served(&open).serve(Head::of(&refused));
    let wait = wait.expect("an answer").expect("it waits");
    assert_eq!(wait.to_string(), "its build is next");
    assert_eq!(queue.pass(&open), [4, 3, 2, 1]);
}

/// Breaks, each in turn: build the head that a merge waits for as any other; take its author's refusal there for the ask;
/// keep the place for a draft again, or for a later push; or lose it at the next judgement.
#[test]
fn what_a_merge_alone_waits_for_is_built_before_all_others() {
    let mut queue = Queue::new();
    let now = Desk::at(100);
    let merges = queue.draft("p/q", 1, Some(1));
    let later = queue.draft("a/b", 2, Some(2));
    let pushed = queue.draft("a/b", 3, Some(3));
    let refused = queue.draft("p/q", 4, Some(4));
    let again = queue.draft("a/b", 5, Some(0));
    let drafts = [&merges, &later, &pushed, &refused, &again].map(Clone::clone);
    let served = queue.served(&drafts);
    // Its author was refused at this head, before it was ready.
    served.serve(Head::of(&merges)).expect("an answer");
    served.serve(Head::of(&refused)).expect("an answer");
    served.merge_waits(&Head::of(&merges), now).expect("kept");
    for at in [101, 102] {
        let at = Desk::at(at);
        served.merge_waits(&Head::of(&later), at).expect("kept");
        served.merge_waits(&Head::of(&merges), at).expect("kept");
    }
    for lost in [&pushed, &again] {
        served.merge_waits(&Head::of(lost), now).expect("kept");
    }
    let pushed = queue.draft("a/b", 3, Some(5));
    let ready = |draft: &UnderReview| UnderReview {
        draft: false,
        ..draft.clone()
    };
    let open = [&pushed, &later, &merges].map(ready);
    let open: Vec<_> = [again, refused].into_iter().chain(open).collect();
    assert_eq!(queue.pass(&open), [1, 2, 4, 3, 5]);
}

/// Breaks: answer who merges by hand as the author, and a later author's refusal goes first; or tell no wait.
#[test]
fn a_merge_by_hand_that_was_refused_has_its_head_built_first() {
    let mut queue = Queue::new();
    let ready = |draft: UnderReview| UnderReview {
        draft: false,
        ..draft
    };
    let merges = ready(queue.draft("p/q", 1, Some(1)));
    let refused = queue.draft("a/b", 2, Some(2));
    let later = ready(queue.draft("a/b", 3, Some(3)));
    let open = [later, refused.clone(), merges.clone()];
    let served = Arc::new(queue.served(&open));
    served.serve(Head::of(&refused)).expect("an answer");
    let wait = MergeTurnServed(served).serve(Head::of(&merges));
    let wait = wait.expect("an answer").expect("it waits");
    assert_eq!(wait.to_string(), "its build is next");
    assert_eq!(queue.pass(&open), [1, 2, 3]);
}

/// Breaks: build the change in its usual turn, behind each request that was pushed since; or keep the ask of a change that
/// nobody sees open.
#[test]
fn a_change_whose_merge_waits_is_built_before_all_others() {
    let mut queue = Queue::new();
    let ready = UnderReview {
        draft: false,
        ..queue.draft("a/b", 1, Some(90))
    };
    let (place, _, main) = queue.two.desk.shop();
    let change = Desk::change(&place, &main, &Desk::commit("c"));
    let served = TurnServed {
        here: Here {
            places: vec![place],
        },
        ..queue.served(&[ready.clone(), change])
    };
    let waits = |change: &str| {
        let change = change.parse().expect("a change");
        let boss = "local_boss".parse().expect("a member");
        let asked = (&change, &Desk::commit("c"));
        served.change_waits(asked, &boss, Desk::at(100))
    };
    let ahead = |head: &UnderReview| {
        let wait = served.serve(Head::of(head)).expect("an answer");
        wait.expect("it waits").to_string()
    };
    assert_eq!(ahead(&ready), "its build is next");
    let wait = waits("C-0001").expect("an answer").expect("it waits");
    assert_eq!(wait.to_string(), "its build is next");
    assert!(ahead(&ready).starts_with("1 build stands before its own"));
    let unseen = waits("C-0002").expect_err("nobody opened it");
    assert_eq!(unseen.reason(), "C-0002 is not seen open yet");
}

/// The daemon ends between the build of a request's base and that of its head. Breaks: have a restart cost the request its
/// turn; or have the head that a crash cut keep it.
#[test]
fn a_restart_between_base_and_head_leaves_the_request_its_turn() {
    for (orderly, order) in [(true, [1, 2]), (false, [2, 1])] {
        let mut queue = Queue::new();
        let first = queue.draft("p/q", 1, Some(9));
        let second = queue.draft("a/b", 2, Some(5));
        let open = [first.clone(), second];
        let desk = &queue.two.desk;
        desk.compiler
            .set(|given| given.dies_at = Some(first.head.clone()));
        let died = panic::catch_unwind(AssertUnwindSafe(|| queue.pass(&open)));
        assert!(died.is_err());
        let base = queue.two.mains[1].to_string();
        let commits: Vec<_> = queue.two.asked().into_iter().map(|(_, one)| one).collect();
        assert_eq!(commits, [base, first.head.to_string()]);
        desk.compiler.set(|given| given.dies_at = None);
        if orderly {
            OrderlyEnd::below(desk.state.path()).mark().expect("left");
        }
        assert_eq!(queue.pass(&open), order, "orderly: {orderly}");
    }
}

/// What an author reads: the builds before theirs, the one that goes on among them, and the time by the last of each
/// repository. Breaks: leave out the one that goes on; count it twice; or tell a time where one is not known.
#[test]
fn a_refused_author_reads_how_many_builds_stand_before_theirs() {
    let mut queue = Queue::new();
    let goes_on = queue.draft("p/q", 1, Some(1));
    let ahead = queue.draft("a/b", 2, Some(3));
    let asks = queue.draft("p/q", 3, Some(2));
    let served = queue.served(&[goes_on.clone(), ahead.clone(), asks.clone()]);
    let keep = |under_way: &str, took: &str| {
        let kept =
            format!(r#"{{"mains": [], "under_way": {under_way}, "took": {took}}}"#);
        let file = queue.two.desk.state.path().join("index-turns.json");
        fs::write(file, kept).expect("written");
    };
    let says = |request: &UnderReview| {
        let wait = served.serve(Head::of(request)).expect("an answer");
        wait.map(|wait| wait.to_string())
    };
    let head = serde_json::to_string(&Head::of(&goes_on)).expect("text");
    let of_request = format!(r#"{{"repo": "p/q", "head": {head}}}"#);
    let took = r#"{"p/q": "PT4M10S", "a/b": "PT1M"}"#;
    keep(&of_request, took);
    assert_eq!(
        says(&ahead).as_deref(),
        Some(
            "1 build stands before its own and takes about 5 minutes; its own takes about a minute"
        )
    );
    assert_eq!(
        says(&asks).as_deref(),
        Some(
            "2 builds stand before its own and take about 6 minutes; its own takes about 5 minutes"
        )
    );
    assert_eq!(
        says(&goes_on).as_deref(),
        Some("its build goes on now; its own takes about 5 minutes")
    );
    keep(r#"{"repo": "a/b", "head": null}"#, r#"{"p/q": "PT4M"}"#);
    assert_eq!(
        says(&ahead).as_deref(),
        Some("1 build stands before its own, for a time that is not known yet")
    );
    let gone = Head {
        sha: Desk::commit("c"),
        ..Head::of(&asks)
    };
    assert_eq!(served.serve(gone).expect("an answer"), None);
}

/// Breaks: keep no time of a build; or keep that of one that gave no index.
#[test]
fn the_time_of_a_turn_that_gave_an_index_is_kept() {
    let mut queue = Queue::new();
    let builds = queue.draft("p/q", 1, Some(1));
    let fails = queue.draft("a/b", 2, Some(2));
    queue.two.desk.compiler.set(|given| {
        given.refuses = Some("it does not compile".to_owned());
        given.refused = Some(fails.head.clone());
    });
    let next = queue.draft("p/q", 3, Some(3));
    let beside = queue.draft("a/b", 4, Some(4));
    queue.pass(&[builds, fails]);
    let served = queue.served(&[next.clone(), beside.clone()]);
    let own = |request: &UnderReview| {
        let wait = served.serve(Head::of(request)).expect("an answer");
        wait.expect("it waits").own.is_some()
    };
    assert_eq!((own(&next), own(&beside)), (true, false));
}

/// A build goes on where the daemon ends, and the next one takes what came of it. Breaks: take the time until then for that
/// of a build; forget at a pass before the requests are known that one goes on; or keep no time ever after.
#[test]
fn a_build_that_a_daemon_before_began_tells_no_time() {
    for orderly in [true, false] {
        let mut queue = Queue::new();
        let first = queue.draft("p/q", 1, Some(1));
        let second = queue.draft("p/q", 2, Some(2));
        let asks = queue.draft("p/q", 3, Some(3));
        let served = queue.served(slice::from_ref(&asks));
        let own = || {
            let wait = served.serve(Head::of(&asks)).expect("an answer");
            wait.expect("it waits").own
        };
        let desk = &queue.two.desk;
        desk.compiler
            .set(|given| given.dies_at = Some(first.head.clone()));
        let died =
            panic::catch_unwind(AssertUnwindSafe(|| queue.pass(slice::from_ref(&first))));
        assert!(died.is_err());
        desk.compiler.set(|given| given.dies_at = None);
        if orderly {
            OrderlyEnd::below(desk.state.path()).mark().expect("left");
        }
        let mut duty = desk.duty(FakeGitHub::new(), &[]);
        duty.reviewed = Arc::new(Unread(None));
        duty.pass(&mut KeepsNothing, Desk::at(50)).expect("a pass");
        assert_eq!(queue.pass(slice::from_ref(&first)), [1]);
        assert_eq!(own(), None, "orderly: {orderly}");
        assert_eq!(queue.pass(slice::from_ref(&second)), [2]);
        assert!(own().is_some(), "orderly: {orderly}");
    }
}

/// Break: wait for ever for the turn of a head that is closed or pushed over, whose build went on as the daemon ended: its
/// repository then tells no time any more.
#[test]
fn a_build_of_a_head_that_is_gone_keeps_no_time_back() {
    for pushed_again in [false, true] {
        let mut queue = Queue::new();
        let first = queue.draft("p/q", 1, Some(1));
        let next = match pushed_again {
            true => queue.draft("p/q", 1, Some(2)),
            false => queue.draft("p/q", 2, Some(2)),
        };
        let asks = queue.draft("p/q", 3, Some(3));
        let desk = &queue.two.desk;
        desk.compiler
            .set(|given| given.dies_at = Some(first.head.clone()));
        let died =
            panic::catch_unwind(AssertUnwindSafe(|| queue.pass(slice::from_ref(&first))));
        assert!(died.is_err());
        desk.compiler.set(|given| given.dies_at = None);
        assert_eq!(queue.pass(slice::from_ref(&next)), [next.name.number()]);
        let wait = queue
            .served(slice::from_ref(&asks))
            .serve(Head::of(&asks))
            .expect("an answer");
        let own = wait.expect("it waits").own;
        assert!(own.is_some(), "pushed again: {pushed_again}");
    }
}

/// Breaks, each in turn: build the main branches by name; one that is followed no more; or first the one whose last build is
/// the longest ago, which is where nobody works.
#[test]
fn main_branches_go_by_the_last_push_to_a_request() {
    let two = Two::new();
    let theirs = UnderReview {
        ours: false,
        draft: true,
        pushed: Some(Desk::at(1)),
        ..two.ours.clone()
    };
    let pass = |open: Vec<UnderReview>, minutes| {
        let mut duty = two.desk.duty(FakeGitHub::new(), &[]);
        duty.reviewed = Arc::new(Open(open));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
    };
    let repos = || -> Vec<_> { two.asked().into_iter().map(|(repo, _)| repo).collect() };
    pass(vec![two.draft.clone(), theirs.clone()], 2);
    assert_eq!(repos(), ["p/q", "a/b"]);

    let origin = two.desk.state.path().join("origin/p/q.git");
    let trunk = Desk::head(&origin, 5);
    origin.run(&["update-ref", "refs/heads/trunk", trunk.as_str()]);
    pass(vec![two.draft.clone()], 200);
    assert_eq!(repos(), ["p/q", "a/b"]);

    let origin = two.desk.state.path().join("origin/a/b.git");
    let trunk = Desk::head(&origin, 6);
    origin.run(&["update-ref", "refs/heads/trunk", trunk.as_str()]);
    let busy = UnderReview {
        pushed: Some(Desk::at(300)),
        ..two.draft.clone()
    };
    pass(vec![busy, theirs], 400);
    assert_eq!(repos(), ["p/q", "a/b", "a/b", "p/q"]);
}

/// Breaks: compile a main branch before anybody works there, or that of a repository of no project; wait for a request; take a
/// push or a run for nothing where the daemon dies or starts anew; let go what a build left while somebody works there;
/// or follow it for good.
#[test]
fn a_repository_is_in_work_for_days_after_a_run_or_a_push_without_a_request() {
    let mut desk = Desk::new();
    let mains =
        ["a/ran", "b/pushed", "c/rests", "d/theirs"].map(|repo| desk.main_of(repo));
    desk.project(&["b/pushed", "c/rests"]);
    desk.tasks.named = vec!["a/ran".parse().expect("a repository")];
    let (news, heard) = desk.hears();
    let anew = || CallersIndex {
        heard: heard.clone(),
        ..desk.duty(FakeGitHub::new(), &[])
    };
    let kept = || {
        let kept = desk.compiler.0.lock().expect("it").kept.clone();
        kept.map(|kept| {
            kept.into_keys()
                .map(|repo| repo.to_string())
                .collect::<Vec<_>>()
        })
    };
    let asked = || -> Vec<_> {
        let asked = desk.compiler.asked().into_iter();
        asked.map(|(repo, _)| repo).collect()
    };
    anew().pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    assert_eq!((asked(), kept()), (vec![], None), "nobody works anywhere");

    desk.run("a/ran", 1);
    desk.run("d/theirs", 1);
    news.hear(&Desk::push("b/pushed", "topic"));
    let mut dies = anew();
    dies.reviewed = Arc::new(Dies);
    let pass = AssertUnwindSafe(|| dies.pass(&mut KeepsNothing, Desk::at(2)));
    assert!(panic::catch_unwind(pass).is_err(), "it heard the push");
    // The requests are not read yet, as after a start.
    let mut unread = anew();
    unread.reviewed = Arc::new(Unread(None));
    unread.pass(&mut KeepsNothing, Desk::at(2)).expect("a pass");
    assert_eq!((asked(), kept()), (vec![], None));
    anew().pass(&mut KeepsNothing, Desk::at(3)).expect("a pass");
    assert_eq!(
        asked(),
        ["b/pushed", "a/ran"],
        "the last one worked in first"
    );

    let four_days = 4 * 24 * 60;
    for (origin, _) in &mains {
        Desk::merged(origin, 2);
    }
    anew()
        .pass(&mut KeepsNothing, Desk::at(four_days))
        .expect("a pass");
    assert_eq!(asked().len(), 4, "both are followed");
    assert_eq!(
        kept(),
        Some(vec!["a/ran".to_owned(), "b/pushed".to_owned()])
    );
    for (origin, _) in &mains {
        Desk::merged(origin, 3);
    }
    anew()
        .pass(&mut KeepsNothing, Desk::at(four_days + 1))
        .expect("a pass");
    assert_eq!(asked().len(), 5);
    assert_eq!(kept(), Some(vec!["b/pushed".to_owned()]), "the run is over");
}

/// Breaks, each in turn: want a name in a file for a repository on an account of the App; take each repository that a member
/// ran something in for our own; or wait for a run or a push in one that a member holds a row in.
#[test]
fn a_repository_of_ours_comes_in_by_itself() {
    let mut desk = Desk::new();
    for repo in [
        "our/pushed",
        "our/ran",
        "our/rests",
        "their/ran",
        "far/held",
    ] {
        desk.main_of(repo);
    }
    let held: Repo = "far/held".parse().expect("a repository");
    desk.tasks.named = vec![held.clone()];
    desk.run("our/ran", 1);
    desk.run("their/ran", 1);
    let (news, heard) = desk.hears();
    news.hear(&Desk::push("our/pushed", "topic"));
    let pass = |tasks: &Tasks, minutes| {
        let before = desk.compiler.asked().len();
        let mut duty = CallersIndex {
            heard: heard.clone(),
            hooks: Hooks::of(&["our".to_owned()]),
            works: Arc::new(tasks.clone()),
            ..desk.duty(FakeGitHub::new(), &[])
        };
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        let asked = desk.compiler.asked().into_iter().skip(before);
        asked.map(|(repo, _)| repo).collect::<BTreeSet<_>>()
    };
    let ours = ["our/pushed", "our/ran"].map(str::to_owned);
    assert_eq!(pass(&desk.tasks, 2), ours.into());

    let taken = Tasks {
        held: [held].into(),
        ..desk.tasks.clone()
    };
    // Long after the last run and push.
    let days = 5 * 24 * 60;
    assert_eq!(pass(&taken, days), ["far/held".to_owned()].into());
}

/// Breaks, each in turn: list the open requests of the projects alone; ask GitHub for those of a repository that somebody ran
/// something in and that is not ours, or of one of this computer; go on asking where nobody works any more; tell that a
/// repository has none before GitHub listed them; or wake nobody once it told that there is none.
#[test]
fn an_open_request_is_read_wherever_somebody_works() {
    let (desk, shop) = (Desk::new(), Shop::new());
    let ran: Repo = "our/ran".parse().expect("a repository");
    let (origin, _) = desk.main_of("our/ran");
    let head = Desk::head(&origin, 2);
    for repo in ["their/ran", "this.computer/shop"] {
        desk.main_of(repo);
    }
    for repo in ["our/ran", "their/ran", "this.computer/shop"] {
        desk.run(repo, 1);
    }
    let request = |repo: &str| {
        let link = format!("https://github.com/{repo}/pull/7");
        OpenPull {
            pr: link.parse().expect("a link"),
            title: String::new(),
            body: String::new(),
            draft: false,
            opened: Desk::at(0).into(),
            branch: "patch".to_owned(),
            base: "trunk".to_owned(),
            fork: true,
            ours: false,
            lines: 1,
            files: Vec::new(),
            commits: vec![head.clone()],
        }
    };
    let mut github = FakeGitHub::new();
    for repo in ["our/ran", "their/ran"] {
        github.open_in.insert(repo.to_owned(), vec![request(repo)]);
    }
    let github = Arc::new(github);
    let looks = shop.looks_at(Arc::clone(&github));
    let lists = || {
        github.take_calls();
        shop.requests.list_open(&looks);
        let calls = github.take_calls();
        calls.get("open_heads").map_or(0, |called| called.items)
    };
    let told = || {
        let open = shop.open.under_review(&ran);
        open.map(|open| open.into_iter().map(|one| one.name).collect::<Vec<_>>())
    };
    let pass = |minutes| {
        let mut duty = CallersIndex {
            hooks: Hooks::of(&["our".to_owned()]),
            reviewed: shop.open.clone(),
            here: shop.open.here.clone(),
            ..desk.duty(FakeGitHub::new(), &[])
        };
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
    };
    // Those of the projects, which stand from then on.
    lists();
    assert_eq!(told(), Some(Vec::new()), "nobody is known to work there");
    pass(2);
    assert_eq!(told(), None, "not listed yet");
    assert_eq!(lists(), 1, "that repository alone");
    assert_eq!(told(), Some(vec![request("our/ran").pr.into()]));
    assert_eq!(lists(), 0, "nothing moved");

    desk.main_of("our/quiet");
    desk.run("our/quiet", 3);
    pass(4);
    let looked = shop.requests.looked();
    assert_eq!(lists(), 1, "the new one alone");
    assert_ne!(shop.requests.looked(), looked, "its index waits for that");

    pass(5 * 24 * 60);
    assert_eq!(lists(), 0);
    assert_eq!(told(), Some(Vec::new()), "nobody works there any more");
}

/// Break: look for requests at the start of a pass alone.
#[test]
fn a_request_that_comes_during_a_build_goes_before_the_next_main_branch() {
    let two = Two::new();
    let theirs = UnderReview {
        ours: false,
        draft: true,
        ..two.ours.clone()
    };
    let comes = UnderReview {
        ours: true,
        draft: false,
        ..two.draft.clone()
    };
    let mut duty = two.desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Comes {
        open: Open(vec![theirs, comes.clone()]),
        compiler: two.desk.compiler.clone(),
    });
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let commits: Vec<_> = two.asked().into_iter().map(|(_, commit)| commit).collect();
    let [first, second] = &two.mains;
    let made = [first, &comes.head, second].map(|commit| commit.to_string());
    assert_eq!(commits, made);
}

/// The requests `open`, of which the last ends once the first build has begun.
struct Ends {
    open: Vec<UnderReview>,
    compiler: Noted,
}

impl Ends {
    fn now(&self) -> Open {
        let mut open = self.open.clone();
        if !self.compiler.asked().is_empty() {
            open.pop();
        }
        Open(open)
    }
}

impl Reviewed for Ends {
    fn repositories(&self) -> BTreeSet<Repo> {
        self.now().repositories()
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        self.now().under_review(repo)
    }
}

/// Break: let what the builds of an ended request left go at the start of a pass alone, which lasts while new heads come.
#[test]
fn what_a_request_left_that_ends_during_a_build_goes_before_the_next_one() {
    let two = Two::new();
    let ended = UnderReview {
        name: "https://github.com/p/q/pull/8".parse().expect("a request"),
        head: Desk::commit("e"),
        ..two.ours.clone()
    };
    // Nothing of its head is to be read.
    Shelf::of(two.desk.state.path(), ended.name.repo())
        .keep_untouched(&ended.head, None, "trunk".to_owned())
        .expect("kept");
    let mut duty = two.desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Ends {
        open: vec![two.draft.clone(), two.ours.clone(), ended],
        compiler: two.desk.compiler.clone(),
    });
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let given = two.desk.compiler.0.lock().expect("it");
    let open = given.kept_at.iter().map(|kept| {
        let open = kept.as_ref()?.get(two.ours.name.repo())?.as_ref()?;
        Some(open.iter().copied().collect::<Vec<_>>())
    });
    // Its main branch and its head are one build, and the main branch of the other the next.
    let (ours, ended) = (Place::Request(7), Place::Request(8));
    let expected = [vec![ours, ended], vec![ours, ended], vec![ours]].map(Some);
    assert_eq!(open.collect::<Vec<_>>(), expected);
}

/// A request of ours builds at the place of its branch. Break: go by the places, and what its runs compiled goes while it is
/// open.
#[test]
fn what_the_runs_of_a_request_of_ours_compiled_stays_while_it_is_open() {
    let two = Two::new();
    let of_branch = UnderReview {
        branch: Some("a-branch".to_owned()),
        ..two.ours.clone()
    };
    let (repo, number) = (of_branch.name.repo().clone(), of_branch.name.number());
    let mut duty = two.desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Open(vec![of_branch]));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let given = two.desk.compiler.0.lock().expect("it");
    assert_eq!(given.runs_kept.get(&repo), Some(&[number].into()));
}

/// Breaks: begin after a restart with the build that it cut; or forget the order while the requests are not known yet.
#[test]
fn a_request_whose_build_was_cut_goes_behind_the_others() {
    let mut yard = Yard::new();
    let open = vec![yard.request(1, 2), yard.request(2, 3)];
    yard.desk.compiler.set(|given| given.dies = true);
    let died = panic::catch_unwind(AssertUnwindSafe(|| yard.pass(0, &open)));
    assert!(died.is_err());
    yard.desk.compiler.set(|given| given.dies = false);
    yard.duty = yard.desk.duty(FakeGitHub::new(), &[]);
    yard.duty.reviewed = Arc::new(Unread(Some(yard.desk.repo.clone())));
    yard.duty
        .pass(&mut KeepsNothing, Desk::at(1))
        .expect("a pass");
    assert_eq!(yard.pass(2, &open), [Place::Request(2), Place::Request(1)]);
}

/// Breaks: begin after a crash with the main branch whose build it cut, or do so where that one was pushed to last; take
/// its turn at an orderly end too; or leave it behind the others once it was built.
#[test]
fn a_main_branch_whose_build_was_cut_goes_behind_the_others_until_it_is_built() {
    for (orderly, order) in [(false, ["p/q", "a/b"]), (true, ["a/b", "p/q"])] {
        let two = Two::new();
        let theirs = UnderReview {
            ours: false,
            draft: true,
            ..two.ours.clone()
        };
        let busy = UnderReview {
            pushed: Some(Desk::at(5)),
            ..two.draft.clone()
        };
        let start = |minutes| {
            let mut duty = two.desk.duty(FakeGitHub::new(), &[]);
            duty.reviewed = Arc::new(Open(vec![busy.clone(), theirs.clone()]));
            duty.pass(&mut KeepsNothing, Desk::at(minutes))
        };
        let repos =
            || -> Vec<_> { two.asked().into_iter().map(|(repo, _)| repo).collect() };
        two.desk.compiler.set(|given| given.dies = true);
        panic::catch_unwind(AssertUnwindSafe(|| start(10))).expect_err("it dies");
        two.desk.compiler.set(|given| given.dies = false);
        if orderly {
            OrderlyEnd::below(two.desk.state.path())
                .mark()
                .expect("a mark");
        }
        start(10).expect("a pass");
        assert_eq!(repos()[..1], ["a/b"]);
        assert_eq!(repos()[1..], order, "orderly: {orderly}");

        for (repo, nth) in [("a/b", 5), ("p/q", 6)] {
            let origin = two.desk.state.path().join(format!("origin/{repo}.git"));
            let trunk = Desk::head(&origin, nth);
            origin.run(&["update-ref", "refs/heads/trunk", trunk.as_str()]);
        }
        start(200).expect("a pass");
        assert_eq!(repos()[3..], ["a/b", "p/q"], "orderly: {orderly}");
    }
}

/// Break: ask for the name that GitHub told at the start for ever.
#[test]
fn a_main_branch_of_another_name_is_asked_for_after_a_failure() {
    let desk = Desk::new();
    desk.main_of("o/r");
    desk.project(&["o/r"]);
    let mut duty = desk.duty_as_it_was();
    duty.pass(&mut KeepsNothing, Desk::at(0))
        .expect_err("no branch has that name");
    duty.pass(&mut KeepsNothing, Desk::at(10)).expect("a pass");
    assert_eq!(desk.compiler.asked().len(), 1);
}

/// Break: follow the branch that was the main one for as long as it is there.
#[test]
fn another_main_branch_is_followed_within_an_hour_while_the_old_one_stays() {
    let desk = Desk::new();
    let (origin, old) = desk.main_of("o/r");
    origin.run(&["branch", "as-it-was"]);
    let new = Desk::merged(&origin, 2);
    desk.project(&["o/r"]);
    let mut duty = desk.duty_as_it_was();
    for minute in [0, 30, 60] {
        duty.pass(&mut KeepsNothing, Desk::at(minute))
            .expect("a pass");
    }
    let asked = desk.compiler.asked();
    assert_eq!(
        asked
            .into_iter()
            .map(|(_, commit)| commit)
            .collect::<Vec<_>>(),
        [old.to_string(), new.to_string()]
    );
}

/// What an older version kept between passes. Break: read a unit alone, and the duty fails at each start.
#[test]
fn the_record_of_an_older_version_reads() {
    for record in [r#"["o/r"]"#, "[]", "null"] {
        let read: KeepsNothing = serde_json::from_str(record).expect(record);
        assert_eq!(read, KeepsNothing);
    }
}

/// Breaks: bring none of the project's other repositories; ask for one that nobody pushed to; pass over a push to its main
/// branch, or take one to another branch for that; or keep one for good.
#[test]
fn the_newest_commit_of_a_repository_beside_one_under_review_comes_after_a_push() {
    let desk = Desk::new();
    desk.main_of("o/r");
    let scripts = desk.state.path().join("origin/o/scripts.git");
    fs::create_dir_all(&scripts).expect("a folder");
    scripts.init("trunk");
    let head = Desk::commit("a");
    desk.settle(&head);
    let (news, heard) = desk.hears();
    let mut duty = CallersIndex {
        heard,
        ..desk.duty(FakeGitHub::new(), slice::from_ref(&head))
    };
    let projects = desk.state.path().join("build/projects.toml");
    fs::write(projects, "shop = [\"o/r\", \"o/scripts\", \"other/*\"]\n")
        .expect("written");
    let copy = desk.state.path().join("beside/o/scripts.git");
    assert!(!Mirror::has_newest(&copy));
    let mut told = KeepsNothing;
    let day = 24 * 60 * 60;
    for (n, after, pushed, there) in [
        (1, 0, None, 1),
        (2, 3600, None, 1),
        (3, 3601, Some("topic"), 1),
        (4, 3602, Some("trunk"), 4),
        (5, 3602 + day - 1, None, 4),
        (6, 3602 + day, None, 6),
    ] {
        fs::write(scripts.join("run.sh"), format!("send {n}\n")).expect("written");
        scripts.commit_all("a script");
        if let Some(branch) = pushed {
            news.hear(&Desk::push("o/scripts", branch));
        }
        let now = Timestamp::UNIX_EPOCH + Duration::from_secs(after);
        duty.pass(&mut told, now).expect("a pass");
        assert!(Mirror::has_newest(&copy));
        let held = copy.run(&["show", &format!("{}:run.sh", Mirror::NEWEST)]);
        assert_eq!(held, format!("send {there}"), "after push {n}");
    }
    copy.run(&["pack-refs", "--all"]);
    assert!(Mirror::has_newest(&copy));
}

/// Breaks: call a pass good while a repository beside does not come, so that nobody hears of it; or wait for a push.
#[test]
fn a_repository_beside_that_does_not_come_is_asked_for_at_the_next_pass() {
    let desk = Desk::new();
    desk.main_of("o/r");
    let head = Desk::commit("a");
    desk.settle(&head);
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let projects = desk.state.path().join("build/projects.toml");
    fs::write(projects, "shop = [\"o/r\", \"o/scripts\"]\n").expect("written");
    let mut told = KeepsNothing;
    let mut pass = |seconds| {
        duty.pass(
            &mut told,
            Timestamp::UNIX_EPOCH + Duration::from_secs(seconds),
        )
    };
    pass(0).expect_err("nothing stands there");
    pass(60).expect_err("nor now");
    let scripts = desk.state.path().join("origin/o/scripts.git");
    fs::create_dir_all(&scripts).expect("a folder");
    scripts.init("trunk");
    fs::write(scripts.join("run.sh"), "send\n").expect("written");
    scripts.commit_all("a script");
    pass(120).expect("it comes");
    assert!(Mirror::has_newest(
        &desk.state.path().join("beside/o/scripts.git")
    ));
}

/// How long a ring may take before the test fails.
const RINGS: Duration = Duration::from_secs(10);
/// How long nothing may ring: nobody tells that no ring comes.
const QUIET: Duration = Duration::from_millis(300);

/// Break: ring for no push, and the traces of a new head wait for the next look.
#[test]
fn a_push_brings_the_next_pass() {
    let desk = Desk::new();
    let (news, heard) = desk.hears();
    let duty = CallersIndex {
        heard,
        ..desk.duty(FakeGitHub::new(), &[])
    };
    let rings = Desk::rings(&duty);
    news.hear(&Desk::push("o/r", "topic"));
    rings.recv_timeout(RINGS).expect("the push");
    assert!(rings.recv_timeout(QUIET).is_err(), "it rang once");
}

/// No server tells of it. Breaks: ring for a push alone; for whatever is written in the tasks; not for its next head; or
/// not for one that stood open before the first look at GitHub, until which nothing is built.
#[test]
fn a_change_that_is_opened_on_this_computer_brings_the_next_pass() {
    let (desk, shop) = (Desk::new(), Shop::new());
    let (_, heard) = IndexNews::of(Arc::clone(&shop.room), Bell::hung().0);
    let duty = CallersIndex {
        heard,
        reviewed: Arc::clone(&shop.open) as Arc<dyn Reviewed>,
        here: shop.open.here.clone(),
        ..desk.duty(FakeGitHub::new(), &[])
    };
    let rings = Desk::rings(&duty);
    let rang_once = || {
        rings.recv_timeout(RINGS).expect("the change");
        shop.write(linked("https://github.com/o/r/pull/12"));
        assert!(rings.recv_timeout(QUIET).is_err(), "it rang once");
    };
    shop.opens(&Desk::commit("b"));
    assert!(rings.recv_timeout(QUIET).is_err(), "nobody looked yet");
    shop.looks();
    rang_once();
    shop.opens(&Desk::commit("c"));
    rang_once();
}

/// The checkout stands on the branch of the change. Breaks: ask GitHub for its main branch or its commits; compile a
/// repository of this computer only where a project names it; or take what is checked out there for its main branch.
#[test]
fn a_change_of_this_computer_is_built_from_its_checkout() {
    let desk = Desk::new();
    let (place, checkout, main) = desk.shop();
    checkout.run(&["checkout", "--quiet", "-b", "brakes"]);
    let head = Desk::merged(&checkout, 2);
    let change = Desk::change(&place, &main, &head);
    let mut duty = desk.duty_here(&place, vec![change]);
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let shop = place.repo.to_string();
    let built = [&main, &head].map(|commit| (shop.clone(), commit.to_string()));
    assert_eq!(desk.compiler.asked(), built);
    let traces = desk.state.path().join("traces");
    assert!(!traces.exists(), "nobody asks for those of a change");
    let newest = desk.state.path().join("copies/this.computer/shop.git");
    assert_eq!(newest.run(&["rev-parse", "trunk"]), main.as_str());
    // The name of a main branch is asked for anew each hour.
    duty.pass(&mut KeepsNothing, Desk::at(61)).expect("a pass");
    assert_eq!(duty.github.take_calls(), BTreeMap::new());
}

/// Break: compare it with the newest commit of the main branch, which holds the head: then it changes nothing, and nobody
/// reads what it brought.
#[test]
fn a_change_that_main_holds_already_is_compared_with_where_it_began() {
    let desk = Desk::new();
    let (place, checkout, main) = desk.shop();
    let head = Desk::merged(&checkout, 2);
    let mut duty = desk.duty_here(&place, vec![Desk::change(&place, &main, &head)]);
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let shelf = Shelf::of(desk.state.path(), &place.repo);
    assert_eq!(shelf.why(&head).expect("a look"), None);
    let shop = place.repo.to_string();
    let built = [&main, &head].map(|commit| (shop.clone(), commit.to_string()));
    assert_eq!(desk.compiler.asked(), built);
}

/// The file names a request by its link. Break: keep the heads in another form, so that the file of an older version
/// does not read and the order begins anew.
#[test]
fn the_order_that_an_older_version_kept_goes_on() {
    let mut yard = Yard::new();
    let open = [1, 2].map(|number| yard.request(number, number as u32 + 1));
    let kept = format!(
        r#"{{"cut":[{{"pr":"https://github.com/o/r/pull/1","sha":"{}"}}],"cut_mains":[],"under_way":null}}"#,
        open[0].head
    );
    let file = yard.desk.state.path().join("index-turns.json");
    fs::write(file, kept).expect("written");
    assert_eq!(yard.pass(0, &open), [Place::Request(2), Place::Request(1)]);
}

/// Break: leave the head of a merged request of texts without an index once a branch goes on from it.
#[test]
fn a_merged_head_of_texts_is_compiled_for_the_branch_that_goes_on_from_it() {
    let merges = [
        &["merge", "--quiet", "--ff-only", "wider"][..],
        &["merge", "--quiet", "--no-ff", "-m", "merged", "wider"],
    ];
    for merge in merges {
        let desk = Desk::new();
        let (origin, first) = desk.main_of("o/r");
        desk.project(&["o/r"]);
        let texts = Desk::texts(&origin, "wider");
        let mut duty = desk.duty(FakeGitHub::new(), &[]);
        let mut pass = |request: UnderReview, minutes| {
            duty.reviewed = Arc::new(Open(vec![request]));
            duty.pass(&mut KeepsNothing, Desk::at(minutes))
                .expect("a pass");
            let asked = desk.compiler.asked().into_iter();
            asked.map(|(_, commit)| commit).collect::<Vec<_>>()
        };
        assert_eq!(pass(desk.request(&texts), 0), [first.to_string()]);
        origin.run(merge);
        origin.run(&["checkout", "--quiet", "wider"]);
        let next = Desk::merged(&origin, 2);
        origin.run(&["update-ref", "refs/pull/7/head", next.as_str()]);
        origin.run(&["checkout", "--quiet", "trunk"]);
        let asked = pass(desk.request(&next), 20);
        assert!(asked.contains(&next.to_string()), "{merge:?}: {asked:?}");
        assert!(
            asked.contains(&texts.to_string()),
            "{merge:?}: base {texts} is not compiled: {asked:?}"
        );
    }
}

/// Breaks: leave the traces as an index with a gap gave them, though the next one lacks something else; or make them again
/// for one that lacks the same.
#[test]
fn an_index_that_reads_more_has_its_traces_made_again() {
    let desk = Desk::new();
    let (_, head) = desk.head_beside_main();
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let keep = |gap: &str| {
        let text =
            format!(r#"{{"commit":"{head}","items":[],"gaps":["{gap}"],"later":true}}"#);
        let index = Index::read(text.as_bytes()).expect("an index");
        let again = Some(Desk::at(1000));
        desk.shelf().keep_until(&index, None, again).expect("kept");
    };
    let gaps = || {
        let traces = desk.traces().read(&head).expect("a look");
        traces.expect("traces").gaps
    };
    let is_due = || {
        let note = desk.shelf().note(&head).expect("a look").expect("a note");
        desk.traces().is_due(&head, &note).expect("an answer")
    };
    desk.compiler.set(|given| given.lacks = true);
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    assert!(!is_due());
    keep("No library.");
    duty.pass(&mut KeepsNothing, Desk::at(1)).expect("a pass");
    assert_eq!(gaps(), ["No library."]);
    keep("No library.");
    assert!(!is_due());
}

/// Breaks: build with features that the settings do not name now; keep the outcome where another set is looked for; build all
/// again, or with no feature, where the settings do not read; or build again what another set of limits alone would read the
/// same.
#[test]
fn a_build_reads_the_code_as_the_settings_say_last() {
    let desk = Desk::new();
    let (_, head) = desk.head_beside_main();
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let mut pass = |minutes| {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        desk.compiler.read_by()
    };
    let with = |feature: &str| ReadBy {
        features: [feature.parse().expect("a feature")].into(),
        ..ReadBy::default()
    };
    desk.compiler.says(Some(ReadBy::default()));
    assert_eq!(pass(0), [ReadBy::default()]);
    desk.compiler.says(Some(with("more")));
    // The head and its base.
    let all = [ReadBy::default(), with("more"), with("more")];
    assert_eq!(pass(100), all, "a new feature");
    assert!(desk.shelf().holds(&head).expect("a look"));
    desk.compiler.says(None);
    assert_eq!(pass(200), all, "the table does not read");
    desk.compiler.says(Some(ReadBy {
        limits: Limits {
            facts_mb: 1 << 10,
            ..Limits::USUAL
        },
        ..with("more")
    }));
    assert_eq!(pass(300), all, "the index is whole");
}

/// Breaks: leave a commit without its index that a build may take more for now; or try it again where nothing grew.
#[test]
fn a_commit_that_met_a_limit_is_read_again_once_that_is_larger() {
    let desk = Desk::new();
    let (_, head) = desk.head_beside_main();
    desk.compiler.refuses("the facts take more than 256 MB");
    let mut duty = desk.duty(FakeGitHub::new(), slice::from_ref(&head));
    let mut pass = |minutes, facts_mb| {
        desk.compiler.says(Some(ReadBy {
            limits: Limits {
                facts_mb,
                ..Limits::USUAL
            },
            ..ReadBy::default()
        }));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        desk.compiler.asked().len()
    };
    assert_eq!(pass(0, 256), 1);
    assert_eq!(pass(100, 256), 1, "nothing grew");
    assert_eq!(pass(200, 128), 1, "it is smaller");
    assert_eq!(pass(300, 512), 2, "it is larger");
    assert_eq!(pass(400, 512), 2, "it was tried with this one");
}
