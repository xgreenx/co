//! The change a seat reviews, read from a member's clone holding both heads: a commit named in full, where the head
//! left its base, and the tree diff `co pr diff` prints and whose size caps a since-read.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{Command, CommandRunner, Done, Env, Refusal, RunError, System};
use thiserror::Error;

/// A git in the clone that runs this long is hung.
const DEADLINE: Duration = Duration::from_secs(600);
/// Every file's text with whole hunks, no external diff or text conversion.
const DIFF: [&str; 9] = [
    "diff",
    "--text",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-relative",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--full-index",
];
/// The diff repository's `info/attributes`, which outranks every `.gitattributes`: each file is stored as its bytes
/// and diffs as text, so no attribute turns its lines into "Binary files differ", a textconv or a filter's output.
const ATTRIBUTES: &str = "* diff -text -eol -filter -ident -working-tree-encoding\n";
/// Pathspec switches git reads from the environment: `GIT_GLOB_PATHSPECS` or `GIT_ICASE_PATHSPECS` makes
/// `--literal-pathspecs` exit 128.
const PATHSPEC_SWITCHES: [&str; 4] = [
    "GIT_GLOB_PATHSPECS",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_ICASE_PATHSPECS",
    "GIT_LITERAL_PATHSPECS",
];

/// Why the clone gives no answer.
#[derive(Debug, Error)]
pub enum ChangeError {
    /// The clone lacks a commit.
    #[error("{} has no commit {commit}: fetch it first", .clone.display())]
    Missing {
        /// The clone.
        clone: PathBuf,
        /// The commit as named.
        commit: String,
    },
    /// The two commits share no history the clone holds.
    #[error("{} finds no merge base of {base} and {head}: fetch both", .clone.display())]
    NoMergeBase {
        /// The clone.
        clone: PathBuf,
        /// The base commit.
        base: String,
        /// The head commit.
        head: String,
    },
    /// A git that exited with an error, with what it printed.
    #[error("git in {} failed: {stderr}", .clone.display())]
    Failed {
        /// The clone.
        clone: PathBuf,
        /// Its standard error, trimmed.
        stderr: String,
    },
    /// A git that failed or ran past its deadline.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The folder the diff's repository is made in.
    #[error("the diff's repository cannot be made: {0}")]
    Temp(#[from] io::Error),
}

/// Why a since-read cannot be measured.
#[derive(Debug, Error)]
pub enum SinceError {
    /// The clone lacks a commit the read names.
    #[error("{why}: {fetch}")]
    Unfetched {
        /// What the clone said.
        why: ChangeError,
        /// The fetch that brings every commit the read names.
        fetch: Box<Fetch>,
    },
    /// The PR's head does not descend from the reviewer's last head.
    #[error("{since}, the head of your last {role} verdict, is no ancestor of {head}: read the whole change")]
    Unrelated {
        /// The reviewer's role.
        role: String,
        /// The head of its last typed verdict.
        since: String,
        /// The PR's head.
        head: String,
    },
    /// A git that failed or ran past its deadline.
    #[error(transparent)]
    Change(ChangeError),
}

impl From<ChangeError> for Refusal {
    fn from(error: ChangeError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

impl From<SinceError> for Refusal {
    fn from(error: SinceError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// The fetch that brings a since-read's commits into the clone: the reviewer's last head, the PR's head and the
/// base tip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetch {
    clone: PathBuf,
    commits: [String; 3],
}

impl fmt::Display for Fetch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [since, head, base_sha] = &self.commits;
        write!(
            f,
            "`git -C {} fetch origin {since} {head} {base_sha}`",
            self.clone.display()
        )
    }
}

/// A reviewer's read of a PR since the head of its own last typed verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SinceRead<'a> {
    /// The reviewer's role.
    pub role: &'a str,
    /// The head of its last typed verdict.
    pub since: &'a str,
    /// The PR's head now.
    pub head: &'a str,
    /// The base branch's tip, as GitHub read it with the head.
    pub base_sha: &'a str,
}

impl SinceRead<'_> {
    /// `why` as this read's refusal: a commit the clone lacks names the fetch that brings every one it reads.
    fn refusal(&self, clone: &Checkout, why: ChangeError) -> SinceError {
        match why {
            ChangeError::Missing { .. } | ChangeError::NoMergeBase { .. } => SinceError::Unfetched {
                why,
                fetch: Box::new(Fetch {
                    clone: clone.path.clone(),
                    commits: [self.since, self.head, self.base_sha].map(str::to_owned),
                }),
            },
            other => SinceError::Change(other),
        }
    }
}

/// The sizes the since-read cap compares, in bytes of the tree diff: the read's step and the PR's whole patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measure {
    /// From the reviewer's last head to the PR's head.
    pub size: usize,
    /// From where the PR's head left its base to that head.
    pub whole: usize,
}

/// A member's clone of a PR's repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    path: PathBuf,
}

impl Checkout {
    /// The clone at `path`.
    pub fn at(path: impl Into<PathBuf>) -> Checkout {
        Checkout { path: path.into() }
    }

    /// The clone's folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The paths `start..head` changes, one a line, unquoted, renames as a deletion and an addition.
    pub fn files(&self, start: &str, head: &str) -> Result<String, ChangeError> {
        let args = [
            "-c",
            "core.quotePath=false",
            "diff",
            "--name-only",
            "--no-renames",
            start,
            head,
        ];
        let done = self.git(&args, Env::current().real().for_repo())?;
        if !done.succeeded() {
            return Err(ChangeError::Failed {
                clone: self.path.clone(),
                stderr: String::from_utf8_lossy(&done.stderr).trim().to_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    /// The full sha `commit` names; refused when the clone lacks it.
    pub fn resolve(&self, commit: &str) -> Result<String, ChangeError> {
        let named = format!("{commit}^{{commit}}");
        let done = self.git(
            &["rev-parse", "--verify", "--end-of-options", &named],
            Env::current().real().for_repo(),
        )?;
        if !done.succeeded() {
            return Err(ChangeError::Missing {
                clone: self.path.clone(),
                commit: commit.to_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }

    /// Where `head` left `base`'s branch, as GitHub diffs a PR: a base tip ahead of it shows none of its own commits.
    pub fn merge_base(&self, base: &str, head: &str) -> Result<String, ChangeError> {
        let done = self.git(
            &["merge-base", "--end-of-options", base, head],
            Env::current().real().for_repo(),
        )?;
        if !done.succeeded() {
            return Err(ChangeError::NoMergeBase {
                clone: self.path.clone(),
                base: base.to_owned(),
                head: head.to_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }

    /// Whether `older` is an ancestor of `newer`; a commit the clone lacks is none.
    pub fn ancestor(&self, older: &str, newer: &str) -> Result<bool, ChangeError> {
        let args = ["merge-base", "--is-ancestor", "--end-of-options", older, newer];
        Ok(self.git(&args, Env::current().real().for_repo())?.succeeded())
    }

    /// `base..head` at its real paths, from a bare repository that borrows the clone's objects and whose
    /// `info/attributes` is [`ATTRIBUTES`]: no attribute or setting of the clone or the caller changes its bytes, so
    /// every member measures one size.
    pub fn tree_diff(&self, base: &str, head: &str) -> Result<Vec<u8>, ChangeError> {
        let mut env = Env::current().real().for_repo();
        env.0
            .retain(|name, _| !PATHSPEC_SWITCHES.iter().any(|switch| name == switch));
        let mut commits = Vec::new();
        for rev in [base, head] {
            let named = format!("{rev}^{{commit}}");
            let done = self
                .git(&["rev-parse", "--verify", "--end-of-options", &named], env.clone())?
                .checked()?;
            commits.push(String::from_utf8_lossy(&done.stdout).trim().to_owned());
        }
        let args = ["rev-parse", "--path-format=absolute", "--git-path", "objects"];
        let objects = String::from_utf8_lossy(&self.git(&args, env.clone())?.checked()?.stdout)
            .trim()
            .to_owned();
        // A partial clone fetches the blobs the diff reads here, from its own remote: the borrowing repository has
        // none.
        let mut numstat = vec!["diff", "--text", "--no-ext-diff", "--no-textconv", "--numstat"];
        numstat.extend(commits.iter().map(String::as_str));
        self.git(&numstat, env.clone())?.checked()?;
        let format = self.git(&["rev-parse", "--show-object-format"], env)?.checked()?;
        let format = format!("--object-format={}", String::from_utf8_lossy(&format.stdout).trim());
        let root = tempfile::Builder::new().prefix("co-diff-").tempdir()?;
        let repo = root.path().join("objects.git");
        let init = [
            "git",
            "init",
            "-q",
            "--bare",
            "--template=",
            &format,
            &repo.to_string_lossy(),
        ]
        .map(str::to_owned);
        System::default()
            .run(&Command::new(init, DEADLINE).env(unconfigured()))?
            .checked()?;
        fs::create_dir_all(repo.join("objects/info"))?;
        fs::write(repo.join("objects/info/alternates"), format!("{objects}\n"))?;
        fs::create_dir_all(repo.join("info"))?;
        fs::write(repo.join("info/attributes"), ATTRIBUTES)?;
        let diff = Checkout::at(&repo).copy_diff(&commits);
        // Its error stops nothing: a folder left in the temp folder costs nothing.
        drop(root);
        diff
    }

    /// The read's step and the PR's whole patch, from this clone's git objects; refused where it lacks a commit or
    /// the PR's head does not descend from the reviewer's last one.
    pub fn measure(&self, read: &SinceRead) -> Result<Measure, SinceError> {
        for commit in [read.since, read.head] {
            self.resolve(commit).map_err(|why| read.refusal(self, why))?;
        }
        let tip = self.resolve(read.base_sha).map_err(|why| read.refusal(self, why))?;
        let start = self
            .merge_base(&tip, read.head)
            .map_err(|why| read.refusal(self, why))?;
        if !self.ancestor(read.since, read.head).map_err(SinceError::Change)? {
            return Err(SinceError::Unrelated {
                role: read.role.to_owned(),
                since: read.since.to_owned(),
                head: read.head.to_owned(),
            });
        }
        let size = self.tree_diff(read.since, read.head).map_err(SinceError::Change)?.len();
        let whole = self.tree_diff(&start, read.head).map_err(SinceError::Change)?.len();
        Ok(Measure { size, whole })
    }

    /// [`DIFF`] of `revs` here, under no setting of the caller's, so every member's git prints the same bytes.
    fn copy_diff(&self, revs: &[String]) -> Result<Vec<u8>, ChangeError> {
        let argv = ["git"]
            .into_iter()
            .chain(DIFF)
            .map(str::to_owned)
            .chain(revs.iter().cloned());
        let command = Command::new(argv, DEADLINE).cwd(&self.path).env(unconfigured());
        Ok(System::default().run(&command)?.checked()?.stdout)
    }

    fn git(&self, args: &[&str], env: Env) -> Result<Done, RunError> {
        let lead = ["git", "-C", &self.path.to_string_lossy()].map(str::to_owned);
        let argv = lead.into_iter().chain(args.iter().map(|arg| (*arg).to_owned()));
        System::default().run(&Command::new(argv, DEADLINE).env(env))
    }
}

/// The caller's environment without its `GIT_*` variables, and with none of the user's or the system's settings: git
/// reads only the repository it runs in.
fn unconfigured() -> Env {
    let mut env = Env::current().real().for_repo();
    env.0
        .retain(|name, _| !name.to_str().is_some_and(|name| name.starts_with("GIT_")));
    env.0.extend([
        (OsString::from("GIT_CONFIG_GLOBAL"), OsString::from("/dev/null")),
        (OsString::from("GIT_CONFIG_NOSYSTEM"), OsString::from("1")),
    ]);
    env
}
