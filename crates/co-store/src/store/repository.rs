//! Where the store's repository lies: in the git folder that the main checkout shares with its work trees, or in the
//! store's own folder, where no branch of the checkout meets it. A move fetches the commits before it takes the store
//! lock, and under it those that landed meanwhile; then the two `.git` change places in one step. A move that was cut is
//! begun or finished by the next one: before that step the old repository serves, after it the new one, each with every
//! commit.

use std::{
    fs::{
        self,
        File,
    },
    io::{
        self,
        ErrorKind,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    GitDir,
    IfThere as _,
    RunError,
};
use co_sys::FileLock;
use rustix::fs::{
    CWD,
    RenameFlags,
    renameat_with,
};

use super::{
    BRANCH,
    HEADS,
    MARK,
    ReadStore,
    SEEN,
    Store,
    StoreError,
    git::DEADLINE,
    guard::HOOK,
    journal::JOURNAL,
    turn::{
        LOCK,
        Turn,
    },
    writing::{
        START,
        Writing,
    },
};
use crate::{
    hooks::Hook,
    publish::{
        GRAPH,
        PUBLISHING,
        PUSHES,
        UNPUBLISHED,
    },
};

/// The ref of the checkout that says that the store has a repository of its own. It keeps the commits up to the move.
pub(crate) const MOVED: &str = "refs/co/tasks-moved";
/// The refs that belong to the store: its branch, co's mark and origin's branch as last seen.
const REFS: [&str; 3] = [HEADS, MARK, SEEN];
/// The folder in the checkout's git folder where the repository stands that does not serve.
const ASIDE: &str = "co-tasks";
/// How old a lock on the note is when a program that died left it: git keeps one for the time of a write.
const LEFT_OVER: Duration = Duration::from_secs(300);
/// What keeps the checkout's fetches from the store's branch.
const PASSED_OVER: &str = "^refs/heads/tasks";
/// The setting with what a fetch brings.
const FETCH: &str = "remote.origin.fetch";
/// The setting with origin's address.
const ADDRESS: &str = "remote.origin.url";
/// How long the first fetch may take, which brings every commit. The one under the store lock has [`DEADLINE`], since every
/// write waits for it.
const WHOLE: Duration = Duration::from_secs(1800);

/// Where a move left the store, and how long its steps took; none took any where the store lay there already.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    /// The branch's commit.
    pub commit: String,
    /// The first fetch, before the store lock.
    pub fetched: Duration,
    /// The file by which a log of one path skips commits, made before the store lock.
    pub indexed: Duration,
    /// How long the store lock was held.
    pub locked: Duration,
}

impl Store {
    /// The folder in the main checkout `main` where a move prepares the store's own repository. Its git reads the settings
    /// that stand there.
    pub fn aside_folder(main: &Path) -> PathBuf {
        main.join(".git").join(ASIDE)
    }

    /// Gives the store a repository of its own, `.git` in its folder, and takes its branch out of the main checkout's.
    /// Answers the branch's commit.
    pub fn own_repository(&self) -> Result<Moved, StoreError> {
        let shared = self.movable()?;
        let mut moved = Moved::default();
        if self.is_linked()? {
            self.published()?;
            self.fetch_own(&shared, &mut moved)?;
            moved.locked = self.standing_still(|| self.change_to_own(&shared))?;
        } else if !self.moved()? && self.is_companys()? {
            self.note_again()?;
        }
        // A store that never moved left nothing there: a branch of the same name is another's.
        if self.moved()? {
            self.leave_checkout(&shared)?;
            self.note_apart()?;
        }
        moved.commit = self.tip()?;
        Ok(moved)
    }

    /// Takes the store back into the main checkout's repository, a work tree of its branch, with all it wrote since.
    /// Its own repository stays aside in the checkout's git folder. Answers the branch's commit.
    pub fn shared_repository(&self) -> Result<Moved, StoreError> {
        let shared = self.movable()?;
        let mut moved = Moved::default();
        if !self.is_linked()? {
            if !self.moved()? {
                return Err(StoreError::NeverShared {
                    root: self.root.clone(),
                    checkout: self.checkout(),
                });
            }
            self.drop_unused(&shared)?;
            let since = Instant::now();
            self.fetch_shared(&shared)?;
            moved.fetched = since.elapsed();
            moved.locked = self.standing_still(|| self.change_to_shared(&shared))?;
        }
        self.come_back()?;
        moved.commit = self.tip()?;
        Ok(moved)
    }

    /// Refuses while pushes fail: after the move the commits that origin lacks lie in the store's folder alone. What a push
    /// brings within [`UNPUBLISHED`] stops nothing, nor does a store that was never published.
    fn published(&self) -> Result<(), StoreError> {
        if !self.has(SEEN)? {
            return Ok(());
        }
        match self.unpublished()? {
            Some(waiting) if waiting.age(self.now()) > UNPUBLISHED => {
                Err(StoreError::Late(waiting))
            }
            _ => Ok(()),
        }
    }

    /// The checkout's git folder, where this store is one that moves: on its branch, there, and written from here.
    fn movable(&self) -> Result<PathBuf, StoreError> {
        if !self.git {
            return Err(StoreError::NoBranch {
                root: self.root.clone(),
            });
        }
        self.may_write()?;
        if !self.present()? {
            return Err(self.gone());
        }
        self.own_tree()?;
        // The repository around a folder that is no checkout itself is somebody else's.
        let checkout = self.checkout();
        match checkout.join(".git").try_exists() {
            Ok(true) => Ok(GitDir::shared(&checkout, &*self.process)?),
            _ => Err(StoreError::NeverShared {
                root: self.root.clone(),
                checkout,
            }),
        }
    }

    /// Whether the store is a work tree of the checkout's repository.
    fn is_linked(&self) -> Result<bool, StoreError> {
        let info = fs::symlink_metadata(self.root.join(".git"))
            .map_err(|e| self.io(".git", e))?;
        Ok(!info.is_dir())
    }

    /// `change` while nothing else writes or publishes the store, which stands as its last commit. The publisher takes
    /// the store lock under its own, so its lock comes first here too. Answers how long the store lock was held.
    fn standing_still(
        &self,
        change: impl FnOnce() -> Result<(), StoreError>,
    ) -> Result<Duration, StoreError> {
        let path = self.git_folder()?.join(PUBLISHING);
        let publishing = match FileLock::try_open(&path) {
            Ok(None) => {
                tracing::warn!("co-store: the move waits until the publisher ends");
                FileLock::open(&path)
            }
            Ok(Some(taken)) => Ok(taken),
            Err(error) => Err(error),
        }
        .map_err(|source| StoreError::Io { path, source })?;
        let writing = Writing::enter(self)?;
        let path = self.root.join(LOCK);
        let (lock, _, turn) =
            Turn::take(&path).map_err(|source| StoreError::Io { path, source })?;
        let since = Instant::now();
        writing.hold(lock, turn);
        self.settle()?;
        let index = self.index_lock()?;
        change()?;
        drop(index);
        writing.release();
        drop(publishing);
        Ok(since.elapsed())
    }

    /// Fetches the store's commits into the repository aside, with the files by which a log of one path skips commits.
    fn fetch_own(&self, shared: &Path, moved: &mut Moved) -> Result<(), StoreError> {
        let since = Instant::now();
        let aside = Aside::in_folder(shared);
        fs::create_dir_all(&aside.tree).map_err(|e| aside.io(e))?;
        let git = self.git_in(&aside.tree).within(WHOLE);
        git.run(&["init", "-q", "-b", BRANCH], None)?;
        if let Some(address) = self.address(&self.checkout())? {
            git.run(&["config", ADDRESS, &address], None)?;
            let fetched = format!("+{HEADS}:{SEEN}");
            git.run(&["config", "--replace-all", FETCH, &fetched], None)?;
        }
        self.bring(shared, &aside.tree, WHOLE)?;
        moved.fetched = since.elapsed();
        let since = Instant::now();
        git.run(GRAPH, None)?;
        moved.indexed = since.elapsed();
        Ok(())
    }

    /// Puts the repository aside in the place of the link to the checkout's.
    fn change_to_own(&self, shared: &Path) -> Result<(), StoreError> {
        let aside = Aside::in_folder(shared);
        self.bring(shared, &aside.tree, DEADLINE)?;
        self.same(shared, &aside.tree)?;
        self.carry(&aside.git())?;
        let hooks = shared.join("hooks");
        self.carry_file(&hooks, &aside.git().join("hooks"), "pre-push")?;
        let main = self.checkout();
        self.git_in(&main)
            .run(&["update-ref", MOVED, HEADS], None)?;
        aside.change_with(&self.root)
    }

    /// Lays the checkout's note of a move anew where somebody took it out. Refused beside a branch of the store's name in
    /// the checkout: then either of the two may be the record.
    fn note_again(&self) -> Result<(), StoreError> {
        if self.has(HEADS)? {
            return Err(self.unnoted());
        }
        let own = self.root.join(".git").display().to_string();
        let brought = format!("+{HEADS}:{MOVED}");
        let main = self.checkout();
        self.git_in(&main).within(WHOLE).run(
            &[
                "fetch",
                "-q",
                "--no-tags",
                "--no-write-fetch-head",
                "--refmap=",
                &own,
                &brought,
            ],
            None,
        )?;
        Ok(())
    }

    /// Takes what is left of the store out of the checkout's repository: its entry among the work trees, its refs, its
    /// hook and its lock.
    fn leave_checkout(&self, shared: &Path) -> Result<(), StoreError> {
        self.drop_unused(shared)?;
        let main = self.checkout();
        let git = self.git_in(&main);
        let left = self.refs_in(&main)?;
        if !left.is_empty() {
            // Each only as it was read: the commits stay below `MOVED`, or the store has them.
            let text: String = left
                .iter()
                .map(|(name, commit)| format!("delete {name} {commit}\n"))
                .collect();
            git.bytes(&["update-ref", "--stdin"], text.into_bytes())?;
        }
        if !self.passes_over()? && self.address(&main)?.is_some() {
            git.run(&["config", "--add", FETCH, PASSED_OVER], None)?;
        }
        match self.hooks_of(&main) {
            Ok(hooks) => {
                let path = hooks.path(HOOK);
                let laid = Hook::read(&path);
                let ours =
                    laid.map(|hook| hook.is_some_and(|hook| ReadStore::is_guard(&hook)));
                if ours.map_err(|e| StoreError::io_at(&path, e))? {
                    fs::remove_file(&path)
                        .if_there()
                        .map_err(|e| StoreError::io_at(&path, e))?;
                }
            }
            Err(error) => {
                tracing::warn!(%error, "co-store: the checkout's guard of the store's branch stays");
            }
        }
        let start = shared.join(START);
        fs::remove_file(&start)
            .if_there()
            .map_err(|e| StoreError::io_at(&start, e))?;
        Ok(())
    }

    /// Fetches the store's commits into the checkout's repository.
    fn fetch_shared(&self, shared: &Path) -> Result<(), StoreError> {
        self.bring(&self.root.join(".git"), &self.checkout(), WHOLE)?;
        // An entry of a work tree is made at a path that stands nowhere yet.
        let aside = Aside::in_folder(shared);
        let tree = aside.tree.display().to_string();
        self.git_in(&self.checkout()).run(
            &[
                "worktree",
                "add",
                "-q",
                "--force",
                "--no-checkout",
                &tree,
                BRANCH,
            ],
            None,
        )?;
        Ok(())
    }

    /// Puts the link to the checkout's repository in the place of the store's own.
    fn change_to_shared(&self, shared: &Path) -> Result<(), StoreError> {
        let aside = Aside::in_folder(shared);
        let (own, main) = (self.root.join(".git"), self.checkout());
        self.bring(&own, &main, DEADLINE)?;
        self.same(&own, &main)?;
        let entry = aside.entry(shared)?.ok_or_else(|| {
            aside.io(io::Error::new(
                ErrorKind::NotFound,
                "git made no entry of a work tree",
            ))
        })?;
        self.carry(&entry)?;
        let link = fs::canonicalize(&self.root)
            .map_err(|e| self.io("", e))?
            .join(".git");
        let named = entry.join("gitdir");
        fs::write(&named, format!("{}\n", link.display()))
            .map_err(|e| StoreError::io_at(&named, e))?;
        aside.change_with(&self.root)
    }

    /// Takes the note of the move out of the checkout, whose fetches bring the store's branch again.
    fn come_back(&self) -> Result<(), StoreError> {
        let main = self.checkout();
        let git = self.git_in(&main);
        if self.passes_over()? {
            git.run(
                &["config", "--unset-all", "--fixed-value", FETCH, PASSED_OVER],
                None,
            )?;
        }
        git.run(&["update-ref", "-d", MOVED], None)?;
        Ok(())
    }

    /// Removes the entry of a work tree that serves no store: the one a move left, or one made for a move back that was
    /// cut. A repository that stands aside stays.
    fn drop_unused(&self, shared: &Path) -> Result<(), StoreError> {
        let aside = Aside::in_folder(shared);
        if let Some(entry) = aside.entry(shared)? {
            fs::remove_dir_all(&entry)
                .if_there()
                .map_err(|e| StoreError::io_at(&entry, e))?;
        }
        if !aside.git().is_dir() {
            fs::remove_dir_all(&aside.tree)
                .if_there()
                .map_err(|e| aside.io(e))?;
        }
        Ok(())
    }

    /// Fetches the store's refs from the git folder `from` into the repository of the folder `to`, for `deadline` at most.
    fn bring(
        &self,
        from: &Path,
        to: &Path,
        deadline: Duration,
    ) -> Result<(), StoreError> {
        let there = self.refs_in(from)?;
        let source = from.display().to_string();
        let mut args = vec![
            "fetch",
            "-q",
            "--no-tags",
            "--update-head-ok",
            "--no-write-fetch-head",
            "--refmap=",
            &source,
        ];
        let refs: Vec<String> = there
            .iter()
            .map(|(name, _)| format!("+{name}:{name}"))
            .collect();
        args.extend(refs.iter().map(String::as_str));
        self.git_in(to)
            .within(deadline)
            .holding(self.held()?)
            .run(&args, None)?;
        Ok(())
    }

    /// Refuses to go on where the repository of the folder `to` has a ref of the store's otherwise than `from` does.
    fn same(&self, from: &Path, to: &Path) -> Result<(), StoreError> {
        let here = self.refs_in(to)?;
        let missing = self
            .refs_in(from)?
            .into_iter()
            .find(|there| !here.contains(there));
        match missing {
            None => Ok(()),
            Some((name, commit)) => Err(StoreError::NotBrought {
                name,
                commit,
                to: to.to_path_buf(),
            }),
        }
    }

    /// The store's refs in the repository at `folder`, each with its commit.
    fn refs_in(&self, folder: &Path) -> Result<Vec<(String, String)>, StoreError> {
        let mut args = vec!["for-each-ref", "--format=%(refname) %(objectname)"];
        args.extend(REFS);
        let listed = self.git_in(folder).run(&args, None)?;
        let refs = listed.lines().filter_map(|line| line.split_once(' '));
        Ok(refs
            .map(|(name, commit)| (name.to_owned(), commit.to_owned()))
            .collect())
    }

    /// Copies what the store keeps beside its commits into the git folder `to`: the index, the journal, and when the
    /// last push was.
    fn carry(&self, to: &Path) -> Result<(), StoreError> {
        let from = self.git_folder()?;
        for name in ["index", JOURNAL, PUSHES] {
            self.carry_file(&from, to, name)?;
        }
        Ok(())
    }

    /// Copies the file `name`, where it stands in `from`, into the folder `to`.
    fn carry_file(&self, from: &Path, to: &Path, name: &str) -> Result<(), StoreError> {
        let to = to.join(name);
        let folder = to.parent().unwrap_or(&to);
        fs::create_dir_all(folder).map_err(|e| StoreError::io_at(folder, e))?;
        fs::copy(from.join(name), &to)
            .if_there()
            .map_err(|e| StoreError::io_at(&to, e))?;
        Ok(())
    }

    /// Origin's address in the repository at `folder`; none without one.
    fn address(&self, folder: &Path) -> Result<Option<String>, RunError> {
        let set = self.git_in(folder).ask(&["config", "--get", ADDRESS])?;
        let address = || String::from_utf8_lossy(&set.stdout).trim().to_owned();
        Ok(set.succeeded().then(address))
    }

    /// Whether the repository in the store's folder is the checkout's: both have one origin. Where neither has any, the
    /// checkout's git still holds the store's first commit from before the move. A copy names no origin, so a checkout with
    /// one is somebody else's.
    fn is_companys(&self) -> Result<bool, StoreError> {
        let own = self.address(&self.root)?;
        if own != self.address(&self.checkout())? {
            return Ok(false);
        }
        if own.is_some() {
            return Ok(true);
        }
        let first = ["rev-list", "--max-parents=0", HEADS];
        let first = self.git_in(&self.root).run(&first, None)?;
        match first.lines().next() {
            Some(commit) => self.has(&format!("{commit}^{{commit}}")),
            None => Ok(false),
        }
    }

    /// Whether the checkout's fetches leave the store's branch out.
    fn passes_over(&self) -> Result<bool, RunError> {
        let main = self.checkout();
        let set = self.git_in(&main).ask(&["config", "--get-all", FETCH])?;
        let set = String::from_utf8_lossy(&set.stdout);
        Ok(set.lines().any(|line| line == PASSED_OVER))
    }
}

impl ReadStore {
    /// Whether the store had a repository of its own, by the checkout's note of it.
    pub(crate) fn moved(&self) -> Result<bool, StoreError> {
        self.has(MOVED)
    }

    /// Lays the checkout's note of a move as a file of its own again where git packed it among the other refs, whose one
    /// file every deletion of a branch writes anew. git reads a ref's own file first. It goes by git's own lock on the ref,
    /// so a move back that takes the note out meanwhile is not undone; where another holds that, the next call lays it.
    pub fn note_apart(&self) -> Result<(), StoreError> {
        if !self.root.join(".git").is_dir() {
            return Ok(());
        }
        let checkout = self.checkout();
        let note = GitDir::shared(&checkout, &*self.process)?.join(MOVED);
        if note.is_file() {
            return Ok(());
        }
        let refs = note.parent().unwrap_or(&checkout);
        fs::create_dir_all(refs).map_err(|e| StoreError::io_at(refs, e))?;
        let lock = note.with_extension("lock");
        let mut held = match File::create_new(&lock) {
            Ok(held) => held,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                let laid = fs::metadata(&lock).and_then(|lock| lock.modified()).ok();
                let age = laid.and_then(|laid| laid.elapsed().ok());
                if age.is_some_and(|age| age > LEFT_OVER) {
                    tracing::warn!(lock = %lock.display(), "co_store::store::ReadStore::note_apart: a lock left over keeps the note of the store's move from its file");
                }
                return Ok(());
            }
            Err(error) => return Err(StoreError::io_at(&lock, error)),
        };
        let laid = match GitDir::of(&checkout).and_then(|git| git.commit(MOVED)) {
            Some(commit) => writeln!(held, "{commit}")
                .and_then(|()| held.sync_all())
                .and_then(|()| fs::rename(&lock, &note)),
            None => fs::remove_file(&lock),
        };
        laid.map_err(|error| {
            // The error that is told is the one above it.
            fs::remove_file(&lock).ok();
            StoreError::io_at(&note, error)
        })
    }

    /// The folder whose git holds what the store committed. The checkout's note of a move says it, never the store's
    /// folder alone: the two at odds read nothing. The note is read from git's files, since each decision asks.
    pub(crate) fn record_folder(&self) -> Result<PathBuf, StoreError> {
        let checkout = self.checkout();
        if !self.root.join(".git").is_dir() {
            return Ok(checkout);
        }
        let moved = || GitDir::of(&checkout)?.commit(MOVED);
        match moved().is_some() {
            true => Ok(self.root.clone()),
            false => Err(self.unnoted()),
        }
    }

    /// The error of a store whose folder holds a repository that the checkout has no note of.
    fn unnoted(&self) -> StoreError {
        StoreError::Unnoted {
            root: self.root.clone(),
            note: MOVED,
        }
    }
}

/// The place in the checkout's git folder where the `.git` stands that does not serve: a repository, or the link of a work
/// tree.
struct Aside {
    /// The folder that holds it, named as the store's so that git names its entry the same.
    tree: PathBuf,
}

impl Aside {
    fn in_folder(shared: &Path) -> Aside {
        Aside {
            tree: shared.join(ASIDE).join(".tasks"),
        }
    }

    fn git(&self) -> PathBuf {
        self.tree.join(".git")
    }

    /// The entry that the link here names, one of the work trees of `shared`; none where a repository or nothing stands
    /// here.
    fn entry(&self, shared: &Path) -> Result<Option<PathBuf>, StoreError> {
        let link = self.git();
        if link.is_dir() {
            return Ok(None);
        }
        let named = fs::read_to_string(&link)
            .if_there()
            .map_err(|e| StoreError::io_at(&link, e))?;
        let entry = named
            .as_deref()
            .and_then(|named| named.trim().strip_prefix("gitdir:"))
            .map(|named| PathBuf::from(named.trim()));
        let shared = fs::canonicalize(shared.join("worktrees")).ok();
        // Nothing else than an entry is ever taken for one.
        Ok(entry.filter(|entry| {
            let within = entry
                .parent()
                .and_then(|folder| fs::canonicalize(folder).ok());
            within.is_some() && within == shared
        }))
    }

    /// Changes places with the `.git` of the folder `root`, in one step.
    fn change_with(&self, root: &Path) -> Result<(), StoreError> {
        renameat_with(
            CWD,
            self.git(),
            CWD,
            root.join(".git"),
            RenameFlags::EXCHANGE,
        )
        .map_err(|e| StoreError::io_at(root, e.into()))
    }

    fn io(&self, source: io::Error) -> StoreError {
        StoreError::io_at(&self.tree, source)
    }
}
