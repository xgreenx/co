//! The duty that keeps the index of who calls whom at the newest state of main.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    mem,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_callers::{
    Count,
    Index,
    MainBranch,
    Shelf,
    TraceShelf,
    Traces,
    Why,
};
use co_core::{
    Build,
    PullRequestRef,
    Repo,
    Sha,
};
use co_fixtures::github::{
    FakeGitHub,
    Repo as _,
};
use co_github::{
    FetchLogin,
    Mirror,
    Mirrors,
    Source,
};
use co_watch::{
    callersindex::{
        CallersIndex,
        Compiles,
        IndexNews,
        KeepsNothing,
        Main,
        Pace,
        Place,
        Reviewed,
        UnderReview,
        Unmade,
    },
    duty::Duty as _,
    event::GitHubEvent,
    hook::Kind,
    prs::Hears as _,
};
use jiff::Timestamp;
use tempfile::TempDir;

/// The requests under review.
struct Open(Vec<UnderReview>);

impl Reviewed for Open {
    fn repositories(&self) -> BTreeSet<Repo> {
        self.0
            .iter()
            .map(|request| request.pr.repo.clone())
            .collect()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        Some(self.0.clone())
    }
}

/// A compiler that notes what it is asked for.
#[derive(Clone, Default)]
struct Noted(Arc<Mutex<Given>>);

#[derive(Default)]
struct Given {
    busy: bool,
    /// Why it makes no index.
    refuses: Option<String>,
    /// The one commit that gives none; without it all do.
    refused: Option<Sha>,
    /// Whether that may pass.
    may_pass: bool,
    /// What stands in each index that it makes.
    items: String,
    /// The first letters of each commit it was asked for, with its repository.
    asked: Vec<(String, String)>,
    /// The folder of each, and who waited for it.
    places: Vec<(Place, Pace)>,
    /// The repositories whose builds alone it was last told to keep, with their requests.
    kept: Option<BTreeMap<Repo, BTreeSet<u64>>>,
}

impl Noted {
    fn set(&self, change: impl FnOnce(&mut Given)) {
        change(&mut self.0.lock().expect("it"));
    }

    fn asked(&self) -> Vec<(String, String)> {
        self.0.lock().expect("it").asked.clone()
    }
}

impl Compiles for Noted {
    fn is_busy(&self) -> bool {
        self.0.lock().expect("it").busy
    }

    fn index(
        &self,
        repo: &Repo,
        at: (Place, Pace),
        copy: &Path,
        commit: &Sha,
    ) -> Result<Index, Unmade> {
        // The copy holds the commit.
        copy.to_owned().run(&["cat-file", "-e", commit.as_str()]);
        let mut given = self.0.lock().expect("it");
        given.asked.push((repo.to_string(), commit.to_string()));
        given.places.push(at);
        let gives_none = given.refused.as_ref().is_none_or(|one| one == commit);
        match given.refuses.as_ref().filter(|_| gives_none) {
            Some(why) => Err(match given.may_pass {
                true => Unmade::ForNow(why.clone()),
                false => Unmade::ByCommit(why.clone()),
            }),
            None => Ok(Index::read(Desk::index(commit, &given.items).as_bytes())
                .expect("an index")),
        }
    }

    fn keep_only(&self, open: &BTreeMap<Repo, BTreeSet<u64>>) {
        self.set(|given| given.kept = Some(open.clone()));
    }
}

/// A folder of indexes, and the repositories they are made of.
struct Desk {
    compiler: Noted,
    state: TempDir,
    repo: Repo,
}

impl Desk {
    fn new() -> Desk {
        Desk {
            compiler: Noted::default(),
            state: tempfile::tempdir().expect("a folder"),
            repo: "o/r".parse().expect("a repository"),
        }
    }

    fn commit(name: &str) -> Sha {
        name.repeat(40).parse().expect("a commit")
    }

    /// The repository `repo` at GitHub, with one commit on its main branch.
    fn main_of(&self, repo: &str) -> (PathBuf, Sha) {
        let origin = self.state.path().join(format!("origin/{repo}.git"));
        fs::create_dir_all(origin.join("src")).expect("a folder");
        origin.init("trunk");
        for file in ["Cargo.toml", "Cargo.lock"] {
            fs::write(origin.join(file), "").expect("written");
        }
        (origin.clone(), Desk::merged(&origin, 1))
    }

    /// The project `o/r`, whose main branch has an index, and a head that begins from there.
    fn head_beside_main(&self) -> (PathBuf, Sha) {
        let (origin, main) = self.main_of("o/r");
        self.project(&["o/r"]);
        let index = Index::read(Desk::index(&main, "").as_bytes()).expect("an index");
        self.shelf().keep(&index, None).expect("kept");
        let head = Desk::head(&origin, 2);
        (origin, head)
    }

    /// The commit that has `size` give `n`.
    fn merged(origin: &Path, n: u32) -> Sha {
        let text = format!("fn size() {{\n    {n};\n}}\n");
        fs::write(origin.join("src/lib.rs"), text).expect("written");
        let origin = origin.to_owned();
        origin.commit_all("a change").parse().expect("a commit")
    }

    /// Makes `repos` those of a project.
    fn project(&self, repos: &[&str]) {
        let build = self.state.path().join("build");
        fs::create_dir_all(&build).expect("a folder");
        fs::write(build.join("projects.toml"), format!("shop = {repos:?}\n"))
            .expect("written");
    }

    fn at(minutes: u64) -> Timestamp {
        Timestamp::UNIX_EPOCH + Duration::from_secs(minutes * 60)
    }

    fn shelf(&self) -> Shelf {
        Shelf::of(self.state.path(), &self.repo)
    }

    /// Why the newest commit has no index.
    fn missing(&self) -> Option<String> {
        let shelf = self.shelf();
        match shelf.main().expect("a look")? {
            MainBranch::At(newest) => shelf.why(&newest).expect("a look"),
            MainBranch::Unread(why) => Some(Why::Hindered(why)),
        }
        .map(|why| why.to_string())
    }

    fn origin(&self) -> Source {
        Source {
            address: format!("file://{}/", self.state.path().join("origin").display()),
            protocol: "file",
            login: FetchLogin::Nobody,
        }
    }

    /// The duty with one request, that GitHub told at the start of a main branch called `as-it-was`.
    fn duty_as_it_was(&self) -> CallersIndex<FakeGitHub> {
        let head = Desk::commit("b");
        self.settle(&head);
        let mut duty = self.duty(FakeGitHub::new(), slice::from_ref(&head));
        let main = Main {
            name: "as-it-was".to_owned(),
            asked: Desk::at(0),
        };
        duty.mains.insert(self.repo.clone(), main);
        duty
    }

    fn duty(&self, github: FakeGitHub, heads: &[Sha]) -> CallersIndex<FakeGitHub> {
        let open = heads.iter().map(|head| self.request(head));
        let (news, heard) = IndexNews::of();
        drop(news);
        let build = self.state.path().join("build");
        if !build.exists() {
            fs::create_dir(&build).expect("a folder");
            fs::write(build.join("projects.toml"), "").expect("written");
        }
        CallersIndex {
            github: Arc::new(github),
            state: self.state.path().to_owned(),
            mirrors: Mirrors {
                folder: self.state.path().join("copies"),
                source: self.origin(),
            },
            beside: Mirrors {
                folder: self.state.path().join("beside"),
                source: self.origin(),
            },
            newest: BTreeMap::new(),
            build: Build::at(build),
            reviewed: Arc::new(Open(open.collect())),
            heard,
            compiler: Box::new(self.compiler.clone()),
            mains: BTreeMap::new(),
            looked: BTreeMap::new(),
            waits: BTreeMap::new(),
            stranger_waits: None,
        }
    }

    /// Request 7 of ours at `head`.
    fn request(&self, head: &Sha) -> UnderReview {
        UnderReview {
            pr: self.pr(),
            head: head.clone(),
            base: "trunk".to_owned(),
            ours: true,
            opener: "us".into(),
            draft: false,
        }
    }

    /// The same, opened by a stranger.
    fn stranger_s(&self, head: &Sha) -> UnderReview {
        UnderReview {
            ours: false,
            opener: "stranger".into(),
            ..self.request(head)
        }
    }

    /// What GitHub tells of a push to `branch` of `repo`.
    fn push(repo: &str, branch: &str) -> GitHubEvent {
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

    /// Keeps all that the duty makes for a request at `head`.
    fn settle(&self, head: &Sha) {
        self.traces().keep(&Desk::traces_of(head)).expect("kept");
        let index = Index::read(Desk::index(head, "").as_bytes()).expect("an index");
        self.shelf().keep(&index, None).expect("kept");
    }

    /// The commit of request 7, whose branch leaves the main one of `origin` where that stands, and that gives `n`.
    fn head(origin: &Path, n: u32) -> Sha {
        let origin = origin.to_owned();
        origin.run(&["checkout", "--quiet", "-B", "wider"]);
        let head = Desk::merged(&origin, n);
        origin.run(&["update-ref", "refs/pull/7/head", head.as_str()]);
        origin.run(&["checkout", "--quiet", "trunk"]);
        head
    }

    fn traces_of(head: &Sha) -> Traces {
        let text = format!(
            r#"{{"form":1,"head":"{head}","index":"{head}","items":[],"calls":[]}}"#
        );
        Traces::read(text.as_bytes()).expect("traces")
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

/// Breaks: compile beside the queue's runs at once; or never while some go on.
#[test]
fn a_build_waits_an_hour_for_the_queue() {
    let desk = Desk::new();
    desk.main_of("o/r");
    desk.project(&["o/r"]);
    desk.compiler.set(|given| given.busy = true);
    let mut duty = desk.duty(FakeGitHub::new(), &[Desk::commit("b")]);
    for (minutes, asked) in [(0, 0), (30, 0), (59, 0), (60, 1)] {
        // The request's own head is at no repository, so its traces fail.
        let _ = duty.pass(&mut KeepsNothing, Desk::at(minutes));
        assert_eq!(desk.compiler.asked().len(), asked, "after {minutes}");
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
    assert!(!desk.traces().holds(&head).expect("a look"));
    fs::rename(&origin, origin.with_extension("away")).expect("moved");
    duty.pass(&mut KeepsNothing, Desk::at(1))
        .expect("nothing is fetched again");
}

/// Requests that nobody read yet, as after the start of the daemon.
struct Unread;

impl Reviewed for Unread {
    fn repositories(&self) -> BTreeSet<Repo> {
        ["o/r".parse().expect("a repository")].into()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        None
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
    let known = mem::replace(&mut duty.reviewed, Arc::new(Unread));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    assert_eq!(kept(), None);
    duty.reviewed = known;
    duty.pass(&mut KeepsNothing, Desk::at(1)).expect("a pass");
    assert_eq!(kept(), Some([(desk.repo.clone(), [7].into())].into()));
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

/// Breaks: have the compiler try a commit without a workspace of cargo; take a missing lock file for code in another
/// language, or tell a reviewer of code in another language as of a fault; or leave the repository alone once a workspace
/// came.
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
    fs::remove_file(origin.join("Cargo.lock")).expect("gone");
    let without = Desk::merged(&origin, 2);
    pass(0);
    assert_eq!(
        desk.missing(),
        Some(
            "this repository holds a `Cargo.toml` and no `Cargo.lock` beside one: commit it"
                .to_owned()
        )
    );
    desk.compiler.set(|given| given.busy = false);
    fs::remove_file(origin.join("Cargo.toml")).expect("gone");
    Desk::merged(&origin, 3);
    pass(10);
    let why = |commit: &Sha| desk.shelf().why(commit).expect("a look");
    let nobody_s = Desk::commit("c");
    assert_eq!(why(&nobody_s), Some(Why::NoCode), "of all its commits");
    assert!(matches!(why(&without), Some(Why::Hindered(_))), "its own");
    assert_eq!(desk.compiler.asked(), []);
    for file in ["Cargo.toml", "Cargo.lock"] {
        fs::write(origin.join(file), "").expect("written");
    }
    let whole = Desk::merged(&origin, 4);
    pass(20);
    assert_eq!(
        desk.compiler.asked(),
        [("o/r".to_owned(), whole.to_string())]
    );
    assert_eq!(desk.missing(), None);
}

/// Break: compile what anybody links: its build scripts run here.
#[test]
fn the_code_of_a_repository_of_no_project_is_never_compiled() {
    let desk = Desk::new();
    desk.main_of("o/r");
    desk.project(&["o/other"]);
    let mut duty = desk.duty(FakeGitHub::new(), &[Desk::commit("b")]);
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    assert_eq!(desk.compiler.asked(), []);
    assert_eq!(
        desk.missing().as_deref(),
        Some("the repository stands in no project of `projects.toml`")
    );
}

/// Breaks: trace it by the index of main; or leave it to the pass after that of its build.
#[test]
fn a_request_is_traced_by_the_index_of_its_head() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let size = r#"{"name":"size","at":{"file":"src/lib.rs","line":1},"first":1,"last":3,"is_type":false,"test":false,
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
    let places = desk.compiler.0.lock().expect("it").places.clone();
    assert_eq!(
        places,
        [
            (Place::Main, Pace::Awaited),
            (Place::Request(7), Pace::Awaited)
        ]
    );

    let next = Desk::head(&origin, 4);
    duty.reviewed = Arc::new(Open(vec![desk.request(&next)]));
    duty.pass(&mut KeepsNothing, Desk::at(2)).expect("a pass");
    let shelf = desk.shelf();
    assert!(shelf.holds(&next).expect("a look"));
    let note = shelf.note(&next).expect("a look").expect("it is read");
    assert_eq!(note.base, Some(main), "what it is compared with");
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

/// Breaks: compile a head that a stranger wrote as one of ours: what its build prints is then told in its own words; keep what
/// it gave beside ours; build it again; or leave it without its traces.
#[test]
fn a_stranger_s_head_is_built_as_other_people_s() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::head(&origin, 2);
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Open(vec![desk.stranger_s(&head)]));
    for minutes in [0, 1] {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
    }
    let made = |commit: &Sha| ("o/r".to_owned(), commit.to_string());
    assert_eq!(desk.compiler.asked(), [made(&first), made(&head)]);
    let places = desk.compiler.0.lock().expect("it").places.clone();
    assert_eq!(
        places,
        [
            (Place::Main, Pace::AtLeisure),
            (Place::Stranger(7), Pace::AtLeisure)
        ]
    );
    let shelf = desk.shelf();
    let kept =
        [&shelf, &shelf.stranger_s(7)].map(|one| one.holds(&head).expect("a look"));
    assert_eq!(kept, [false, true]);
    assert!(desk.traces().holds(&head).expect("a look"));
}

/// Breaks: build a stranger's draft; build two of theirs in one pass, or before ours; let one author have more than three
/// builds in a day; count them in memory alone, or after the build; or never forget them.
#[test]
fn the_builds_of_strangers_come_last_and_are_counted() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let heads: Vec<Sha> = (2..9).map(|n| Desk::head(&origin, n)).collect();
    let by = |author: &str, number: u64, draft: bool| {
        let head = &heads[usize::try_from(number).expect("small")];
        origin.run(&[
            "update-ref",
            &format!("refs/pull/{number}/head"),
            head.as_str(),
        ]);
        UnderReview {
            pr: format!("https://github.com/o/r/pull/{number}")
                .parse()
                .expect("a request"),
            opener: author.into(),
            draft,
            ..desk.stranger_s(head)
        }
    };
    let ours = UnderReview {
        ours: true,
        ..by("us", 6, false)
    };
    let open = vec![
        by("ann", 0, true),
        by("ann", 1, false),
        by("ann", 2, false),
        by("ann", 3, false),
        by("ann", 4, false),
        by("bob", 5, false),
        ours,
    ];
    let mut built = 0;
    let mut pass = |minutes: u64| {
        // The daemon starts again before each.
        let mut duty = desk.duty(FakeGitHub::new(), &[]);
        duty.reviewed = Arc::new(Open(open.clone()));
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        let places = desk.compiler.0.lock().expect("it").places.clone();
        let new = places[built..].iter().map(|(place, _)| *place).collect();
        built = places.len();
        new
    };
    let passes: Vec<Vec<Place>> = [0, 1, 2, 3, 4, 1439, 1440].map(&mut pass).into();
    assert_eq!(
        passes,
        [
            vec![Place::Main, Place::Request(6), Place::Stranger(1)],
            vec![Place::Stranger(5)],
            vec![Place::Stranger(2)],
            vec![Place::Stranger(3)],
            vec![],
            vec![],
            vec![Place::Stranger(4)],
        ]
    );
}

/// Ten people have a request each. Break: count each author alone.
#[test]
fn many_strangers_get_eight_builds_a_day_together() {
    let desk = Desk::new();
    let (origin, _) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let head = Desk::head(&origin, 2);
    let open = (10..20_u64).map(|number| {
        origin.run(&[
            "update-ref",
            &format!("refs/pull/{number}/head"),
            head.as_str(),
        ]);
        UnderReview {
            pr: format!("https://github.com/o/r/pull/{number}")
                .parse()
                .expect("a request"),
            opener: format!("person-{number}").as_str().into(),
            ..desk.stranger_s(&head)
        }
    });
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Open(open.collect()));
    for minutes in 0..12 {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
    }
    // The first is main's.
    assert_eq!(desk.compiler.asked().len(), 1 + 8);
}

/// Breaks: build a stranger's head beside the runs of the queue; never while some go on; or try it again after a failure that may pass.
#[test]
fn a_stranger_s_head_waits_an_hour_for_the_queue() {
    let desk = Desk::new();
    let (origin, first) = desk.main_of("o/r");
    desk.project(&["o/r"]);
    let index = Index::read(Desk::index(&first, "").as_bytes()).expect("an index");
    desk.shelf().keep(&index, None).expect("kept");
    let head = Desk::head(&origin, 2);
    desk.compiler.set(|given| {
        given.busy = true;
        given.refuses = Some("the disk is full".to_owned());
        given.may_pass = true;
    });
    let mut duty = desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Open(vec![desk.stranger_s(&head)]));
    for (minutes, asked) in [(0, 0), (59, 0), (60, 1), (61, 1)] {
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        assert_eq!(desk.compiler.asked().len(), asked, "after {minutes}");
    }
    desk.compiler.set(|given| given.busy = false);
    duty.pass(&mut KeepsNothing, Desk::at(3 * 24 * 60))
        .expect("a pass");
    assert_eq!(desk.compiler.asked().len(), 1, "it is tried once");
    let why = desk.shelf().stranger_s(7).why(&head).expect("a look");
    assert_eq!(why, Some(Why::Hindered("the disk is full".to_owned())));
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
    for (request, shelf) in [
        (desk.request(&head), desk.shelf()),
        (desk.stranger_s(&head), desk.shelf().stranger_s(7)),
    ] {
        duty.reviewed = Arc::new(Open(vec![UnderReview {
            base: "below".to_owned(),
            ..request
        }]));
        duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
        let note = shelf.note(&head).expect("a look").expect("it is read");
        assert_eq!(note.base.as_ref(), Some(&first));
    }
    let made = |commit: &Sha| ("o/r".to_owned(), commit.to_string());
    assert_eq!(
        desk.compiler.asked(),
        [made(&first), made(&head), made(&head)]
    );
}

/// Break: end the pass at the first repository that does not answer.
#[test]
fn a_repository_that_does_not_come_keeps_no_other_back() {
    let desk = Desk::new();
    let (_, there) = desk.main_of("p/q");
    desk.project(&["o/r", "p/q"]);
    let request = |repo: &str| UnderReview {
        pr: format!("https://github.com/{repo}/pull/7")
            .parse()
            .expect("a request"),
        head: Desk::commit("b"),
        base: "trunk".to_owned(),
        ours: true,
        opener: "us".into(),
        draft: false,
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
    let (news, heard) = IndexNews::of();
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

/// Break: ring for no push, and the traces of a new head wait for the next look.
#[test]
fn a_push_brings_the_next_pass() {
    let desk = Desk::new();
    let (news, heard) = IndexNews::of();
    let duty = CallersIndex {
        heard,
        ..desk.duty(FakeGitHub::new(), &[])
    };
    let mut bell = duty.news().expect("news").expect("a bell");
    news.hear(&Desk::push("o/r", "topic"));
    bell.wait().expect("the push");
    drop(news);
    assert!(bell.wait().is_err(), "it rang once");
}
