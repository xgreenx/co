//! What a member's work folder shows of its work on a repository: its clones, when each last changed and where it
//! stands.

use std::{
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    CommandRunner,
    GitDir,
    Home,
    OthersClone,
    PushRef,
    Refusal,
    Repo,
    Sha,
    company::places,
};
use co_github::NotFound;
use jiff::Timestamp;

/// How long git has for each question about a clone.
const GIT_DEADLINE: Duration = Duration::from_secs(30);
/// How many folders deep a clone lies in the work folder at most.
const DEEP: usize = 2;

/// The clones in one member's work folder.
pub(crate) struct Clones<'r> {
    folder: PathBuf,
    /// The home that the checkouts of local projects stand below.
    home: &'r Home,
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
    /// The branch of origin that holds the same commit; not told where the clone does not know origin's default branch.
    pub(crate) pushed: Result<Option<PushRef>, NotFound>,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.branch {
            Some(branch) => write!(f, "branch `{branch}` at {}", self.head)?,
            None => write!(f, "commit {}", self.head)?,
        }
        match &self.pushed {
            Ok(Some(_)) => {}
            Ok(None) => f.write_str(", which origin does not have")?,
            Err(why) => write!(f, " ({why})")?,
        }
        if self.changed > 0 {
            write!(f, ", with {} changed and not committed", self.changed)?;
        }
        write!(f, ", in {}", self.path.display())
    }
}

/// What a work folder holds, as deep as a clone lies in it.
#[derive(Debug, Default)]
struct Paths {
    clones: Vec<PathBuf>,
    /// Those in no clone.
    files: Vec<PathBuf>,
}

/// A file or folder of a work folder.
trait Looked {
    /// When it changed last.
    fn changed_at(&self) -> io::Result<Timestamp>;
    /// The refusal that names it where it does not read.
    fn unread(&self) -> impl Fn(io::Error) -> Refusal + '_;
}

impl Looked for Path {
    fn changed_at(&self) -> io::Result<Timestamp> {
        let at = fs::symlink_metadata(self)?.modified()?;
        Timestamp::try_from(at).map_err(io::Error::other)
    }

    fn unread(&self) -> impl Fn(io::Error) -> Refusal + '_ {
        move |error| Refusal::new(format!("{} does not read: {error}", self.display()))
    }
}

impl<'r> Clones<'r> {
    /// Those of the member `name`, whose work folder lies in `work`.
    pub(crate) fn of(
        work: &Path,
        name: &str,
        home: &'r Home,
        runner: &'r dyn CommandRunner,
    ) -> Clones<'r> {
        Clones {
            folder: work.join(name),
            home,
            runner,
        }
    }

    fn git(&self, clone: &Path, args: &[&str]) -> Result<Option<String>, Refusal> {
        let done = OthersClone::at(clone, self.runner, GIT_DEADLINE).git(args)?;
        let said = || String::from_utf8_lossy(&done.stdout).trim_end().to_owned();
        Ok(done.succeeded().then(said))
    }

    /// What git answers, refused where it fails.
    fn told(&self, clone: &Path, args: &[&str]) -> Result<String, Refusal> {
        self.git(clone, args)?.ok_or_else(|| {
            Refusal::new(format!(
                "git {} fails in {}",
                args.join(" "),
                clone.display()
            ))
        })
    }

    /// The folders in the work folder that hold a clone or a worktree, and the files beside them; none where the member
    /// has no work folder.
    fn paths(&self) -> Result<Paths, Refusal> {
        let (mut found, mut level) = (Paths::default(), vec![self.folder.clone()]);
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
                        found.files.push(path);
                    } else if path.join(".git").exists() {
                        found.clones.push(path);
                    } else {
                        below.push(path);
                    }
                }
            }
            level = below;
        }
        Ok(found)
    }

    /// Those of `repos`, or every one where `repos` names none.
    pub(crate) fn worked(&self, repos: &[Repo]) -> Result<Vec<Worked>, Refusal> {
        let mut found = Vec::new();
        for path in self.paths()?.clones {
            let clone = GitDir::of(&path);
            let Some(repo) =
                clone.and_then(|clone| clone.repository(places(), self.home))
            else {
                continue;
            };
            if repos.is_empty() || repos.contains(&repo) {
                found.push(self.read(path, repo)?);
            }
        }
        Ok(found)
    }

    /// When a file beside the clones changed last: a report, a measurement or a page stands in none.
    pub(crate) fn written(&self) -> Result<Option<Timestamp>, Refusal> {
        let files = self.paths()?.files;
        let times: Result<Vec<Timestamp>, Refusal> = files
            .iter()
            .map(|file| file.changed_at().map_err(file.unread()))
            .collect();
        Ok(times?.into_iter().max())
    }

    fn read(&self, path: PathBuf, repo: Repo) -> Result<Worked, Refusal> {
        let git_dir =
            PathBuf::from(self.told(&path, &["rev-parse", "--absolute-git-dir"])?);
        // Git writes a line there as a commit is made or another is checked out; a clone without it has its `HEAD`.
        let moves = git_dir.join("logs/HEAD");
        let mut last = moves
            .changed_at()
            .or_else(|_| git_dir.join("HEAD").changed_at())
            .map_err(git_dir.unread())?;
        let status =
            self.told(&path, &["status", "--porcelain", "--no-renames", "-z"])?;
        let mut changed = 0;
        for file in status.split('\0').filter_map(|line| line.get(3..)) {
            changed += 1;
            let file = path.join(file);
            match file.changed_at() {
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

    /// Where the clone of `repo` stands that holds the work with the commit `head`: one that stands at it, else one whose
    /// commits go on from it, and of several the one that changed last. None where no clone holds it.
    pub(crate) fn standing(
        &self,
        repo: &Repo,
        head: &Sha,
    ) -> Result<Option<Place>, Refusal> {
        let (mut at, mut after) = (Vec::new(), Vec::new());
        for path in self.paths()?.clones {
            let its =
                GitDir::of(&path).and_then(|clone| clone.repository(places(), self.home));
            if its.as_ref() != Some(repo) {
                continue;
            }
            let stands = self.git(&path, &["rev-parse", "-q", "--verify", "HEAD"])?;
            if stands.as_deref() == Some(head.as_str()) {
                at.push(path);
            } else if at.is_empty()
                && self
                    .git(
                        &path,
                        &["merge-base", "--is-ancestor", head.as_str(), "HEAD"],
                    )?
                    .is_some()
            {
                after.push(path);
            }
        }
        let holding = if at.is_empty() { after } else { at };
        let worked = holding
            .into_iter()
            .map(|path| self.read(path, repo.clone()));
        let worked: Vec<Worked> = worked.collect::<Result<_, _>>()?;
        let newest = worked.iter().max_by_key(|clone| clone.last);
        newest.map(|clone| self.place(clone)).transpose()
    }

    /// Where `clone` stands.
    pub(crate) fn place(&self, clone: &Worked) -> Result<Place, Refusal> {
        let path = &clone.path;
        let branch = self.git(path, &["symbolic-ref", "--short", "-q", "HEAD"])?;
        let repo = clone.repo.clone();
        let pushed = match GitDir::of(path).and_then(|clone| clone.origin_main()) {
            Some(main) => Ok(PushRef::pushed(repo, &main, |args| self.git(path, args))?),
            None => Err(NotFound::NoMain(repo)),
        };
        Ok(Place {
            path: path.clone(),
            changed: clone.changed,
            head: self.told(path, &["rev-parse", "--short", "HEAD"])?,
            pushed,
            branch,
        })
    }
}
