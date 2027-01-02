//! A change in a clone that a member's command points at: the command hands over the files of its two commits, and the
//! daemon reads them as other people's code. The daemon opens nothing of the clone, so a command that may not read a folder
//! learns nothing of it here.

use std::{
    ffi::{
        OsStr,
        OsString,
    },
    fmt,
    fs::{
        self,
        File,
    },
    io::{
        self,
        ErrorKind,
        Read as _,
    },
    os::unix::ffi::OsStrExt as _,
    path::{
        Path,
        PathBuf,
    },
    process,
    sync::{
        Arc,
        atomic::AtomicUsize,
    },
    time::{
        Duration,
        SystemTime,
    },
};

use co_callers::{
    Shelf,
    ShelfError,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    IfThere as _,
    Repo,
    RunError,
    Sha,
    daemon::{
        HeldAsk,
        Route,
        Serves,
    },
};
use co_sys::{
    OwnFolder as _,
    PlainFolder,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    callersindex::{
        Compiles,
        IndexNews,
        Reviewed,
    },
    clonetexts::TEXTS,
    pushed::PUSHED,
};

/// The folder of what the commands hand over, below that of the members, and of the copy that the daemon makes of one,
/// below its own.
const POINTED: &str = "pointed";
/// The ending of what is handed over.
const PACK: &str = "pack";
/// The first letters of the folder that a command packs in.
const LAID: &str = "laid-";
/// How long git may take to list or to pack the files of two commits.
const PACKS: Duration = Duration::from_secs(5 * 60);
/// How many bytes they may take.
const MOST: u64 = 2 * 1024 * 1024 * 1024;
/// How long the daemon holds an answer back for a build: a harness ends a command that says nothing for two minutes.
const WAITS: Duration = Duration::from_secs(100);
/// How many commands the daemon holds an answer back from at once.
const MOST_WAIT: usize = 16;
/// How long the way of an ask to the daemon and back may take.
const REACHES: Duration = Duration::from_secs(5);
/// How long a command waits for an answer that waits for no build.
const AT_ONCE: Duration = Duration::from_secs(10);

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

/// A repository of the two commits of a change alone, which goes with this value. Its name begins with the pid of the daemon
/// that made it: the build of one that ended works on in its own.
pub(crate) struct Copied {
    pub(crate) git_dir: PathBuf,
}

impl Copied {
    /// How the name of each begins that this daemon makes.
    fn begins() -> String {
        format!("{}-", process::id())
    }

    /// An empty folder for one below `folder`.
    fn below(folder: &Path) -> io::Result<Copied> {
        folder.make_own()?;
        let named = tempfile::Builder::new()
            .prefix(&Copied::begins())
            .suffix(".git")
            .tempdir_in(folder)?;
        Ok(Copied {
            git_dir: named.keep(),
        })
    }

    /// Takes away each below `state`, the daemon's folder, that a daemon before this one left, once no build goes on that one
    /// began: such a build starts git in its copy until its end.
    pub(crate) fn let_old_go(state: &Path, compiler: &dyn Compiles) {
        let old = [POINTED, PUSHED, TEXTS]
            .map(|top| Copied::old(&state.join(top)))
            .concat();
        if old.is_empty() || compiler.builds_for_one_before() {
            return;
        }
        for git_dir in old {
            drop(Copied { git_dir });
        }
    }

    /// Those in `folder` that this daemon did not make.
    fn old(folder: &Path) -> Vec<PathBuf> {
        let own = Copied::begins();
        let read = || -> io::Result<Vec<PathBuf>> {
            let entries = fs::read_dir(folder).if_there()?.into_iter().flatten();
            let paths = entries.map(|entry| Ok(entry?.path()));
            paths.collect()
        };
        let mut old = read().unwrap_or_else(|error| {
            let folder = folder.display();
            tracing::warn!(%folder, %error, "the copies that a daemon before left are not read");
            Vec::new()
        });
        old.retain(|copy| {
            let name = copy.file_name().unwrap_or_default();
            !name.to_string_lossy().starts_with(&own)
        });
        old
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.git_dir).if_there() {
            let copy = self.git_dir.display();
            tracing::warn!(%copy, %error, "the copy of a change stays until the next start");
        }
    }
}

fn failed(path: &Path) -> impl FnOnce(io::Error) -> PointedError + use<> {
    let path = path.to_owned();
    move |source| PointedError::Io { path, source }
}

impl Pointed {
    /// Its two commits, the base first; the one where both are the same.
    fn commits(&self) -> impl Iterator<Item = &Sha> {
        let base = (self.base != self.head).then_some(&self.base);
        base.into_iter().chain([&self.head])
    }

    /// It as a command hands it over that asks what it reaches.
    fn handed(&self) -> Handed<'_> {
        Handed {
            change: self,
            top: POINTED,
        }
    }

    /// The change of `repo` whose file is called `name`.
    fn of_file(repo: &Repo, name: &str) -> Option<Pointed> {
        let commits = name.strip_suffix(PACK)?.strip_suffix('.')?;
        let (base, head) = commits.split_once('-')?;
        Some(Pointed {
            repo: repo.clone(),
            base: base.parse().ok()?,
            head: head.parse().ok()?,
        })
    }

    /// Whether it was handed over and waits for its build.
    fn waits(&self, members: &Path) -> bool {
        self.handed().waits(members)
    }

    /// Hands it over from `clone`, below `members`: the files of its two commits, and nothing of the commits before them.
    pub fn hand_over(
        &self,
        clone: &Path,
        members: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<(), PointedError> {
        self.handed().hand_over(clone, members, runner)
    }

    /// Each that was handed over below `members`, the first one first. A folder that does not read keeps none of the others
    /// back.
    pub(crate) fn all(members: &Path, now: Timestamp) -> Vec<Pointed> {
        Pointed::all_in((members, POINTED), now)
    }

    /// The same of those in the folder `top`, which holds what is handed over for one purpose.
    pub(crate) fn all_in(
        (members, top): (&Path, &'static str),
        now: Timestamp,
    ) -> Vec<Pointed> {
        let files = Pointed::files(members, top, now).into_iter();
        let mut changes: Vec<Pointed> = files
            .filter_map(|(repo, _, file)| Pointed::of_file(&repo, &file))
            .collect();
        changes.sort_by_cached_key(|change| Handed { change, top }.written(members));
        changes
    }

    /// Takes away each file below `top` of the `members` that was handed over longer than `waits` before `now`: whoever asked
    /// for its build waits no more.
    pub(crate) fn let_old_go(
        members: &Path,
        top: &str,
        (waits, now): (Duration, Timestamp),
    ) {
        for (repo, below, file) in Pointed::files(members, top, now) {
            let gone = || -> io::Result<()> {
                let (folder, name) =
                    (PlainFolder::below(members, &below)?, OsStr::new(&file));
                match folder.written(name)? {
                    Some(written) if written + waits < SystemTime::from(now) => {
                        folder.remove(name)
                    }
                    _ => Ok(()),
                }
            };
            if let Err(error) = gone() {
                tracing::warn!(%repo, %file, %error, "what was handed over stays until the next start");
            }
        }
    }

    /// The files below `top` of the `members`, each with its repository and its folder. The folder of a command that ended as it
    /// packed goes, once no packing at `now` can be as old.
    fn files(members: &Path, top: &str, now: Timestamp) -> Vec<(Repo, PathBuf, String)> {
        let mut files = Vec::new();
        for (repo, folder) in Pointed::repos(members, top) {
            for file in Pointed::names(members, &folder) {
                if !file.starts_with(LAID) {
                    files.push((repo.clone(), folder.clone(), file));
                } else if let Err(error) =
                    Pointed::let_laid_go(members, (&folder, &file), now)
                {
                    tracing::warn!(%repo, %file, %error, "what a command left as it packed stays until the next look");
                }
            }
        }
        files
    }

    /// The repositories with a folder below `top` of the `members`, each with it.
    fn repos(members: &Path, top: &str) -> Vec<(Repo, PathBuf)> {
        let folder = Path::new(top);
        let owners = Pointed::names(members, folder).into_iter();
        let named = owners.flat_map(|owner| {
            let names = Pointed::names(members, &folder.join(&owner)).into_iter();
            names.map(move |name| format!("{owner}/{name}"))
        });
        let repos =
            named.filter_map(|name| Some((name.parse().ok()?, folder.join(name))));
        repos.collect()
    }

    /// Takes away `laid` in the folder `below`, where a command packed that ended before.
    fn let_laid_go(
        members: &Path,
        (below, laid): (&Path, &str),
        now: Timestamp,
    ) -> io::Result<()> {
        // The command may end meanwhile, and its folder with it.
        let path = members.join(below).join(laid);
        let Some(about) = fs::symlink_metadata(path).if_there()? else {
            return Ok(());
        };
        // It lists, then it packs, and each may take as long.
        if SystemTime::from(now) < about.modified()? + 2 * PACKS {
            return Ok(());
        }
        let laid_in = below.join(laid);
        let folder = PlainFolder::below(members, &laid_in)?;
        for file in folder.names()? {
            // Git writes a pack in this folder before it has its name.
            if file == PACK
                && let Ok(packs) = PlainFolder::below(members, &laid_in.join(PACK))
            {
                for half in packs.names()? {
                    packs.remove(&half)?;
                }
                folder.remove_empty(&file)?;
                continue;
            }
            folder.remove(&file)?;
        }
        PlainFolder::below(members, below)?
            .remove_empty(laid.as_ref())
            .map(drop)
    }

    /// The names in the folder `below` the one of the `members`, in the alphabet's order; none where it is no folder.
    fn names(members: &Path, below: &Path) -> Vec<String> {
        let names = PlainFolder::below(members, below).and_then(|folder| folder.names());
        let names = names.unwrap_or_else(|error| {
            let is_none = [ErrorKind::NotFound, ErrorKind::NotADirectory];
            if !is_none.contains(&error.kind()) {
                let folder = below.display();
                tracing::warn!(%folder, %error, "what commands handed over there is not read");
            }
            Vec::new()
        });
        let names = names.into_iter().filter_map(|name| name.into_string().ok());
        let mut names: Vec<String> = names.collect();
        names.sort();
        names
    }

    /// Makes a repository below `state`, the daemon's folder, of what was handed over of it below `members`.
    pub(crate) fn copied(
        &self,
        members: &Path,
        state: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Copied, PointedError> {
        self.handed().copied(members, state, runner)
    }

    /// Takes away what was handed over of it below `members`: its build ended.
    pub(crate) fn let_go(&self, members: &Path) -> Result<(), PointedError> {
        self.handed().let_go(members)
    }
}

/// A change on its way from a clone to the daemon: a file below the folder of the members that holds the files of its two
/// commits. The daemon opens nothing of the clone.
#[derive(Clone, Copy)]
pub(crate) struct Handed<'c> {
    pub(crate) change: &'c Pointed,
    /// The folder of those that are handed over for one purpose.
    pub(crate) top: &'static str,
}

impl Handed<'_> {
    /// The folder of the repository's, below that of the members.
    fn folder(&self) -> PathBuf {
        Path::new(self.top).join(self.change.repo.to_string())
    }

    /// The name in it of what is handed over.
    fn name(&self) -> OsString {
        format!("{}-{}.{PACK}", self.change.base, self.change.head).into()
    }

    /// The path of that, below `members`, for a person to read.
    fn file(&self, members: &Path) -> PathBuf {
        members.join(self.folder()).join(self.name())
    }

    /// That folder as the daemon opens it: a member writes above it too, so no part of its path may be a link.
    fn opened(&self, members: &Path) -> io::Result<PlainFolder> {
        PlainFolder::below(members, &self.folder())
    }

    /// Whether it was handed over and waits for its build.
    pub(crate) fn waits(&self, members: &Path) -> bool {
        self.written(members).is_some()
    }

    /// When it was handed over; none where it waits no more.
    fn written(&self, members: &Path) -> Option<SystemTime> {
        let folder = self.opened(members).ok()?;
        folder.written(&self.name()).ok()?
    }

    /// Hands it over from `clone`, below `members`: the files of its two commits, and nothing of the commits before them.
    /// Nothing is written in `clone`, which may be a copy that the caller only reads: git has a folder of objects of its own
    /// beside the pack, and borrows those of `clone`. What a clone with a part of the objects lacks is fetched into that folder.
    pub(crate) fn hand_over(
        &self,
        clone: &Path,
        members: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<(), PointedError> {
        let folder = members.join(self.folder());
        folder.make_own().map_err(failed(&folder))?;
        let laid = tempfile::Builder::new().prefix(LAID).tempdir_in(&folder);
        let laid = laid.map_err(failed(&folder))?;
        let env = Env::current().real().for_repo();
        let asks = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ];
        let asks = Command::git(asks, PACKS).cwd(clone).env(env.clone());
        let lent = runner.run(&asks)?.checked()?.stdout;
        let lent = lent.strip_suffix(b"\n").unwrap_or(&lent);
        let mut borrows = env;
        borrows.0.extend([
            ("GIT_OBJECT_DIRECTORY".into(), laid.path().into()),
            (
                "GIT_ALTERNATE_OBJECT_DIRECTORIES".into(),
                OsStr::from_bytes(lent).to_owned(),
            ),
        ]);
        let commits = self.change.commits().map(Sha::as_str);
        let list = ["rev-list", "--objects", "--no-walk"].into_iter();
        let list = Command::git(list.chain(commits), PACKS).cwd(clone);
        let objects = runner.run(&list.env(borrows.clone()))?.checked()?.stdout;
        let packed = laid.path().join(PACK);
        let packed = packed.to_string_lossy();
        let pack = Command::git(["pack-objects", "--quiet", &packed], PACKS);
        let pack = pack.cwd(clone).env(borrows).input(objects);
        let name = runner.run(&pack)?.checked()?;
        let name = String::from_utf8_lossy(&name.stdout);
        let made = laid.path().join(format!("{PACK}-{}.{PACK}", name.trim()));
        if fs::metadata(&made).map_err(failed(&made))?.len() > MOST {
            return Err(PointedError::TooMuch);
        }
        let file = self.file(members);
        fs::rename(&made, &file).map_err(failed(&file))
    }

    /// Makes a repository below `state`, the daemon's folder, of what was handed over of it below `members`. Git checks each
    /// object against its name, so the commits are those that they are called.
    pub(crate) fn copied(
        &self,
        members: &Path,
        state: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Copied, PointedError> {
        let folder = state.join(self.top);
        let copied = Copied::below(&folder).map_err(failed(&folder))?;
        let git_dir = &copied.git_dir;
        let git = |args: &[&str]| -> Result<(), PointedError> {
            let git = Command::steady_git(args, PACKS).cwd(git_dir);
            runner.run(&git)?.checked()?;
            Ok(())
        };
        git(&["init", "--quiet", "--bare", "--template="])?;
        let handed = self.file(members);
        let from = self
            .opened(members)
            .and_then(|folder| folder.open_plain(&self.name()));
        let from = from.map_err(failed(&handed))?;
        let from = from.ok_or_else(|| PointedError::NoFile(handed.clone()))?;
        if from.metadata().map_err(failed(&handed))?.len() > MOST {
            return Err(PointedError::TooMuch);
        }
        let pack = git_dir.join("objects/pack/pack-pointed.pack");
        let mut to = File::create(&pack).map_err(failed(&pack))?;
        // Whoever wrote it may write on.
        let copied_bytes =
            io::copy(&mut from.take(MOST + 1), &mut to).map_err(failed(&pack))?;
        if copied_bytes > MOST {
            return Err(PointedError::TooMuch);
        }
        git(&["index-pack", &pack.to_string_lossy()])?;
        // The commits before them are not there.
        let shallow = git_dir.join("shallow");
        let commits: String = self
            .change
            .commits()
            .map(|one| format!("{one}\n"))
            .collect();
        fs::write(&shallow, commits).map_err(failed(&shallow))?;
        for commit in self.change.commits() {
            git(&["cat-file", "-e", &format!("{commit}^{{commit}}")])?;
        }
        Ok(copied)
    }

    /// Takes away what was handed over of it below `members`: its build ended.
    pub(crate) fn let_go(&self, members: &Path) -> Result<(), PointedError> {
        let gone = self
            .opened(members)
            .and_then(|folder| folder.remove(&self.name()));
        gone.if_there()
            .map(drop)
            .map_err(failed(&self.file(members)))
    }
}

/// How a change stands that a command points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pointing {
    /// Its last commit is the head of an open request of ours, whose build the daemon begins by itself.
    Soon,
    /// It was handed over, and its build goes on.
    UnderWay,
    /// It was handed over, and its build begins after these.
    Behind(Before),
    /// Nothing of it waits: it was not handed over yet, or its build ended.
    Rests,
    /// Its last commit is the head of an open request that is not known to be ours: nothing of it is built.
    Outside,
}

/// The builds that go before that of a change which a command pointed at. It shows as when that begins: `after 2 other builds`,
/// or `next` where none does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    /// Whether builds of the daemon's own go before it, or that of a push, which nobody counts.
    pub own: bool,
    /// How many other changes stand before it that a command pointed at, the one that is built now with them.
    pub others: usize,
}

impl fmt::Display for Before {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.own && self.others == 0 {
            return f.write_str("next");
        }
        f.write_str("after ")?;
        if self.own {
            f.write_str("builds of its own")?;
        }
        if self.own && self.others > 0 {
            f.write_str(" and ")?;
        }
        match self.others {
            0 => Ok(()),
            1 => f.write_str("1 other build"),
            others => write!(f, "{others} other builds"),
        }
    }
}

/// The changes that commands pointed at, in the order in which the daemon builds them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Line {
    /// Those that are not built yet, in their order.
    changes: Vec<Pointed>,
    /// Which of them is built now; none while the daemon is at its own work.
    now: Option<usize>,
    /// Whether a build of the daemon's own goes on, or is to come before the next of them.
    own: bool,
}

impl Line {
    /// `changes` stand in it now, and none of them is built yet.
    pub(crate) fn of(changes: Vec<Pointed>) -> Line {
        Line {
            changes,
            now: None,
            own: false,
        }
    }

    /// A build of the daemon's own goes before the next of them, or `goes_before` no more.
    pub(crate) fn own(&mut self, goes_before: bool) {
        self.own = goes_before;
    }

    /// Whether each of them is built.
    pub(crate) fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// The first of them that `is_free`, whose build begins.
    pub(crate) fn begin(
        &mut self,
        is_free: impl Fn(&Pointed) -> bool,
    ) -> Option<Pointed> {
        self.now = self.changes.iter().position(is_free);
        self.now.map(|now| self.changes[now].clone())
    }

    /// The build that went on made way for another. Its change keeps its place.
    pub(crate) fn stop(&mut self) {
        self.now = None;
    }

    /// The build that went on ended.
    pub(crate) fn end(&mut self) {
        if let Some(now) = self.now.take() {
            self.changes.remove(now);
        }
    }

    /// How `pointed` stands among those that were `handed` over, where a push of its repository may be `wanted` first. One that
    /// came since the line was made is built after it.
    fn stands(&self, pointed: &Pointed, handed: &[Pointed], wanted: bool) -> Pointing {
        let now = self.now.map(|now| &self.changes[now]);
        if now == Some(pointed) {
            return Pointing::UnderWay;
        }
        // The one that is built now goes before those that it passed.
        let waits = || self.changes.iter().filter(move |one| Some(*one) != now);
        let in_line = || now.into_iter().chain(waits());
        let came = handed
            .iter()
            .filter(|one| !in_line().any(|other| other == *one));
        match in_line().chain(came).position(|one| one == pointed) {
            Some(others) => Pointing::Behind(Before {
                own: now.is_none() && (self.own || wanted),
                others,
            }),
            // Its build ended meanwhile.
            None => Pointing::Rests,
        }
    }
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

impl PointAsk {
    /// How long the caller waits for the answer: past the longest that the daemon holds it back.
    pub fn deadline(&self) -> Duration {
        if self.waits { WAITS + REACHES } else { AT_ONCE }
    }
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
    /// How `pointed` stands that nobody handed over: whether the daemon builds its last commit by itself, and did not yet. One
    /// that it passed over, since the request changes no code, never comes, whichever commit it is asked from.
    fn stands(&self, pointed: &Pointed) -> Result<Pointing, PointedError> {
        let open = self.reviewed.under_review(&pointed.repo);
        let at_head = open.iter().flatten().filter(|one| one.head == pointed.head);
        let mut whose = at_head.map(|one| one.ours).peekable();
        if whose.peek().is_none() {
            return Ok(Pointing::Rests);
        }
        if !whose.any(|is_ours| is_ours) {
            return Ok(Pointing::Outside);
        }
        let shelf = Shelf::of(&self.state, &pointed.repo);
        let (note, conditions) = (shelf.note(&pointed.head)?, shelf.conditions()?);
        Ok(
            match note.is_none_or(|note| note.is_due(Timestamp::now(), conditions)) {
                true => Pointing::Soon,
                false => Pointing::Rests,
            },
        )
    }
}

impl Serves for PointServed {
    type Route = PointRoute;
    type Error = PointedError;

    fn serve(&self, ask: PointAsk) -> Result<Pointing, PointedError> {
        let PointAsk { pointed, waits } = ask;
        if !pointed.waits(&self.members) {
            return self.stands(&pointed);
        }
        self.news.point();
        // Each that waits holds a thread of the daemon: one too many is told at once how it stands.
        let place = || HeldAsk::of(&self.waiting, MOST_WAIT).ok();
        let held = waits.then(place).flatten();
        let longest = if held.is_some() {
            WAITS
        } else {
            Duration::ZERO
        };
        let ended = self
            .news
            .ends_within(longest, || pointed.waits(&self.members));
        if ended {
            return Ok(Pointing::Rests);
        }
        // Read before the files: one whose build ended by then has left both.
        let line = self.news.line();
        let handed = Pointed::all(&self.members, Timestamp::now());
        let wanted = self.news.is_wanted(&pointed.repo);
        Ok(line.stands(&pointed, &handed, wanted))
    }
}
