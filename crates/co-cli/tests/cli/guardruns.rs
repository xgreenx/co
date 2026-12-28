//! The duty that has the new guards of a request tried by itself: which requests, and once.

use std::{
    collections::BTreeSet,
    fs,
    os::unix::process::ExitStatusExt as _,
    path::PathBuf,
    process::ExitStatus,
    sync::Arc,
};

use co_callers::{
    Index,
    Shelf,
};
use co_cli::cmd::daemon::guardruns::{
    GuardRuns,
    GuardRunsTold,
};
use co_core::{
    At,
    Build,
    Done,
    PrState,
    Repo,
    RunError,
    Sha,
};
use co_fixtures::{
    github::{
        APP_LOGIN,
        FakeGitHub,
        Repo as _,
        TRUNK,
    },
    tasks::{
        REPO,
        TaskFolder,
        URL,
    },
};
use co_github::{
    Copies,
    FetchLogin,
    Mirrors,
    Source,
    github::{
        login::Login,
        pull_request::Head,
    },
};
use co_lints::{
    Answers,
    Reader,
};
use co_messages::members::KeptStaff;
use co_run::{
    Entry,
    Runs,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
    },
    store::StoreError,
};
use co_watch::{
    callersindex::{
        Reviewed,
        UnderReview,
    },
    duty::Duty as _,
    lints::Linter,
};
use jiff::Timestamp;
use tempfile::TempDir;

/// Reads no file: the index alone tells of a guard.
struct Unasked;

impl Answers for Unasked {
    fn answer(&self, _: Vec<u8>) -> Result<Done, RunError> {
        panic!("no text is parsed for the guards")
    }
}

/// The one request under review.
struct Open(UnderReview);

impl Reviewed for Open {
    fn repositories(&self) -> BTreeSet<Repo> {
        [self.0.pr.repo.clone()].into()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        Some(vec![self.0.clone()])
    }
}

/// The staffed task, whose developer wrote PR 9: it adds a guard to the contract of a repository that GitHub serves.
struct Case {
    folder: TempDir,
    tasks: TaskFolder,
    base: Sha,
    head: Sha,
    told: GuardRunsTold,
}

impl Case {
    /// The address that GitHub gives `login` for its commits.
    fn mail(login: &str) -> String {
        format!("1+{login}@users.noreply.github.com")
    }

    fn new() -> Case {
        let tasks = TaskFolder::open();
        tasks.staffed();
        Case::in_tasks(tasks)
    }

    fn in_tasks(tasks: TaskFolder) -> Case {
        let folder = tempfile::tempdir().expect("a folder");
        let origin = folder.path().join("origin").join(format!("{REPO}.git"));
        fs::create_dir_all(&origin).expect("the repository");
        origin.init(TRUNK);
        let nobody = Sha::try_from("0".repeat(40)).expect("a commit");
        let mut case = Case {
            folder,
            tasks,
            base: nobody.clone(),
            head: nobody,
            told: GuardRunsTold::default(),
        };
        // Whoever wrote what the default branch holds, the owner let it in.
        case.base = case.commit("grace", "one\nthree\n");
        case.keeps(&case.base.clone(), "");
        case.push(APP_LOGIN, "one\ntwo\nthree\n");
        let build = case.path("build");
        fs::create_dir(&build).expect("the settings");
        fs::write(build.join("lints.toml"), "").expect("the settings");
        let lanes = format!(
            "programs = []\n[leaves]\nrepositories = [\"{REPO}\"]\nprograms = [\"forge test\"]\nunseen = []\nthreads = 4\n"
        );
        fs::write(build.join("lanes.toml"), lanes).expect("the settings");
        case
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// A commit of the contract's `text` in the repository, by `login`.
    fn commit(&self, login: &str, text: &str) -> Sha {
        let origin = self.path("origin").join(format!("{REPO}.git"));
        fs::write(origin.join("End.sol"), text).expect("a contract");
        origin.run(&["add", "End.sol"]);
        let mail = Case::mail(login);
        let ran = std::process::Command::new("git")
            .args(["commit", "-q", "-m", "a contract"])
            .current_dir(&origin)
            .envs([
                ("GIT_AUTHOR_NAME", login),
                ("GIT_AUTHOR_EMAIL", &mail),
                ("GIT_COMMITTER_NAME", login),
                ("GIT_COMMITTER_EMAIL", &mail),
            ])
            .status();
        assert_eq!(ran.expect("git runs"), ExitStatus::from_raw(0));
        origin.head().parse().expect("a commit")
    }

    /// The same as the request's head, whose index is there, with the guard on its second line.
    fn push(&mut self, login: &str, text: &str) {
        self.head = self.commit(login, text);
        self.keeps(
            &self.head,
            r#"{"folder":"","file":"End.sol","line":2,"within":"End.end","words":"revert()","off":{"Statement":4}}"#,
        );
    }

    fn shelf(&self) -> Shelf {
        Shelf::of(&self.path("state"), &REPO.parse().expect("a repository"))
    }

    fn keeps(&self, commit: &Sha, guards: &str) {
        let index = format!(
            r#"{{"commit":"{commit}","items":[],"lints":{{"finds":[],"stored":[],"copies":[],"uncalled":[],
                "contracts":{{"read":["End.sol"],"places":[]}},"guards":[{guards}]}}}}"#
        );
        let index = Index::read(index.as_bytes()).expect("an index");
        self.shelf().keep(&index, None).expect("kept");
    }

    /// GitHub, where the request is ours and ready.
    fn github(&self) -> FakeGitHub {
        let mut github = FakeGitHub::default();
        github.add(URL, self.head.as_str(), &[]);
        let request = github.prs.get_mut(URL).expect("the request");
        request.base_sha = Some(self.base.clone());
        github.head_states.insert(
            URL.to_owned(),
            Head {
                sha: self.head.clone(),
                additions: 1,
                deletions: 0,
                files: 1,
                state: PrState::Open,
                draft: false,
                fork: false,
                author: Login::from(APP_LOGIN),
                member: false,
                base: TRUNK.to_owned(),
                deleted_base: None,
                asked: Vec::new(),
            },
        );
        github
    }

    /// One pass over `github`: every run of the queue after it. The process of each ends at once, so it is a dead one.
    fn pass(&mut self, github: FakeGitHub) -> Vec<Entry> {
        let source = Source {
            address: format!("file://{}/", self.path("origin").display()),
            protocol: "file",
            login: FetchLogin::Nobody,
        };
        let runs = Runs::at(self.path("runs")).expect("the queue");
        let mut duty = GuardRuns {
            github: Arc::new(github),
            linter: Linter {
                copies: Arc::new(Copies::of(Mirrors {
                    folder: self.path("copies"),
                    source,
                    forks: Arc::default(),
                })),
                reader: Reader(Arc::new(Unasked)),
                state: self.path("state"),
                build: Build::at(self.path("build")),
            },
            reviewed: Arc::new(Open(UnderReview {
                pr: URL.parse().expect("a request"),
                head: self.head.clone(),
                base: TRUNK.to_owned(),
                ours: true,
                draft: false,
                pushed: None,
            })),
            staff: Arc::new(KeptStaff::of(Arc::clone(self.tasks.shared().reading()))),
            runs: runs.clone(),
            co: "/usr/bin/true".into(),
        };
        let tells = duty.pass(&mut self.told, Timestamp::now()).expect("a pass");
        assert_eq!(tells, [], "the run's end tells the author");
        runs.added_since(At::from(Timestamp::UNIX_EPOCH))
            .expect("the runs")
    }
}

/// Breaks: add a run at each pass, against whoever took the first out or after it died; add one for a later push; or name
/// another commit, the guards by their numbers alone, or nobody who hears of the end.
#[test]
fn the_guards_of_a_ready_request_are_tried_once() {
    let mut case = Case::new();
    let runs = case.pass(case.github());
    let [run] = runs.as_slice() else {
        panic!("one run: {runs:?}")
    };
    assert_eq!(run.what.owner, "dry-developer");
    assert_eq!(run.what.commit.as_ref(), Some(&case.head));
    assert!(run.what.server.is_some(), "this machine never takes it");
    let turn = run.what.in_turn.as_ref().expect("the guards");
    assert_eq!(turn.names, ["End.sol:2 End.end: revert()"]);
    assert_eq!(case.pass(case.github()).len(), 1);

    let told = std::mem::take(&mut case.told);
    assert_eq!(case.pass(case.github()).len(), 1, "the daemon ended first");
    assert_eq!(case.told, told);

    case.push(APP_LOGIN, "one\ntwo\nthree\nfour\n");
    assert_eq!(case.pass(case.github()).len(), 1, "a push starts nothing");
}

/// Breaks: run the tests of a request from a fork, of a bot's or of a person's from a branch of the repository, of a draft or
/// of a closed one; take the head of one answer for that of another; or start where GitHub did not answer.
#[test]
fn what_github_does_not_name_ours_and_ready_is_not_tried() {
    let mut case = Case::new();
    let changes: [(&str, fn(&mut Head)); 6] = [
        ("a fork", |head| head.fork = true),
        ("a bot", |head| head.author = Login::from("dependabot[bot]")),
        ("a person", |head| head.author = Login::from("grace")),
        ("a draft", |head| head.draft = true),
        ("closed", |head| head.state = PrState::Closed),
        ("pushed since", |head| {
            head.sha = Sha::try_from("1".repeat(40)).expect("a commit")
        }),
    ];
    for (name, change) in changes {
        let mut github = case.github();
        change(github.head_states.get_mut(URL).expect("the request"));
        assert_eq!(case.pass(github).len(), 0, "{name}");
    }
    let mut github = case.github();
    github.head_states.clear();
    assert_eq!(case.pass(github).len(), 0, "no answer");
    let mut github = case.github();
    github.prs.get_mut(URL).expect("the request").base = "beside".to_owned();
    assert_eq!(case.pass(github).len(), 0, "into another branch");
    assert_eq!(case.told, GuardRunsTold::default());
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Break: take a commit of somebody else in a request of ours for ours.
#[test]
fn a_commit_of_others_in_a_request_of_ours_is_not_run() {
    let mut case = Case::new();
    case.push("grace", "one\ntwo\nthree\nfour\n");
    case.push(APP_LOGIN, "one\ntwo\nthree\nfour\nfive\n");
    assert_eq!(case.pass(case.github()).len(), 0);
}

/// Breaks: start a run in the name of nobody on the staff; start one while the owner's stop holds its author's work; or
/// forget the request that waited for the lift.
#[test]
fn a_run_needs_a_member_whose_work_goes_on() {
    let mut nobody_s = Case::in_tasks(TaskFolder::open());
    assert_eq!(nobody_s.pass(nobody_s.github()).len(), 0);

    let mut case = Case::new();
    let staff = |case: &Case, change: Change| {
        let line = change.line().expect("a line");
        case.tasks
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("a write");
    };
    let at = At::from(Timestamp::now());
    let entry = "0a1b2c3d-0000-4000-8000-000000000003".to_owned();
    staff(
        &case,
        Change::Held {
            at,
            entry: entry.clone(),
            words: "stop all work but this".to_owned(),
            except: ["T-9999".to_owned()].into(),
        },
    );
    assert_eq!(case.pass(case.github()).len(), 0);
    assert_eq!(case.told, GuardRunsTold::default());
    staff(
        &case,
        Change::Lifted {
            at: At::from(Timestamp::now()),
            entry,
            words: "go on".to_owned(),
            stops: None,
        },
    );
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Break: ask GitHub, or drop the request, before the compiler read its head.
#[test]
fn a_head_without_its_index_waits() {
    let mut case = Case::new();
    let read = case.head.clone();
    case.head = case.commit(APP_LOGIN, "one\ntwo\nthree\nfour\n");
    let mut silent = case.github();
    silent.head_states.clear();
    assert_eq!(case.pass(silent).len(), 0);
    assert_eq!(case.told, GuardRunsTold::default());
    case.head = read;
    assert_eq!(case.pass(case.github()).len(), 1);
}
