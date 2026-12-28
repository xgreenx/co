//! A change in a clone that a member's command points at: the command hands over the files of its two commits, and the
//! daemon reads them as other people's code. The daemon opens nothing of the clone, so a command that may not read a folder
//! learns nothing of it here.

use std::{
    fs::{
        self,
        File,
    },
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    time::Duration,
};

use co_callers::{
    Shelf,
    ShelfError,
};

use co_core::{
    Command,
    CommandRunner,
    IfThere as _,
    Repo,
    RunError,
    Sha,
    daemon::{
        Route,
        Serves,
    },
};
use co_sys::{
    OwnFolder as _,
    PlainFile as _,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::callersindex::{
    IndexNews,
    Reviewed,
};

/// The folder of what the commands hand over, below that of the members, and of the copy that the daemon makes of one,
/// below its own.
const POINTED: &str = "pointed";
/// The ending of what is handed over.
const PACK: &str = "pack";
/// How long git may take to list or to pack the files of two commits.
const PACKS: Duration = Duration::from_secs(5 * 60);
/// How many bytes they may take.
const MOST: u64 = 2 * 1024 * 1024 * 1024;
/// How long the daemon holds an answer back for a build: a harness ends a command that says nothing for two minutes.
const WAITS: Duration = Duration::from_secs(100);
/// How many commands the daemon holds an answer back from at once.
const MOST_WAIT: usize = 16;
/// How long a command waits for the answer.
pub const ANSWERED: Duration = Duration::from_secs(WAITS.as_secs() + 20);

/// A change of a clone. A commit alone is both its ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pointed {
    /// The repository that the clone is of, by its origin.
    pub repo: Repo,
    /// The commit that it starts from.
    pub base: Sha,
    /// Its last commit.
    pub head: Sha,
}

/// Why the files of a change did not come over.
#[derive(Debug, Error)]
pub enum PointedError {
    /// Git did not list, pack or read them.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The indexes gave no answer.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
    /// They take too much.
    #[error("the files of the two commits take more than {} GB packed", MOST >> 30)]
    TooMuch,
    /// What was handed over is no file.
    #[error("{} is no plain file", .0.display())]
    NoFile(PathBuf),
    /// A file or a folder did not read or write.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// A repository of the two commits of a change alone, which goes with this value.
pub(crate) struct Copied {
    pub(crate) git_dir: PathBuf,
}

impl Drop for Copied {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.git_dir).if_there() {
            let copy = self.git_dir.display();
            tracing::warn!(%copy, %error, "the copy of a change that a command pointed at stays until the next one");
        }
    }
}

fn failed(path: &Path) -> impl FnOnce(io::Error) -> PointedError + use<> {
    let path = path.to_owned();
    move |source| PointedError::Io { path, source }
}

impl Pointed {
    /// Its two commits, the base first; the one where both are the same.
    pub(crate) fn commits(&self) -> impl Iterator<Item = &Sha> {
        let base = (self.base != self.head).then_some(&self.base);
        base.into_iter().chain([&self.head])
    }

    /// The folder of the repository's, below `members`.
    fn folder(&self, members: &Path) -> PathBuf {
        members.join(POINTED).join(self.repo.to_string())
    }

    /// What is handed over of it.
    fn file(&self, members: &Path) -> PathBuf {
        let name = format!("{}-{}", self.base, self.head);
        self.folder(members).join(name).with_extension(PACK)
    }

    /// Whether it was handed over and waits for its build.
    fn waits(&self, members: &Path) -> bool {
        self.file(members).exists()
    }

    /// Hands it over from `clone`, below `members`: the files of its two commits, and nothing of the commits before them.
    pub fn hand_over(
        &self,
        clone: &Path,
        members: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<(), PointedError> {
        let folder = self.folder(members);
        folder.make_own().map_err(failed(&folder))?;
        let laid = tempfile::tempdir_in(&folder).map_err(failed(&folder))?;
        let commits = self.commits().map(Sha::as_str);
        let list = ["rev-list", "--objects", "--no-walk"].into_iter();
        let list = Command::git(list.chain(commits), PACKS).cwd(clone);
        let objects = runner.run(&list)?.checked()?.stdout;
        let packed = laid.path().join(PACK);
        let packed = packed.to_string_lossy();
        let pack = Command::git(["pack-objects", "--quiet", &packed], PACKS);
        let name = runner.run(&pack.cwd(clone).input(objects))?.checked()?;
        let name = String::from_utf8_lossy(&name.stdout);
        let made = laid.path().join(format!("{PACK}-{}.{PACK}", name.trim()));
        if fs::metadata(&made).map_err(failed(&made))?.len() > MOST {
            return Err(PointedError::TooMuch);
        }
        let file = self.file(members);
        fs::rename(&made, &file).map_err(failed(&file))
    }

    /// Each that was handed over below `members`, by its repository's name and its own.
    pub(crate) fn all(members: &Path) -> Result<Vec<Pointed>, PointedError> {
        let folder = members.join(POINTED);
        let mut all = Vec::new();
        for owner in Pointed::names(&folder)? {
            for name in Pointed::names(&folder.join(&owner))? {
                let Ok(repo) = format!("{owner}/{name}").parse::<Repo>() else {
                    continue;
                };
                for file in Pointed::names(&folder.join(&owner).join(&name))? {
                    let ends = file.strip_suffix(PACK).and_then(|ends| {
                        let (base, head) = ends.strip_suffix('.')?.split_once('-')?;
                        Some((base.parse().ok()?, head.parse().ok()?))
                    });
                    all.extend(ends.map(|(base, head)| Pointed {
                        repo: repo.clone(),
                        base,
                        head,
                    }));
                }
            }
        }
        Ok(all)
    }

    /// The names in `folder` in the alphabet's order; none where it is no folder.
    fn names(folder: &Path) -> Result<Vec<String>, PointedError> {
        if !folder.is_dir() {
            return Ok(Vec::new());
        }
        let read = fs::read_dir(folder).map_err(failed(folder))?;
        let names = read.map(|entry| Ok(entry?.file_name().into_string().ok()));
        let names: io::Result<Vec<Option<String>>> = names.collect();
        let mut names: Vec<String> = names
            .map_err(failed(folder))?
            .into_iter()
            .flatten()
            .collect();
        names.sort();
        Ok(names)
    }

    /// Makes a repository below `state`, the daemon's folder, of what was handed over of it below `members`. Git checks each
    /// object against its name, so the commits are those that they are called.
    pub(crate) fn copied(
        &self,
        members: &Path,
        state: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Copied, PointedError> {
        let copied = Copied {
            git_dir: state.join(POINTED).join("copy.git"),
        };
        let git_dir = &copied.git_dir;
        // A daemon that ended meanwhile left its own.
        fs::remove_dir_all(git_dir)
            .if_there()
            .map_err(failed(git_dir))?;
        git_dir.make_own().map_err(failed(git_dir))?;
        let git = |args: &[&str]| -> Result<(), PointedError> {
            let git = Command::steady_git(args, PACKS).cwd(git_dir);
            runner.run(&git)?.checked()?;
            Ok(())
        };
        git(&["init", "--quiet", "--bare", "--template="])?;
        let handed = self.file(members);
        let from = handed.open_plain().map_err(failed(&handed))?;
        let mut from = from.ok_or_else(|| PointedError::NoFile(handed.clone()))?;
        if from.metadata().map_err(failed(&handed))?.len() > MOST {
            return Err(PointedError::TooMuch);
        }
        let pack = git_dir.join("objects/pack/pack-pointed.pack");
        let mut to = File::create(&pack).map_err(failed(&pack))?;
        io::copy(&mut from, &mut to).map_err(failed(&pack))?;
        git(&["index-pack", &pack.to_string_lossy()])?;
        // The commits before them are not there.
        let shallow = git_dir.join("shallow");
        let commits: String = self.commits().map(|one| format!("{one}\n")).collect();
        fs::write(&shallow, commits).map_err(failed(&shallow))?;
        for commit in self.commits() {
            git(&["cat-file", "-e", &format!("{commit}^{{commit}}")])?;
        }
        Ok(copied)
    }

    /// Takes away what was handed over of it below `members`: its build ended.
    pub(crate) fn let_go(&self, members: &Path) -> Result<(), PointedError> {
        let file = self.file(members);
        fs::remove_file(&file)
            .if_there()
            .map(drop)
            .map_err(failed(&file))
    }
}

/// How a change stands that a command points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pointing {
    /// Its last commit is the head of an open request of ours, which the daemon builds by itself.
    Soon,
    /// It was handed over, and its build goes on or waits.
    UnderWay,
    /// Nothing of it waits: it was not handed over yet, or its build ended.
    Rests,
}

/// `callers.point`: how a change stands that a command points at. Where it was handed over, the answer comes with the end of
/// its build, or after a while.
pub struct PointRoute;

impl Route for PointRoute {
    const NAME: &'static str = "callers.point";
    type Ask = PointAsk;
    type Answer = Pointing;
    const WRITES: bool = false;
}

/// What it is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointAsk {
    /// The change.
    pub pointed: Pointed,
    /// Whether the caller waits for its build.
    pub waits: bool,
}

/// Answers [`PointRoute`].
pub struct PointServed {
    /// The daemon's folder.
    pub state: PathBuf,
    /// The folder of the members' own files.
    pub members: PathBuf,
    /// Tells the open requests.
    pub reviewed: Arc<dyn Reviewed>,
    /// Has the duty look for what was handed over, and tells the end of each build.
    pub news: Arc<IndexNews>,
    /// How many wait for the end of a build now.
    pub waiting: AtomicUsize,
}

impl PointServed {
    /// Whether the daemon builds the last commit of `pointed` by itself, and did not yet.
    fn comes(&self, pointed: &Pointed) -> Result<bool, PointedError> {
        let open = self.reviewed.under_review(&pointed.repo);
        let is_ours = open.is_some_and(|open| {
            open.iter().any(|one| one.ours && one.head == pointed.head)
        });
        let shelf = Shelf::of(&self.state, &pointed.repo);
        Ok(is_ours
            && shelf.is_due(&pointed.head, Some(&pointed.base), Timestamp::now())?)
    }
}

/// The place of one that waits, given back when it is dropped.
struct Waiter<'w>(&'w AtomicUsize);

impl Waiter<'_> {
    /// A place, while fewer than [`MOST_WAIT`] are taken.
    fn of(waiting: &AtomicUsize) -> Option<Waiter<'_>> {
        waiting
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |taken| {
                (taken < MOST_WAIT).then_some(taken + 1)
            })
            .ok()
            .map(|_| Waiter(waiting))
    }
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Serves for PointServed {
    type Route = PointRoute;
    type Error = PointedError;

    fn serve(&self, ask: PointAsk) -> Result<Pointing, PointedError> {
        let PointAsk { pointed, waits } = ask;
        if !pointed.waits(&self.members) {
            return Ok(match self.comes(&pointed)? {
                true => Pointing::Soon,
                false => Pointing::Rests,
            });
        }
        self.news.point();
        // Each that waits holds a thread of the daemon: one too many is told at once that the build goes on.
        let waiter = waits.then(|| Waiter::of(&self.waiting)).flatten();
        let longest = if waiter.is_some() {
            WAITS
        } else {
            Duration::ZERO
        };
        let ended = self
            .news
            .ends_within(longest, || pointed.waits(&self.members));
        Ok(if ended {
            Pointing::Rests
        } else {
            Pointing::UnderWay
        })
    }
}
