//! Task stores a test writes and reads back, for the suites of every crate that reads the store: a work tree of a
//! `tasks` branch with one commit, and clones of one origin, as the company's main checkout and a clone beside it.

use std::{
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use co_core::{
    CommandRunner,
    Env,
    System,
};
use co_store::store::{
    Store,
    Writers,
};

use crate::{
    Prepared,
    Suite,
    github::{
        ORIGIN,
        Repo,
    },
};

/// Who a test's commits are by: the name, and the address below.
const NAME: &str = "t";
const EMAIL: &str = "t@t";

/// The identity of each commit a test makes itself.
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", NAME),
    ("GIT_AUTHOR_EMAIL", EMAIL),
    ("GIT_COMMITTER_NAME", NAME),
    ("GIT_COMMITTER_EMAIL", EMAIL),
];

/// What a person's configuration may ask of git and a test may not have: a signature, which can prompt for a key, and
/// upkeep left running behind a command, whose lock file comes and goes in a folder a test looks at.
const QUIET: [&str; 3] = [
    "commit.gpgsign=false",
    "tag.gpgsign=false",
    "maintenance.auto=false",
];

/// The real git in `cwd`, not a company shim, naming no other repository, its commits made by the test's identity and
/// unsigned. It moves a store's branch as the manager's repair does, past the hook that refuses anyone else.
pub fn command(cwd: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(cwd)
        .args(QUIET.iter().flat_map(|setting| ["-c", setting]))
        .env_clear()
        .envs(Env::current().real().for_repo().0)
        .envs(IDENTITY)
        .env("CO_STORE_REPAIR", "a test sets the store up");
    command
}

/// git's standard output for `args` in `cwd`, run as a person at the terminal runs it; a failure ends the test.
pub fn git(cwd: &Path, args: &[&str]) -> String {
    cwd.git(args)
        .unwrap_or_else(|e| panic!("in {}: {e}", cwd.display()))
}

/// Names in the settings of the repository `at` who commits there: a store that writes to it from the test's own process
/// asks the user's settings first, and the home a test runs with may hold none.
fn name_committer(at: &Path) {
    git(at, &["config", "user.name", NAME]);
    git(at, &["config", "user.email", EMAIL]);
}

/// Makes `at` a repository on the branch `tasks`, whose one commit holds only `.gitignore`: a copy of one prepared
/// repository. Answers the commit.
pub fn repository(at: &Path) -> String {
    static TASKS: Prepared = Prepared::new("tasks", |root| {
        git(root, &["init", "-q", "-b", "tasks"]);
        name_committer(root);
        std::fs::write(root.join(".gitignore"), ".lock\n")?;
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "-m", "s"]);
        // Published: the kept folder ages, and a store warns of a commit that waits.
        git(root, &["update-ref", "refs/remotes/origin/tasks", "HEAD"]);
        Ok(())
    });
    TASKS.copy(at).expect("the repository's folder");
    let commit = std::fs::read_to_string(at.join(".git/refs/heads/tasks"))
        .expect("the branch's commit");
    commit.trim().to_owned()
}

/// A work tree of the `tasks` branch, its first commit holding only `.gitignore`, in a suite of its own.
#[derive(Debug)]
pub struct GitStore {
    suite: Suite,
    root: PathBuf,
    /// The commit the test's writes follow.
    pub base: String,
}

impl GitStore {
    /// A new store, its branch at its first commit.
    pub fn open() -> GitStore {
        let suite = Suite::open().expect("a temporary folder");
        let root = suite.root().join("tasks");
        let base = repository(&root);
        GitStore { suite, root, base }
    }

    /// The store's folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder beside the store, which no write touches.
    pub fn outside(&self) -> &Path {
        self.suite.root()
    }

    /// The store, written from any checkout, its git run on the system.
    pub fn store(&self) -> Store {
        self.store_with(System::default())
    }

    /// The store, written from any checkout, its git run by `process`.
    pub fn store_with(
        &self,
        process: impl CommandRunner + Send + Sync + 'static,
    ) -> Store {
        Store::branch(&self.root, Writers::Any, process)
    }

    /// git in the store's folder.
    pub fn git(&self, args: &[&str]) -> String {
        git(&self.root, args)
    }

    /// The branch's last commit.
    pub fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// The subjects of the commits since [`GitStore::base`], oldest first.
    pub fn subjects(&self) -> Vec<String> {
        self.git(&[
            "log",
            "--reverse",
            "--format=%s",
            &format!("{}..HEAD", self.base),
        ])
        .lines()
        .map(str::to_owned)
        .collect()
    }

    /// A file as the last commit holds it; empty when it holds none.
    pub fn committed(&self, path: &str) -> String {
        let shown = command(&self.root)
            .args(["show", &format!("HEAD:{path}")])
            .output()
            .expect("git runs");
        String::from_utf8_lossy(&shown.stdout).into_owned()
    }

    /// What `git status --porcelain` says: empty when the work tree is its last commit.
    pub fn status(&self) -> String {
        self.git(&["status", "--porcelain"])
    }

    /// The paths the last commit holds.
    pub fn tree(&self) -> Vec<String> {
        self.git(&["ls-tree", "-r", "--name-only", "HEAD"])
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// Clones of one origin whose branch has one commit, as the company's main checkout and clones beside it.
#[derive(Debug)]
pub struct Clones {
    suite: Suite,
}

impl Clones {
    /// The origin and a clone of it that names it by [`ORIGIN`].
    const PREPARED: Prepared = Prepared::new("clones", |dir| {
        let clone = dir.join("clone");
        git(dir, &["init", "-q", "--bare", "origin.git"]);
        git(dir, &["clone", "-q", "origin.git", "clone"]);
        git(&clone, &["commit", "-q", "--allow-empty", "-m", "start"]);
        git(&clone, &["push", "-q", "origin", "HEAD"]);
        std::fs::remove_dir_all(&clone)?;
        git(dir, &["clone", "-q", "origin.git", "clone"]);
        git(&clone, &["remote", "set-url", "origin", ORIGIN]);
        name_committer(&clone);
        Ok(())
    });

    /// An origin with one commit, and no clone yet.
    pub fn open() -> Clones {
        let suite = Suite::open().expect("a temporary folder");
        let clones = Clones { suite };
        Clones::PREPARED
            .copy_part("origin.git", &clones.origin())
            .expect("the origin");
        clones
    }

    /// The folder the origin and the clones are in.
    pub fn dir(&self) -> &Path {
        self.suite.root()
    }

    fn origin(&self) -> PathBuf {
        self.dir().join("origin.git")
    }

    /// A new clone of the origin as it was opened, named `name`.
    pub fn clone(&self, name: &str) -> PathBuf {
        let clone = self.dir().join(name);
        Clones::PREPARED
            .copy_part("clone", &clone)
            .expect("the clone's folder");
        clone.follow(&self.origin());
        clone
    }

    /// The task store of `clone`, written from `writers`.
    pub fn store(&self, clone: &Path, writers: Writers) -> Store {
        Store::branch(clone.join(".tasks"), writers, System::default())
    }
}
