//! Whose the commits of a clone are, by a GitHub that is a folder for git and [`FakeGitHub`] for the requests.

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
};

use co_cli::cmd::run::whose::{
    Stranger,
    Whose,
};
use co_core::{
    PullRequestRef,
    Repo as Name,
    Sha,
    System,
};
use co_fixtures::github::{
    FakeGitHub,
    Repo as _,
};
use co_github::{
    Carrier,
    OpenPull,
};
use co_run::{
    Files,
    Look,
};
use tempfile::TempDir;

/// The repository that GitHub shows.
const REPO: &str = "acme/tool";

/// A clone, and the repository that it is of.
struct Case {
    folder: TempDir,
    github: FakeGitHub,
}

impl Case {
    /// Both at the first commit of `main`.
    fn new() -> Case {
        let case = Case {
            folder: tempfile::tempdir().expect("a folder"),
            github: FakeGitHub::new(),
        };
        case.clone().init("main");
        let main = case.commits("main");
        case.clone().holds_origins("main", main.as_str());
        let shown = case.shown().display().to_string();
        case.clone().run(&["clone", "-q", "--bare", ".", &shown]);
        case
    }

    fn clone(&self) -> PathBuf {
        self.folder.path().join("clone")
    }

    fn shown(&self) -> PathBuf {
        self.folder.path().join("github").join(REPO)
    }

    /// A new commit of the clone.
    fn commits(&self, text: &str) -> Sha {
        fs::write(self.clone().join("notes.md"), text).expect("a file");
        self.clone().commit_all(text).parse().expect("a commit")
    }

    /// GitHub has the clone's last commit under `name`.
    fn shows(&self, name: &str) {
        let (to, name) = (self.shown().display().to_string(), format!("HEAD:{name}"));
        self.clone().run(&["push", "-q", "--no-verify", &to, &name]);
    }

    /// The clone has what it has as if it had fetched all of it: its logs name no commit that was made there.
    fn fetched(&self) {
        fs::remove_dir_all(self.clone().join(".git/logs")).expect("the logs");
    }

    fn request(number: u64) -> PullRequestRef {
        let link = format!("https://github.com/{REPO}/pull/{number}");
        link.parse().expect("a link")
    }

    /// Request 7 is open and lists `commit`, from a fork or not.
    fn lists(&mut self, commit: &Sha, fork: bool) {
        let request = OpenPull {
            pr: Case::request(7),
            title: String::new(),
            body: String::new(),
            draft: false,
            opened: "2026-12-20T10:00:00+00:00".parse().expect("a time"),
            branch: "one".to_owned(),
            base: "main".to_owned(),
            fork,
            ours: false,
            lines: 1,
            files: Vec::new(),
            commits: vec![commit.clone()],
        };
        self.github.open_in.insert(REPO.to_owned(), vec![request]);
    }

    /// Whose the clone's commits are, where GitHub was `asked` before what it shows, and where it was not.
    fn stranger(&self, asked: bool) -> Option<Stranger> {
        let clone = self.clone();
        let repo: Name = REPO.parse().expect("a repository");
        let address = format!("file://{}", self.folder.path().join("github").display());
        let looks = |repo: &Name| {
            let runner = Arc::new(System::default());
            Look::begin(&address, runner, &clone, (repo, false))
        };
        let head = clone.head().parse().expect("a commit");
        let files = Files::at(&clone, Some(repo.clone()), &head).expect("the files");
        let whose = Whose {
            github: &self.github,
            files: &files,
            look: asked.then(|| looks(&repo)),
            looks: &looks,
        };
        whose.stranger().expect("an answer")
    }
}

/// Breaks: let a stranger's request for the commits of our branch stop our runs, where no other machine has GitHub asked for its
/// branches, or where the clone lacks the newest commit of that branch; or let what a stranger put on top of them pass.
#[test]
fn a_request_for_the_commits_of_our_branch_makes_them_no_stranger_s() {
    let mut case = Case::new();
    let ours = case.commits("ours");
    case.lists(&ours, true);
    let theirs = Some(Stranger::Request(Case::request(7)));
    for asked in [true, false] {
        assert_eq!(case.stranger(asked), theirs, "in no branch, {asked}");
    }
    case.commits("a colleague's");
    case.shows("refs/heads/work");
    case.clone().run(&["reset", "-q", "--hard", ours.as_str()]);
    // The clone knows nothing of the branch's newest commit.
    case.clone()
        .run(&["reflog", "expire", "--expire=now", "--all"]);
    case.clone().run(&["gc", "-q", "--prune=now"]);
    for asked in [true, false] {
        assert_eq!(case.stranger(asked), None, "a branch holds them, {asked}");
    }
    let on_top = case.commits("on top");
    case.lists(&on_top, true);
    for asked in [true, false] {
        assert_eq!(case.stranger(asked), theirs, "on top, {asked}");
    }
}

/// Breaks: count a commit for a stranger's that an open request of the repository's own people lists.
#[test]
fn an_open_request_of_ours_says_whose_its_commits_are() {
    let mut case = Case::new();
    let ours = case.commits("ours");
    case.github.known.insert(ours.clone());
    case.fetched();
    assert_eq!(case.stranger(true), Some(Stranger::Nobodys(ours.clone())));
    case.lists(&ours, false);
    assert_eq!(case.stranger(true), None);
}

/// Breaks: start what a stranger pushed over once a member fetched it, or work on top of it; or refuse the commits that were
/// made in the clone, which GitHub holds since `co` or a push that is gone sent them, and those that it never saw.
#[test]
fn a_commit_that_github_holds_for_nobody_is_a_stranger_s_but_for_the_clone_s_own() {
    let mut case = Case::new();
    let pushed_over = case.commits("pushed over");
    assert_eq!(case.stranger(true), None, "GitHub does not hold it");
    case.github.known.insert(pushed_over.clone());
    assert_eq!(case.stranger(true), None, "made in the clone");
    let clone = case.clone();
    clone.run(&["checkout", "-q", "-b", "side", "HEAD~1"]);
    fs::write(clone.join("side.md"), "side").expect("a file");
    clone.commit_all("side");
    clone.run(&["merge", "-q", "--no-edit", pushed_over.as_str()]);
    let merge: Sha = clone.head().parse().expect("a commit");
    case.github.known.insert(merge);
    assert_eq!(case.stranger(true), None, "merged in the clone");
    clone.run(&["checkout", "-q", "-B", "side", pushed_over.as_str()]);
    case.fetched();
    let nobodys = Some(Stranger::Nobodys(pushed_over));
    assert_eq!(case.stranger(true), nobodys);
    let on_top = case.commits("on top of it");
    case.github.known.insert(on_top);
    assert_eq!(case.stranger(true), nobodys, "on top of it");
    case.shows("refs/heads/work");
    assert_eq!(case.stranger(true), None, "a branch holds it");
}

/// Breaks: refuse the commits of a merged request of ours whose branch is gone, in a clone that did not make them; let those of a
/// stranger's go; or refuse one of ours for a stranger's request that lists it too.
#[test]
fn a_request_that_github_names_for_a_commit_says_whose_it_is() {
    let mut case = Case::new();
    let commit = case.commits("merged");
    case.github.known.insert(commit.clone());
    case.fetched();
    let of = |number: u64, ours: bool| Carrier {
        pr: Case::request(number),
        ours,
    };
    let theirs = Some(Stranger::Request(Case::request(8)));
    for (carriers, is) in [
        (vec![of(8, true)], None),
        (vec![of(8, false)], theirs),
        (vec![of(8, false), of(9, true)], None),
        (Vec::new(), Some(Stranger::Nobodys(commit.clone()))),
    ] {
        case.github
            .carriers
            .insert(commit.clone(), carriers.clone());
        assert_eq!(case.stranger(true), is, "{carriers:?}");
    }
}
