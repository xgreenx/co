//! Which merges the program that runs holds, as git tells it from a copy of the repository.

use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Refusal,
    Repo,
    Sha,
    company::PROGRAM_REPOSITORY,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        Repo as _,
    },
    tasks::commit_id,
};
use co_github::{
    Brought,
    FetchLogin,
    GitHub as _,
    GitHubError,
    Mirrors,
    Source,
};
use co_watch::program::{
    Built,
    Program,
    Served,
    Serving,
};
use tempfile::TempDir;

/// A program of which a GitHub in memory tells what it holds.
pub(crate) struct Holding {
    github: Arc<FakeGitHub>,
    repo: Repo,
    commit: String,
}

impl Holding {
    /// The one built at `commit` of `repo`.
    pub(crate) fn of(github: &Arc<FakeGitHub>, repo: &Repo, commit: &str) -> Holding {
        Holding {
            github: Arc::clone(github),
            repo: repo.clone(),
            commit: commit.to_owned(),
        }
    }
}

impl Program for Holding {
    fn holds(&self, commit: &Sha) -> Result<bool, GitHubError> {
        self.github.contains(&self.repo, commit, &self.commit)
    }

    fn brought(&self, _: &str) -> Result<Vec<Brought>, GitHubError> {
        Ok(Vec::new())
    }
}

/// What serves, as a test last put it.
#[derive(Default)]
pub(crate) struct Programs(Mutex<Served>);

impl Programs {
    /// The one of `repo` is now the one built at `commit`, of which `github` tells.
    pub(crate) fn puts(&self, github: &Arc<FakeGitHub>, repo: &Repo, commit: &str) {
        let program = Arc::new(Holding::of(github, repo, commit));
        let mut served = self.0.lock().unwrap();
        served.programs.insert(repo.clone(), program);
    }

    /// Nobody can tell what else serves.
    pub(crate) fn unread(&self) {
        self.0.lock().unwrap().unread = Some(Refusal::new("no settings"));
    }
}

impl Serving for Programs {
    fn now(&self) -> Served {
        self.0.lock().unwrap().clone()
    }
}

/// The repository of the program, as GitHub serves it, and the folder of the copies.
struct Shelf {
    root: TempDir,
}

impl Shelf {
    fn open() -> Shelf {
        let shelf = Shelf {
            root: tempfile::tempdir().expect("a folder"),
        };
        fs::create_dir_all(shelf.origin()).expect("the repository");
        shelf.origin().init("main");
        shelf
    }

    fn origin(&self) -> PathBuf {
        self.root
            .path()
            .join("origin")
            .join(format!("{PROGRAM_REPOSITORY}.git"))
    }

    /// Merges `text` into main.
    fn merges(&self, text: &str) -> Sha {
        fs::write(self.origin().join("a.txt"), text).expect("a file");
        commit_id(&self.origin().commit_all(text))
    }

    /// The program built at `commit`, as a daemon that starts now has it.
    fn built(&self, commit: &Sha) -> Built {
        let copies = Mirrors {
            folder: self.root.path().join("copies"),
            source: Source {
                address: format!("file://{}/", self.root.path().join("origin").display()),
                protocol: "file",
                login: FetchLogin::Nobody,
                checkouts: Default::default(),
            },
            forks: Arc::default(),
        };
        let short = &commit.as_str()[..8];
        Built::at(
            PROGRAM_REPOSITORY.parse().expect("a repository"),
            short,
            copies,
        )
    }
}

/// One fetch answers for every merge, and the next start of the daemon asks nobody: the repository may be gone by then.
/// Breaks: fetch at each start; answer yes for a merge that the copy does not know.
#[test]
fn a_program_tells_its_merges_from_one_fetch() {
    let shelf = Shelf::open();
    let [first, served] = ["one", "two"].map(|text| shelf.merges(text));
    let program = shelf.built(&served);
    let later = shelf.merges("three");
    let held = |program: &Built, commit: &Sha| program.holds(commit).expect("git tells");
    let answers =
        |program: &Built| [&first, &served, &later].map(|commit| held(program, commit));
    assert_eq!(answers(&program), [true, true, false]);
    let latest = shelf.merges("four");
    assert!(!held(&program, &latest), "the copy does not know it");

    let gone = shelf.root.path().join("gone");
    fs::rename(shelf.root.path().join("origin"), &gone).expect("GitHub is away");
    assert_eq!(answers(&shelf.built(&served)), [true, true, false]);

    // A newer program: the copy lacks nothing that main had at the fetch, and one fetch brings the rest.
    let newer = shelf.built(&latest);
    newer.holds(&first).expect_err("GitHub is away");
    fs::rename(&gone, shelf.root.path().join("origin")).expect("GitHub is back");
    assert!(held(&newer, &later) && held(&newer, &latest));
}

/// Breaks: name the commits of a request's own branch; ask the copy before its first fetch; or name a file as git quotes it.
#[test]
fn a_program_names_the_requests_it_brought_and_their_files() {
    let shelf = Shelf::open();
    let before = shelf.merges("one");
    let odd = ["a \"kit\".txt", "a.txt", "gr\u{fc}n.txt"];
    for file in odd {
        fs::write(shelf.origin().join(file), "").expect("a file");
    }
    let [_, served] = ["two (#5)", "three (#6)"].map(|text| shelf.merges(text));
    let program = shelf.built(&served);
    let brought = program
        .brought(before.as_str())
        .expect("one fetch brings the copy");
    let of = |n: u64, files: &[&str]| Brought {
        pr: format!("https://github.com/{PROGRAM_REPOSITORY}/pull/{n}")
            .parse()
            .expect("a request"),
        files: files.iter().map(|&file| file.to_owned()).collect(),
    };
    assert_eq!(brought, [of(5, &odd), of(6, &["a.txt"])]);
}
