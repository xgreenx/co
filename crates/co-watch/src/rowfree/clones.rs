//! What a member's work folder shows of its work on a repository: its clones, when each last changed and where it
//! stands.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{Command, CommandRunner, Env, PushRef, Refusal, Repo};
use jiff::Timestamp;

/// How long git has for each question about a clone.
const GIT_DEADLINE: Duration = Duration::from_secs(30);
/// How many folders deep a clone lies in the work folder at most.
const DEEP: usize = 2;

/// The clones in one member's work folder.
pub(crate) struct Clones<'r> {
    folder: PathBuf,
    runner: &'r dyn CommandRunner,
}

/// A clone, and when its files or its commits changed last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Worked {
    path: PathBuf,
    repo: Repo,
    pub(crate) last: Timestamp,
    /// How many files hold changes nobody committed.
    changed: usize,
}

/// Where a clone stands, for the one who goes on with its work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    path: PathBuf,
    changed: usize,
    head: String,
    /// Its branch; none where it stands on a commit alone.
    branch: Option<String>,
    /// That branch where origin has it at the same commit.
    pub(crate) pushed: Option<PushRef>,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.branch {
            Some(branch) => write!(f, "branch `{branch}` at {}", self.head)?,
            None => write!(f, "commit {}", self.head)?,
        }
        if self.pushed.is_none() {
            f.write_str(", which origin does not have")?;
        }
        if self.changed > 0 {
            write!(f, ", with {} changed and not committed", self.changed)?;
        }
        write!(f, ", in {}", self.path.display())
    }
}

/// A file or folder of a work folder that does not read.
trait Unread {
    /// The refusal that names it.
    fn unread(&self) -> impl Fn(io::Error) -> Refusal + '_;
}

impl Unread for Path {
    fn unread(&self) -> impl Fn(io::Error) -> Refusal + '_ {
        move |error| Refusal::new(format!("{} does not read: {error}", self.display()))
    }
}

impl<'r> Clones<'r> {
    /// Those of the member `name`, whose work folder lies in `work`.
    pub(crate) fn of(work: &Path, name: &str, runner: &'r dyn CommandRunner) -> Clones<'r> {
        Clones {
            folder: work.join(name),
            runner,
        }
    }

    fn git(&self, clone: &Path, args: &[&str]) -> Result<Option<String>, Refusal> {
        let argv = ["git", "--no-optional-locks"].iter().chain(args);
        let command = Command::new(argv.map(|word| (*word).to_owned()), GIT_DEADLINE)
            .cwd(clone)
            .env(Env::current().real().for_repo());
        let done = self.runner.run(&command)?;
        let said = || String::from_utf8_lossy(&done.stdout).trim_end().to_owned();
        Ok(done.succeeded().then(said))
    }

    /// What git answers, refused where it fails.
    fn told(&self, clone: &Path, args: &[&str]) -> Result<String, Refusal> {
        self.git(clone, args)?
            .ok_or_else(|| Refusal::new(format!("git {} fails in {}", args.join(" "), clone.display())))
    }

    /// The folders in the work folder that hold a clone or a worktree; none where the member has no work folder.
    fn paths(&self) -> Result<Vec<PathBuf>, Refusal> {
        let (mut found, mut level) = (Vec::new(), vec![self.folder.clone()]);
        for _ in 0..DEEP {
            let mut below = Vec::new();
            for folder in level {
                let entries = match fs::read_dir(&folder) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    entries => entries.map_err(folder.unread())?,
                };
                for entry in entries {
                    let entry = entry.map_err(folder.unread())?;
                    let path = entry.path();
                    if !entry.file_type().map_err(path.unread())?.is_dir() {
                        continue;
                    }
                    match path.join(".git").exists() {
                        true => found.push(path),
                        false => below.push(path),
                    }
                }
            }
            level = below;
        }
        Ok(found)
    }

    /// Those of `repos`, or every one where `repos` names none.
    pub(crate) fn worked(&self, repos: &[String]) -> Result<Vec<Worked>, Refusal> {
        let mut found = Vec::new();
        for path in self.paths()? {
            let origin = self.git(&path, &["remote", "get-url", "origin"])?;
            let Some(repo) = origin.and_then(|url| Repo::of_remote(&url)) else {
                continue;
            };
            if repos.is_empty() || repos.iter().any(|named| named == repo.as_str()) {
                found.push(self.read(path, repo)?);
            }
        }
        Ok(found)
    }

    fn read(&self, path: PathBuf, repo: Repo) -> Result<Worked, Refusal> {
        let changed_at = |path: &Path| -> io::Result<Timestamp> {
            let at = fs::symlink_metadata(path)?.modified()?;
            Timestamp::try_from(at).map_err(io::Error::other)
        };
        let git_dir = PathBuf::from(self.told(&path, &["rev-parse", "--absolute-git-dir"])?);
        // Git writes a line there as a commit is made or another is checked out; a clone without it has its `HEAD`.
        let moves = git_dir.join("logs/HEAD");
        let mut last = changed_at(&moves)
            .or_else(|_| changed_at(&git_dir.join("HEAD")))
            .map_err(git_dir.unread())?;
        let status = self.told(&path, &["status", "--porcelain", "--no-renames", "-z"])?;
        let mut changed = 0;
        for file in status.split('\0').filter_map(|line| line.get(3..)) {
            changed += 1;
            let file = path.join(file);
            match changed_at(&file) {
                Ok(at) => last = last.max(at),
                // A deleted file has no time of its own.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err((file.unread())(error)),
            }
        }
        Ok(Worked {
            path,
            repo,
            last,
            changed,
        })
    }

    /// Where `clone` stands.
    pub(crate) fn place(&self, clone: &Worked) -> Result<Place, Refusal> {
        let path = &clone.path;
        let branch = self.git(path, &["symbolic-ref", "--short", "-q", "HEAD"])?;
        let pushed = match &branch {
            Some(branch) => {
                let there = format!("refs/remotes/origin/{branch}");
                let there = self.git(path, &["rev-parse", "-q", "--verify", &there])?;
                there.is_some() && there == self.git(path, &["rev-parse", "HEAD"])?
            }
            None => false,
        };
        Ok(Place {
            path: path.clone(),
            changed: clone.changed,
            head: self.told(path, &["rev-parse", "--short", "HEAD"])?,
            pushed: branch.clone().filter(|_| pushed).map(|branch| PushRef {
                repo: clone.repo.clone(),
                branch,
            }),
            branch,
        })
    }
}
