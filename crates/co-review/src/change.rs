//! The change a seat reviews, read from a member's clone holding both heads: a commit named in full, where the head
//! left its base, and the tree diff `co pr diff` prints and whose size caps a since-read.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{Command, CommandRunner, Done, Env, Refusal, RunError, System};
use tempfile::TempDir;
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
/// and diffs as text, so no attribute turns its lines into "Binary files differ", a textconv or a filter's output, and
/// merges by git's three-way merge, so none settles a conflict.
const ATTRIBUTES: &str = "* diff merge -text -eol -filter -ident -working-tree-encoding\n";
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
    /// The PR's base does not hold what the reviewer's last verdict was given on, so the PR may hold lines that verdict
    /// took for its base's.
    #[error("the base of your last {role} verdict is not in the PR's base {base_sha}: read the whole change")]
    OtherBase {
        /// The reviewer's role.
        role: String,
        /// The PR's base tip.
        base_sha: String,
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

/// The fetch that brings a since-read's commits into the clone: the reviewer's last head, the PR's head, the base tip
/// and the one the last verdict was given on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetch {
    clone: PathBuf,
    commits: Vec<String>,
}

impl fmt::Display for Fetch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`git -C {} fetch origin {}`",
            self.clone.display(),
            self.commits.join(" ")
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
    /// The base tip the last typed verdict was given on; none where it names none.
    pub read_on: Option<&'a str>,
}

impl SinceRead<'_> {
    /// `why` as this read's refusal: a commit the clone lacks names the fetch that brings every one it reads.
    fn refusal(&self, clone: &Checkout, why: ChangeError) -> SinceError {
        match why {
            ChangeError::Missing { .. } | ChangeError::NoMergeBase { .. } => SinceError::Unfetched {
                why,
                fetch: Box::new(Fetch {
                    clone: clone.path.clone(),
                    commits: [self.since, self.head, self.base_sha]
                        .into_iter()
                        .chain(self.read_on.filter(|read_on| *read_on != self.base_sha))
                        .map(str::to_owned)
                        .collect(),
                }),
            },
            other => SinceError::Change(other),
        }
    }
}

/// The change a since-read reads: from the reviewer's last head, or, where the PR merged its base since, from what git
/// makes of that head and the merged base by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The base's commit the step leaves out; none where it starts at the reviewer's last head.
    pub merged: Option<String>,
    /// The paths it changes, as [`Checkout::files`] lists them.
    pub files: String,
    /// Its tree diff.
    pub diff: Vec<u8>,
}

/// What the since-read cap compares: the read's step and the size of the PR's whole patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measure {
    /// The change the read reads.
    pub step: Step,
    /// The bytes of the tree diff from where the PR's head left its base to that head.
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

    /// `base..head` at its real paths, from a [`Borrowed`] repository, so every member measures one size.
    pub fn tree_diff(&self, base: &str, head: &str) -> Result<Vec<u8>, ChangeError> {
        let env = Checkout::literal();
        let mut commits = Vec::new();
        for rev in [base, head] {
            let named = format!("{rev}^{{commit}}");
            let done = self
                .git(&["rev-parse", "--verify", "--end-of-options", &named], env.clone())?
                .checked()?;
            commits.push(String::from_utf8_lossy(&done.stdout).trim().to_owned());
        }
        self.bring(&commits[0], &commits[1])?.checked()?;
        self.borrowed()?.checkout().copy_diff(&commits)
    }

    /// The caller's environment without the switches that change how git reads a path.
    fn literal() -> Env {
        let mut env = Env::current().real().for_repo();
        env.0
            .retain(|name, _| !PATHSPEC_SWITCHES.iter().any(|switch| name == switch));
        env
    }

    /// Reads the files that differ between two commits: a partial clone fetches their blobs from its own remote, and a
    /// [`Borrowed`] repository has none.
    fn bring(&self, from: &str, to: &str) -> Result<Done, RunError> {
        let numstat = [
            "diff",
            "--text",
            "--no-ext-diff",
            "--no-textconv",
            "--numstat",
            from,
            to,
        ];
        self.git(&numstat, Checkout::literal())
    }

    /// A bare repository that borrows this clone's objects.
    fn borrowed(&self) -> Result<Borrowed, ChangeError> {
        let env = Checkout::literal();
        let args = ["rev-parse", "--path-format=absolute", "--git-path", "objects"];
        let objects = String::from_utf8_lossy(&self.git(&args, env.clone())?.checked()?.stdout)
            .trim()
            .to_owned();
        let format = self.git(&["rev-parse", "--show-object-format"], env)?.checked()?;
        let format = format!("--object-format={}", String::from_utf8_lossy(&format.stdout).trim());
        let borrowed = Borrowed {
            root: tempfile::Builder::new().prefix("co-diff-").tempdir()?,
        };
        let repo = borrowed.path();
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
        Ok(borrowed)
    }

    /// The change from `since` to `head`. `start` is the base's commit `head` holds: where `since` lacks it, the step
    /// starts from the tree git merges the two into, so it shows what the PR changed and each place it merged
    /// otherwise. A conflict, or a merge git cannot make, leaves the step whole.
    fn step(&self, since: &str, start: &str, head: &str) -> Result<Step, ChangeError> {
        if !self.ancestor(start, since)? {
            let borrowed = self.borrowed()?;
            if let Some(tree) = self.merged(&borrowed, since, start)?
                && self.bring(start, head)?.succeeded()
                && self.bring(since, head)?.succeeded()
            {
                let repo = borrowed.checkout();
                return Ok(Step {
                    merged: Some(start.to_owned()),
                    files: repo.files(&tree, head)?,
                    diff: repo.copy_diff(&[tree, head.to_owned()])?,
                });
            }
        }
        Ok(Step {
            merged: None,
            files: self.files(since, head)?,
            diff: self.tree_diff(since, head)?,
        })
    }

    /// The tree git merges `ours` and `theirs` into, written to `borrowed`; none on a conflict or where git fails.
    fn merged(&self, borrowed: &Borrowed, ours: &str, theirs: &str) -> Result<Option<String>, ChangeError> {
        let fork = match self.merge_base(ours, theirs) {
            Ok(fork) => fork,
            Err(ChangeError::NoMergeBase { .. }) => return Ok(None),
            Err(failed) => return Err(failed),
        };
        for side in [ours, theirs] {
            if !self.bring(&fork, side)?.succeeded() {
                return Ok(None);
            }
        }
        let argv = ["git", "merge-tree", "--write-tree", "--no-messages", ours, theirs].map(str::to_owned);
        let command = Command::new(argv, DEADLINE).cwd(borrowed.path()).env(unconfigured());
        let done = System::default().run(&command)?;
        Ok(done
            .succeeded()
            .then(|| String::from_utf8_lossy(&done.stdout).trim().to_owned()))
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
        let held = match read.read_on {
            Some(read_on) => {
                let read_on = self.resolve(read_on).map_err(|why| read.refusal(self, why))?;
                self.ancestor(&read_on, &tip).map_err(SinceError::Change)?
            }
            None => false,
        };
        if !held {
            return Err(SinceError::OtherBase {
                role: read.role.to_owned(),
                base_sha: read.base_sha.to_owned(),
            });
        }
        let step = self.step(read.since, &start, read.head).map_err(SinceError::Change)?;
        let whole = self.tree_diff(&start, read.head).map_err(SinceError::Change)?.len();
        Ok(Measure { step, whole })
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

/// A bare repository that borrows a clone's objects and whose `info/attributes` is [`ATTRIBUTES`]: no attribute or
/// setting of the clone or the caller changes what git makes there. What git writes there goes with its folder.
struct Borrowed {
    root: TempDir,
}

impl Borrowed {
    fn path(&self) -> PathBuf {
        self.root.path().join("objects.git")
    }

    fn checkout(&self) -> Checkout {
        Checkout::at(self.path())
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
