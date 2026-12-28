//! The clones that build folders and packages stand in: whose they are, and what git keeps of them.

use std::{
    cell::{
        OnceCell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io::{
        self,
        Read as _,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
    rc::Rc,
    str,
    time::Duration,
};

use co_core::{
    CommandRunner,
    GitDir,
    IfThere as _,
    Repo,
    RunError,
    Sha,
};
use co_run::{
    LentError,
    LentRepo,
};
use co_sys::PlainFile as _;

use crate::look::PACKAGES;

/// How long git has for each question.
const DEADLINE: Duration = Duration::from_secs(60);

/// The files by which a package manager installs the same packages again.
const LOCKFILES: [&str; 4] = [
    "pnpm-lock.yaml",
    "package-lock.json",
    "yarn.lock",
    "bun.lock",
];

/// Why a clone did not answer.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CloneError {
    /// Its files did not read.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Git did not answer.
    #[error("git: {0}")]
    Git(#[from] RunError),
    /// Nothing borrows its objects.
    #[error(transparent)]
    Lent(#[from] LentError),
}

/// The clones of one look, each read once.
pub(crate) struct Clones<'a> {
    runner: &'a dyn CommandRunner,
    /// The empty repository in which git reads them all, once one is asked for.
    empty: OnceCell<LentRepo<'a>>,
    kept: RefCell<BTreeMap<PathBuf, Rc<Kept<'a>>>>,
}

/// What git holds of a clone.
pub(crate) struct Kept<'a> {
    top: PathBuf,
    /// The clone's commit; none before its first.
    head: Option<Sha>,
    lent: LentRepo<'a>,
    /// The blob of each lockfile in its index, by path; none in a merge conflict.
    staged: BTreeMap<PathBuf, Option<String>>,
    /// The folders whose packages the lockfiles install again.
    again: OnceCell<BTreeSet<PathBuf>>,
}

impl<'a> Clones<'a> {
    pub(crate) fn of(runner: &'a dyn CommandRunner) -> Clones<'a> {
        Clones {
            runner,
            empty: OnceCell::new(),
            kept: RefCell::default(),
        }
    }

    /// The repository that the `origin` of the clone at `top` names; none for a folder that is the top of no clone.
    pub(crate) fn origin(top: &Path) -> Option<Repo> {
        let git = GitDir::of(top)?;
        (git.checkout() == top).then(|| git.github_origin())?
    }

    /// What git holds of the clone whose top folder is `top`, by its path without links.
    pub(crate) fn kept(&self, top: &Path) -> Result<Rc<Kept<'a>>, CloneError> {
        if let Some(kept) = self.kept.borrow().get(top) {
            return Ok(Rc::clone(kept));
        }
        let empty = match self.empty.get() {
            Some(empty) => empty,
            None => {
                let empty = LentRepo::empty(self.runner, DEADLINE)?;
                self.empty.get_or_init(|| empty)
            }
        };
        let kept = Rc::new(Kept::of(empty, top)?);
        self.kept
            .borrow_mut()
            .insert(top.to_owned(), Rc::clone(&kept));
        Ok(kept)
    }
}

impl<'a> Kept<'a> {
    fn of(empty: &LentRepo<'a>, top: &Path) -> Result<Kept<'a>, CloneError> {
        let (lent, head) = empty.borrows_of(top)?;
        let mut kept = Kept {
            top: top.to_owned(),
            head,
            lent,
            staged: BTreeMap::new(),
            again: OnceCell::new(),
        };
        let globs = LOCKFILES.map(|name| format!(":(glob)**/{name}"));
        let mut asked = vec!["ls-files", "-z", "--stage", "--"];
        asked.extend(globs.iter().map(String::as_str));
        // `<mode> <blob> <stage>`, a tab and the path.
        for (words, path) in Kept::entries(&kept.printed(&asked, "")?) {
            if path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
            {
                let blob = match &words[..] {
                    [_, blob, stage] if stage == "0" => Some(blob.clone()),
                    _ => None,
                };
                kept.staged.insert(path, blob);
            }
        }
        Ok(kept)
    }

    /// The entries git `printed` with `-z`, each as its words and its path.
    fn entries(printed: &[u8]) -> Vec<(Vec<String>, PathBuf)> {
        let printed = String::from_utf8_lossy(printed);
        let entries = printed
            .split_terminator('\0')
            .filter_map(|entry| entry.split_once('\t'));
        entries
            .map(|(words, path)| {
                (words.split(' ').map(str::to_owned).collect(), path.into())
            })
            .collect()
    }

    /// Whether git tracks something in `folder`.
    pub(crate) fn tracks(&self, folder: &Path) -> Result<bool, CloneError> {
        let within = folder.strip_prefix(&self.top).unwrap_or(folder);
        let folder = format!(":(literal){}", within.display());
        Ok(!self
            .printed(&["ls-files", "-z", "--", &folder], "")?
            .is_empty())
    }

    /// The folders in which git tracks a lockfile, from its top on.
    pub(crate) fn installs(&self) -> BTreeSet<&Path> {
        self.staged
            .keys()
            .filter_map(|lockfile| lockfile.parent())
            .collect()
    }

    /// Whether git tracks a lockfile in `folder`, and each one stands there as committed.
    pub(crate) fn installs_again(&self, folder: &Path) -> Result<bool, CloneError> {
        let again = match self.again.get() {
            Some(again) => again,
            None => {
                let again = self.unchanged()?;
                self.again.get_or_init(|| again)
            }
        };
        let within = folder.strip_prefix(&self.top);
        Ok(within.is_ok_and(|within| again.contains(within)))
    }

    /// The folders that hold packages and whose lockfiles all stand there as committed.
    fn unchanged(&self) -> Result<BTreeSet<PathBuf>, CloneError> {
        let mut folders = self.installs();
        folders.retain(|folder| self.top.join(folder).join(PACKAGES).exists());
        let Some(head) = self.head.as_ref().filter(|_| !folders.is_empty()) else {
            return Ok(BTreeSet::new());
        };
        let lockfiles = |folder: &Path| LOCKFILES.map(|name| folder.join(name));
        let paths: Vec<String> = folders
            .iter()
            .flat_map(|folder| lockfiles(folder))
            .map(|path| path.display().to_string())
            .collect();
        let mut asked = vec!["ls-tree", "-z", "--full-tree", head.as_str(), "--"];
        asked.extend(paths.iter().map(String::as_str));
        // `<mode> blob <blob>`, a tab and the path.
        let committed: BTreeMap<PathBuf, String> =
            Kept::entries(&self.printed(&asked, "")?)
                .into_iter()
                .filter_map(|(mut words, path)| Some((path, words.pop()?)))
                .collect();
        let held = self.blobs(committed.values().cloned().collect())?;
        let mut again = BTreeSet::new();
        for folder in folders {
            let mut stands = lockfiles(folder).into_iter().map(|path| {
                let committed = committed.get(&path);
                let staged = self.staged.get(&path).map(Option::as_ref);
                Ok(match (staged, committed) {
                    (Some(Some(staged)), Some(committed)) if staged == committed => self
                        .bytes(&path)
                        .is_some_and(|bytes| held.get(committed) == Some(&bytes)),
                    (None, None) => fs::symlink_metadata(self.top.join(&path))
                        .if_there()?
                        .is_none(),
                    _ => false,
                })
            });
            if stands.try_fold(true, |all, stands: io::Result<bool>| {
                Ok::<_, io::Error>(all && stands?)
            })? {
                again.insert(folder.to_owned());
            }
        }
        Ok(again)
    }

    /// The bytes of the file `path`; none for one that is gone, a link or not to be read.
    fn bytes(&self, path: &Path) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut file = self.top.join(path).open_plain().ok()??;
        file.read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    /// The bytes of each of `blobs`, by its id.
    fn blobs(
        &self,
        blobs: BTreeSet<String>,
    ) -> Result<BTreeMap<String, Vec<u8>>, CloneError> {
        let input: String = blobs.iter().map(|blob| format!("{blob}\n")).collect();
        let printed = self.printed(&["cat-file", "--batch"], &input)?;
        let mut held = BTreeMap::new();
        let mut rest = &printed[..];
        // `<blob> blob <size>`, a line's end, the bytes and one more line's end; `<blob> missing` for one it lacks.
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let (told, after) = (
                str::from_utf8(&rest[..end]).unwrap_or_default(),
                &rest[end + 1..],
            );
            let mut words = told.split(' ');
            let blob = words.next().unwrap_or_default().to_owned();
            let size = words.nth(1).and_then(|size| size.parse::<usize>().ok());
            rest = match size
                .and_then(|size| Some((after.get(..size)?, after.get(size + 1..)?)))
            {
                Some((bytes, next)) => {
                    held.insert(blob, bytes.to_vec());
                    next
                }
                None => after,
            };
        }
        Ok(held)
    }

    fn printed(&self, words: &[&str], input: &str) -> Result<Vec<u8>, CloneError> {
        Ok(self.lent.fed(words, input)?.checked()?.stdout)
    }
}
