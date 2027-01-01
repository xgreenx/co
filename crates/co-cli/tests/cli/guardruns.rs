//! The duty that has the new guards of a request tried by itself: which requests, and once.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    sync::Arc,
};

use co_callers::{
    Index,
    NoIndex,
    Shelf,
    Why,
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
        Batch,
        FakeGitHub,
        Repo as _,
        TRUNK,
    },
    tasks::{
        REPO,
        TaskFolder,
        URL,
        session,
    },
};
use co_github::{
    Copies,
    FetchLogin,
    Mirrors,
    Source,
    github::{
        login::Login,
        pull_request::{
            Head,
            Size,
        },
        touched::{
            Committed,
            Touched,
        },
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
    What,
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
        ReviewBase,
        Reviewed,
        UnderReview,
    },
    duty::Duty as _,
    guests::{
        Guests,
        READ,
    },
    lints::Linter,
    recorded::{
        AddError,
        Adds,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

/// The guard on the second line of the contract.
const GUARD: &str = r#"{"folder":"","file":"End.sol","line":2,"within":"End.end","words":"revert()","decides":"","off":{"Statement":4},"word":"Random"}"#;

/// Makes GitHub tell something else of a request.
type Changes = fn(&mut Head);

/// Reads no file: the index alone tells of a guard.
struct Unasked;

impl Answers for Unasked {
    fn answer(&self, _: Vec<u8>) -> Result<Done, RunError> {
        panic!("no text is parsed for the guards")
    }
}

/// The queue, whose runs get no process.
struct Adding(Runs);

impl Adds for Adding {
    fn add(&self, what: What, now: Timestamp) -> Result<u64, AddError> {
        Ok(self.0.add(what, now.into())?.id())
    }
}

/// The one request under review, and whether its repository is read. That of another one is not.
struct Open(UnderReview, bool);

impl Reviewed for Open {
    fn repositories(&self) -> BTreeSet<Repo> {
        let other = "acme/unread".parse().expect("a repository");
        [self.0.name.repo().clone(), other].into()
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        (self.1 && repo == self.0.name.repo()).then(|| vec![self.0.clone()])
    }
}

/// The staffed task, whose developer wrote PR 9: it adds a guard to the contract of a repository that GitHub serves.
struct Case {
    folder: TempDir,
    tasks: TaskFolder,
    base: Sha,
    head: Sha,
    /// Whether the daemon has the request for one of ours, and for a draft.
    known: (bool, bool),
    /// The branch that the daemon has the request go into.
    into: String,
    /// Whether the requests of its repository are known.
    is_read: bool,
    told: GuardRunsTold,
}

impl Case {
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
        fs::write(origin.join("foundry.toml"), "").expect("a project of contracts");
        let nobody = Sha::try_from("0".repeat(40)).expect("a commit");
        let mut case = Case {
            folder,
            tasks,
            base: nobody.clone(),
            head: nobody,
            known: (true, false),
            into: TRUNK.to_owned(),
            is_read: true,
            told: GuardRunsTold::default(),
        };
        case.base = case.commit("one\nthree\n");
        case.keeps(&case.base.clone(), "");
        case.push("one\ntwo\nthree\n");
        let build = case.path("build");
        fs::create_dir(&build).expect("the settings");
        fs::write(build.join("lints.toml"), "").expect("the settings");
        case.keeps_here("");
        case
    }

    /// Lets the runs of every repository go to the other machine but those that `here`, a list in quotes, names.
    fn keeps_here(&self, here: &str) {
        let lanes = format!(
            "programs = []\n[leaves]\nmachine = \"server\"\nhere = [{here}]\nunseen = []\nthreads = 4\n"
        );
        let path = self.path("build").join("lanes.toml");
        fs::write(path, lanes).expect("the settings");
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// A commit of the contract's `text` in the repository.
    fn commit(&self, text: &str) -> Sha {
        let origin = self.path("origin").join(format!("{REPO}.git"));
        fs::write(origin.join("End.sol"), text).expect("a contract");
        origin.commit_all("a contract").parse().expect("a commit")
    }

    /// The same as the request's head, whose index is there, with the guard on its second line.
    fn push(&mut self, text: &str) {
        self.head = self.commit(text);
        let reads = text.contains("prevrandao");
        self.keeps_index(&self.head, GUARD, if reads { "\"End.sol\"" } else { "" });
    }

    fn shelf(&self) -> Shelf {
        Shelf::of(&self.path("state"), &REPO.parse().expect("a repository"))
    }

    fn keeps(&self, commit: &Sha, guards: &str) {
        self.keeps_index(commit, guards, "");
    }

    /// Keeps the index of `commit` with these guards, and with these files as those that read the word of the block.
    fn keeps_index(&self, commit: &Sha, guards: &str, read_word: &str) {
        let index = format!(
            r#"{{"commit":"{commit}","items":[],"lints":{{"finds":[],"stored":[],"copies":[],"uncalled":[],
                "contracts":{{"read":["End.sol"],"places":[]}},"guards":[{guards}],"read_word":[{read_word}]}}}}"#
        );
        let index = Index::read(index.as_bytes()).expect("an index");
        let base = (*commit != self.base).then_some(&self.base);
        self.shelf().keep(&index, base).expect("kept");
    }

    /// Commits by the accounts `by`, the last one of which is `head`.
    fn written(head: &Sha, by: &[Option<&str>]) -> Touched {
        let commit = |by: &Option<&str>| Committed {
            sha: head.clone(),
            at: At::from(Timestamp::UNIX_EPOCH),
            by: by.map(Login::from),
        };
        Touched {
            commits: by.iter().map(commit).collect(),
            notes: Vec::new(),
        }
    }

    /// GitHub, where the request is ours and ready.
    fn github(&self) -> FakeGitHub {
        let mut github = FakeGitHub::default();
        let touched = Case::written(&self.head, &[Some(APP_LOGIN)]);
        github.touched.insert(URL.to_owned(), touched);
        github.add(URL, self.head.as_str(), &[]);
        let request = github.prs.get_mut(URL).expect("the request");
        request.base_sha = Some(self.base.clone());
        github.head_states.insert(
            URL.to_owned(),
            Head {
                sha: self.head.clone(),
                title: "Keys that turn".to_owned(),
                ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
                size: Size {
                    files: 1,
                    added: 1,
                    removed: 0,
                },
                state: PrState::Open,
                draft: false,
                fork: false,
                author: Login::from(APP_LOGIN),
                member: false,
                base: TRUNK.to_owned(),
                branch: "feature".to_owned(),
                deleted_base: None,
                asked: Vec::new(),
            },
        );
        github
    }

    /// A line of the staff's log.
    fn staff(&self, change: Change) {
        let line = change.line().expect("a line");
        self.tasks
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("a write");
    }

    /// GitHub that fails whoever asks it.
    fn silent(&self) -> FakeGitHub {
        let mut github = self.github();
        github.failing.insert(Batch::Heads);
        github
    }

    /// One pass over `github`: every run of the queue after it. None has a process, so each is a dead one.
    fn pass(&mut self, github: FakeGitHub) -> Vec<Entry> {
        let source = Source {
            address: format!("file://{}/", self.path("origin").display()),
            protocol: "file",
            login: FetchLogin::Nobody,
            checkouts: Default::default(),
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
                guests: Arc::new(Guests::by(READ, |_| Ok(Reader(Arc::new(Unasked))))),
                state: self.path("state"),
                build: Build::at(self.path("build")),
            },
            reviewed: Arc::new(Open(
                UnderReview {
                    name: URL.parse().expect("a request"),
                    head: self.head.clone(),
                    base: ReviewBase::Branch(self.into.clone()),
                    below: None,
                    ours: self.known.0,
                    branch: None,
                    draft: self.known.1,
                    pushed: None,
                },
                self.is_read,
            )),
            staff: Arc::new(KeptStaff::of(Arc::clone(self.tasks.shared().reading()))),
            runs: runs.clone(),
            adds: Arc::new(Adding(runs.clone())),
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
    assert!(run.what.task.is_some(), "the owner's stop goes by it");
    assert!(run.what.server.is_some(), "this machine never takes it");
    let turn = run.what.in_turn.as_ref().expect("the guards");
    assert_eq!(turn.names, ["End.sol:2 End.end: revert()"]);
    assert_eq!(case.pass(case.github()).len(), 1);

    let told = std::mem::take(&mut case.told);
    assert_eq!(case.pass(case.github()).len(), 1, "the daemon ended first");
    assert_eq!(case.told, told);

    case.push("one\ntwo\nthree\nfour\n");
    assert_eq!(case.pass(case.github()).len(), 1, "a push starts nothing");
}

/// Breaks: run the tests of a request from a fork, of a bot's or of a person's from a branch of the repository, of a draft or
/// of a closed one; take the head of one answer for that of another; or start where GitHub did not answer.
#[test]
fn what_github_does_not_name_ours_and_ready_is_not_tried() {
    let mut case = Case::new();
    let changes: [(&str, Changes); 5] = [
        ("a fork", |head| head.fork = true),
        ("a bot", |head| head.author = Login::from("dependabot[bot]")),
        ("a person", |head| head.author = Login::from("grace")),
        ("a draft", |head| head.draft = true),
        ("closed", |head| head.state = PrState::Closed),
    ];
    for (name, change) in changes {
        let mut github = case.github();
        change(github.head_states.get_mut(URL).expect("the request"));
        assert_eq!(case.pass(github).len(), 0, "{name}");
    }
    let mut github = case.github();
    github.head_states.clear();
    assert_eq!(case.pass(github).len(), 0, "no answer");
    let before = case.head.clone();
    case.push("one\ntwo\nthree\nfour\n");
    let mut github = case.github();
    let touched = Case::written(&before, &[Some(APP_LOGIN)]);
    github.touched.insert(URL.to_owned(), touched);
    github.head_states.get_mut(URL).expect("the request").sha = before;
    assert_eq!(case.pass(github).len(), 0, "pushed between two answers");
    assert_eq!(case.told, GuardRunsTold::default());
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Breaks: go by the address in a commit, which anybody writes; take a commit that GitHub ties to no account for ours; or start
/// where GitHub told of the commits of another head, or of none.
#[test]
fn a_commit_that_github_does_not_name_ours_keeps_the_guards_untried() {
    let mut case = Case::new();
    let ours = Some(APP_LOGIN);
    let head = case.head.clone();
    let before = Case::written(&case.base, &[ours]);
    for (touched, is_over) in [
        (Some(Case::written(&head, &[Some("grace"), ours])), true),
        (Some(Case::written(&head, &[ours, None])), true),
        (Some(before), false),
        (None, false),
    ] {
        case.told = GuardRunsTold::default();
        let mut github = case.github();
        github.touched.clear();
        let said = format!("{touched:?}");
        github
            .touched
            .extend(touched.map(|touched| (URL.to_owned(), touched)));
        assert_eq!(case.pass(github).len(), 0, "{said}");
        match is_over {
            true => assert_eq!(case.pass(case.silent()).len(), 0, "{said}"),
            false => assert_eq!(case.told, GuardRunsTold::default(), "{said}"),
        }
    }
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Breaks: try a request that goes into another branch; ask GitHub of it at each pass; or drop it for good, though it goes into
/// the default branch later.
#[test]
fn a_request_is_looked_at_again_once_it_goes_into_the_default_branch() {
    let mut case = Case::new();
    let mut github = case.github();
    github.prs.get_mut(URL).expect("the request").base = "beside".to_owned();
    case.into = "beside".to_owned();
    assert_eq!(case.pass(github).len(), 0);
    assert_eq!(case.pass(case.silent()).len(), 0, "the same branch");
    case.into = TRUNK.to_owned();
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Breaks: start a run in the name of nobody on the staff, or ask GitHub of its request at each pass; start one while the owner's stop holds its author's work; or
/// forget the request that waited for the lift.
#[test]
fn a_run_needs_a_member_whose_work_goes_on() {
    let mut nobody_s = Case::in_tasks(TaskFolder::open());
    assert_eq!(nobody_s.pass(nobody_s.silent()).len(), 0);

    let mut case = Case::new();
    let at = At::from(Timestamp::now());
    let entry = "0a1b2c3d-0000-4000-8000-000000000003".to_owned();
    case.staff(Change::Held {
        at,
        entry: entry.clone(),
        words: "stop all work but this".to_owned(),
        except: ["T-9999".to_owned()].into(),
    });
    assert_eq!(case.pass(case.github()).len(), 0);
    assert_eq!(case.told, GuardRunsTold::default());
    case.staff(Change::Lifted {
        at: At::from(Timestamp::now()),
        entry,
        words: "go on".to_owned(),
        stops: None,
    });
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Break: judge the run by its author's other rows, not by the task that links the request.
#[test]
fn a_stop_of_the_request_s_task_holds_though_its_author_has_a_row_that_goes_on() {
    let tasks = TaskFolder::open();
    let of = tasks.staffed().id;
    let beside = "T-0007";
    tasks.create_up_to(beside, "Another", &session("local_manager"));
    for task in [of.as_str(), beside] {
        let row = "| task | owner | state |\n|---|---|---|\n| Fee: its part | dry-developer | open |\n";
        fs::write(tasks.root().join(task).join("plan.md"), row).expect("a plan");
    }
    let mut case = Case::in_tasks(tasks);
    case.staff(Change::Held {
        at: At::from(Timestamp::now()),
        entry: "0a1b2c3d-0000-4000-8000-000000000003".to_owned(),
        words: "stop all work but this".to_owned(),
        except: [beside.to_owned()].into(),
    });
    assert_eq!(case.pass(case.github()).len(), 0, "{of} is stopped");
    assert_eq!(case.told, GuardRunsTold::default());
}

/// Breaks: ask GitHub of a request that waits for the compiler, is a stranger's or a draft; or drop one of them for good.
#[test]
fn github_is_asked_only_of_a_ready_request_of_ours_that_the_compiler_read() {
    let mut case = Case::new();
    for known in [(false, false), (true, true)] {
        case.known = known;
        assert_eq!(case.pass(case.silent()).len(), 0, "{known:?}");
    }
    case.known = (true, false);
    let read = case.head.clone();
    case.head = case.commit("one\ntwo\nthree\nfour\n");
    assert_eq!(case.pass(case.silent()).len(), 0, "the head has no index");
    assert_eq!(case.told, GuardRunsTold::default());
    case.head = read;
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Break: end the pass, and with it the runs of every other repository; or drop the request for good.
#[test]
fn a_repository_whose_default_branch_is_not_told_waits_alone() {
    let mut case = Case::new();
    let mut github = case.github();
    github.unnamed = true.into();
    assert_eq!(case.pass(github).len(), 0);
    assert_eq!(case.told, GuardRunsTold::default());
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Breaks: wait with every request until each repository is read; or forget what was tried in one that is not, and try it anew.
#[test]
fn a_repository_that_is_not_read_yet_holds_no_other_back_and_keeps_what_was_tried() {
    let mut case = Case::new();
    assert_eq!(case.pass(case.github()).len(), 1);
    let told = case.told.clone();
    case.is_read = false;
    assert_eq!(case.pass(case.silent()).len(), 1);
    assert_eq!(case.told, told);
}

/// Breaks: drop a request for good while its base may still be read: nobody did yet, the compiler crashed, or the base is the
/// head of another request that touches no contract; ask GitHub meanwhile; or end the pass, or drop the request, since the file of a
/// side does not read.
#[test]
fn a_base_whose_index_may_still_come_waits() {
    let mut case = Case::new();
    fs::remove_dir_all(case.path("state")).expect("no index");
    case.push("one\ntwo\nthree\n\n");
    let not_now = NoIndex::NotNow {
        why: "the compiler crashed".to_owned(),
        again: Timestamp::UNIX_EPOCH,
    };
    let base = case.base.clone();
    for why in [None, Some(not_now), Some(NoIndex::Never(Why::Untouched))] {
        let said = format!("{why:?}");
        if let Some(why) = why {
            case.shelf().keep_none(&base, None, why).expect("kept");
        }
        assert_eq!(case.pass(case.silent()).len(), 0, "{said}");
        assert_eq!(case.told, GuardRunsTold::default(), "{said}");
    }
    case.keeps(&base, "");
    let head = case.head.clone();
    for side in [&base, &head] {
        let kept = case.path("state").join("indexes").join(REPO);
        let kept = fs::read_dir(kept).expect("the indexes");
        let kept = kept.map(|file| file.expect("a file").path());
        let is_side = |path: &PathBuf| path.to_string_lossy().contains(side.as_str());
        let kept: Vec<PathBuf> = kept.filter(is_side).collect();
        let [file] = kept.as_slice() else {
            panic!("one file: {kept:?}")
        };
        let mode = |mode| fs::set_permissions(file, Permissions::from_mode(mode));
        mode(0o000).expect("a file that nobody reads");
        assert_eq!(case.pass(case.github()).len(), 0);
        assert_eq!(case.told, GuardRunsTold::default());
        mode(0o600).expect("the mode");
    }
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Break: ask GitHub at each pass of a head whose base the compiler can never read.
#[test]
fn a_base_that_never_gets_an_index_leaves_nothing_to_try() {
    let mut case = Case::new();
    fs::remove_dir_all(case.path("state")).expect("no index");
    case.push("one\ntwo\nthree\n\n");
    let never = NoIndex::Never(Why::Hindered("no `End`".to_owned()));
    case.shelf()
        .keep_none(&case.base, None, never)
        .expect("kept");
    assert_eq!(case.pass(case.github()).len(), 0);
    assert_eq!(case.pass(case.silent()).len(), 0, "the same head");
}

/// Break: have the tests of a repository run on the daemon's machine, since the other one takes none of its runs.
#[test]
fn a_repository_whose_runs_stay_here_has_no_guard_tried() {
    let mut case = Case::new();
    case.keeps_here(&format!("{REPO:?}"));
    assert_eq!(case.pass(case.github()).len(), 0);
}

/// Break: drop a request for good over a reason that passes, as a compiler that crashed.
#[test]
fn a_head_that_the_compiler_reads_at_a_later_try_waits() {
    let mut case = Case::new();
    let not_now = NoIndex::NotNow {
        why: "the compiler crashed".to_owned(),
        again: Timestamp::UNIX_EPOCH,
    };
    let kept = case.shelf().keep_none(&case.head, None, not_now);
    kept.expect("kept");
    assert_eq!(case.pass(case.github()).len(), 0);
    case.keeps(&case.head, GUARD);
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Break: drop a request for good since its first ready head adds no guard.
#[test]
fn a_guard_that_comes_with_a_later_push_is_tried() {
    let mut case = Case::new();
    case.head = case.commit("one\nthree\n\n");
    case.keeps(&case.head.clone(), "");
    assert_eq!(case.pass(case.github()).len(), 0);
    assert_eq!(case.pass(case.silent()).len(), 0, "the same head");
    case.push("one\ntwo\nthree\nfour\n");
    assert_eq!(case.pass(case.github()).len(), 1);
}

/// Breaks: try the guards of a contract that reads the word of the block, which a switch changes; or drop its request for good.
#[test]
fn a_contract_that_reads_the_word_of_the_block_has_no_guard_tried() {
    let mut case = Case::new();
    case.push("one\ntwo\nblock.prevrandao\n");
    assert_eq!(case.pass(case.github()).len(), 0);
    case.push("one\ntwo\nthree\nfour\n");
    assert_eq!(case.pass(case.github()).len(), 1);
}
