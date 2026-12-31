//! The text of a commit's files, as git holds it.

use co_core::{
    Command,
    CommandRunner,
    Env,
    NotASha,
    RunError,
    Sha,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::{
        Component,
        Path,
    },
    time::Duration,
};

/// The attribute by which a repository says that a program writes a file; GitHub folds such a file in a request.
const GENERATED: &str = "linguist-generated";

/// How long git may take to read them.
const GIT: Duration = Duration::from_secs(60);

/// The most bytes of text that one reader holds of a commit. Git gives a file once for each path that names it, so a small
/// commit may name a lot.
pub const MOST_TEXT: u64 = 64 << 20;

/// The most bytes that the paths of a commit may take, or what else git lists of it.
pub(crate) const MOST_PATHS: u64 = 16 << 20;

/// The most bytes that the files of a commit may take on the disk. A tree that stands in many places of a commit is held
/// once by git and written for each.
pub(crate) const MOST_LAID: u64 = 2 << 30;

/// The most bytes that the ids of a commit's files may take: more of them than files of one block each in [`MOST_LAID`].
const MOST_IDS: u64 = 32 << 20;

/// The least that a file takes on the disk.
const BLOCK: u64 = 4096;

/// The text of each file of a commit, by its path.
pub(crate) type Texts = BTreeMap<String, String>;

/// The files of a commit in a clone.
pub struct Files<'c> {
    /// The clone, or its git folder.
    pub clone: &'c Path,
    /// The commit.
    pub commit: &'c Sha,
    /// What starts git.
    pub runner: &'c dyn CommandRunner,
}

/// The id of what each file of a commit holds, by its path.
#[derive(Debug)]
pub(crate) struct Ids(pub(crate) BTreeMap<String, String>);

/// What stands at each path of a commit.
#[derive(Debug)]
pub(crate) struct Tree {
    /// Its files, without the links.
    files: BTreeSet<String>,
    /// The folders of its submodules.
    submodules: BTreeSet<String>,
}

impl Tree {
    /// Whether `path` is one of its files and no link.
    pub(crate) fn has(&self, path: &str) -> bool {
        self.files.contains(path)
    }

    /// The paths of those.
    pub(crate) fn paths(&self) -> Vec<String> {
        self.files.iter().cloned().collect()
    }

    /// Whether `path` leads into one of its submodules and stays there.
    pub(crate) fn is_below_submodule(&self, path: &str) -> bool {
        Tree::is_inside(path)
            && path
                .match_indices('/')
                .any(|(end, _)| self.submodules.contains(path.split_at(end).0))
    }

    /// Whether `path` stays in the folder that it starts from.
    pub(crate) fn is_inside(path: &str) -> bool {
        let mut parts = Path::new(path).components();
        parts.all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    }
}

impl Ids {
    /// Those of the file or the folder `path`, all for an empty one; none where nothing stands there.
    pub(crate) fn below<'i>(
        &'i self,
        path: &str,
    ) -> impl Iterator<Item = (&'i String, &'i String)> {
        let from = self.0.range(path.to_owned()..);
        let all = from.take_while({
            let path = path.to_owned();
            move |(file, _)| file.starts_with(&path)
        });
        let path = path.to_owned();
        all.filter(move |(file, _)| {
            let below = file.strip_prefix(&path).unwrap_or_default();
            path.is_empty() || below.is_empty() || below.starts_with('/')
        })
    }

    /// Where `path` leads from the folder `from`; none outside of the repository.
    pub(crate) fn led(from: &str, path: &str) -> Option<String> {
        let mut led: Vec<&str> =
            from.split('/').filter(|part| !part.is_empty()).collect();
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    led.pop()?;
                }
                part => led.push(part),
            }
        }
        Some(led.join("/"))
    }
}

impl Files<'_> {
    /// What git lists of each as `form` says, a zero byte behind each, in no more than `most` bytes.
    pub(crate) fn listed(&self, form: &str, most: u64) -> Result<Vec<u8>, RunError> {
        let commit = self.commit.to_string();
        let command = Command::git(["ls-tree", "-r", "-z", form, &commit], GIT)
            .cwd(self.clone)
            .env(Env::current().real().for_repo())
            .at_most("the paths of the commit", most);
        Ok(self.runner.run(&command)?.checked()?.stdout)
    }

    /// The id of their tree, which is the same wherever the same files stand.
    pub fn root(&self) -> Result<Sha, RunError> {
        let tree = format!("{}^{{tree}}", self.commit);
        let command = Command::git(["rev-parse", "--verify", &tree], GIT)
            .cwd(self.clone)
            .env(Env::current().real().for_repo());
        let done = self.runner.run(&command)?.checked()?;
        let id = String::from_utf8_lossy(&done.stdout);
        id.trim()
            .parse()
            .map_err(|error: NotASha| RunError::Failed {
                program: "git rev-parse".to_owned(),
                code: Some(0),
                stderr: error.to_string(),
            })
    }

    /// Whether a submodule stands among them.
    pub fn has_submodule(&self) -> Result<bool, RunError> {
        Ok(!self.tree()?.submodules.is_empty())
    }

    /// What stands at each path of the commit.
    pub(crate) fn tree(&self) -> Result<Tree, RunError> {
        let listed = self.listed("--format=%(objectmode) %(path)", MOST_PATHS)?;
        let listed = String::from_utf8_lossy(&listed);
        let mut tree = Tree {
            files: BTreeSet::new(),
            submodules: BTreeSet::new(),
        };
        for line in listed.split_terminator('\0') {
            match line.split_once(' ') {
                Some(("100644" | "100755", path)) => {
                    tree.files.insert(path.to_owned());
                }
                Some(("160000", path)) => {
                    tree.submodules.insert(path.to_owned());
                }
                _ => {}
            }
        }
        Ok(tree)
    }

    /// Refuses them where they take more on the disk, with those `beside` them, than a build may lay there.
    pub(crate) fn fit_the_disk(&self, beside: &[Files<'_>]) -> Result<(), RunError> {
        let mut laid = self.on_the_disk()?;
        for files in beside {
            laid = laid.saturating_add(files.on_the_disk()?);
        }
        match laid > MOST_LAID {
            true => Err(RunError::TooMuch {
                what: "the files of the commit",
                most: MOST_LAID,
            }),
            false => Ok(()),
        }
    }

    /// How many bytes of the disk they take. Git looks up the size of a file that stands at many paths once.
    fn on_the_disk(&self) -> Result<u64, RunError> {
        let listed = self.listed("--format=%(objectname)", MOST_IDS)?;
        let listed = String::from_utf8_lossy(&listed);
        let mut places: BTreeMap<&str, u64> = BTreeMap::new();
        for id in listed.split_terminator('\0') {
            *places.entry(id).or_default() += 1;
        }
        let asks = places.keys().map(|id| format!("{id}\n")).collect();
        let sizes = self.sized(asks)?;
        let laid = places.values().zip(sizes).filter_map(|(places, size)| {
            // A submodule has none.
            let blocks = size?.max(1).next_multiple_of(BLOCK);
            Some(blocks.saturating_mul(*places))
        });
        Ok(laid.fold(0, u64::saturating_add))
    }

    /// The path of each, as it stands and in their order: git ends each with a zero byte, so that it quotes none.
    pub fn paths(&self) -> Result<Vec<String>, RunError> {
        let mut paths = Files::split(&self.listed("--name-only", MOST_PATHS)?);
        // Git sorts them by their bytes, and one that is no text reads as another.
        paths.sort_unstable();
        Ok(paths)
    }

    /// Those of `files` that a program writes, by the `.gitattributes` of the commit, which need not hold them.
    pub fn generated<'f>(
        &self,
        files: impl IntoIterator<Item = &'f str>,
    ) -> Result<BTreeSet<&'f str>, RunError> {
        let files: Vec<&str> = files.into_iter().collect();
        if files.is_empty() {
            return Ok(BTreeSet::new());
        }
        let asks: String = files.iter().map(|file| format!("{file}\0")).collect();
        let source = format!("--source={}", self.commit);
        let words = ["check-attr", &source, "-z", "--stdin", GENERATED];
        // The user's own attributes say nothing of the repository's files.
        let command = Command::git(words, GIT)
            .cwd(self.clone)
            .env(Env::current().real().own_git())
            .input(asks);
        let told = self.runner.run(&command)?.checked()?.stdout;
        let told: Vec<&[u8]> = told.split(|byte| *byte == 0).collect();
        // Each file is three words, in the order asked: its path, the attribute and its value.
        let told = files.into_iter().zip(told.as_chunks::<3>().0);
        Ok(told
            .filter(|(_, [_, _, value])| [&b"set"[..], b"true"].contains(value))
            .map(|(file, _)| file)
            .collect())
    }

    /// The path of each that differs from the commit `from`, those that only one of the two has among them.
    pub(crate) fn differing(&self, from: &Sha) -> Result<Vec<String>, RunError> {
        let (from, to) = (from.as_str(), self.commit.as_str());
        let words = [
            "diff-tree",
            "-r",
            "-z",
            "--name-only",
            "--no-renames",
            from,
            to,
        ];
        let command = Command::git(words, GIT)
            .cwd(self.clone)
            .env(Env::current().real().for_repo())
            .at_most("the paths of the change", MOST_PATHS);
        Ok(Files::split(&self.runner.run(&command)?.checked()?.stdout))
    }

    /// The paths that git `listed`.
    fn split(listed: &[u8]) -> Vec<String> {
        listed
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect()
    }

    /// The id of what each file holds, by its path.
    pub(crate) fn ids(&self) -> Result<Ids, RunError> {
        let command =
            Command::git(["ls-tree", "-r", "-z", self.commit.as_str(), "--"], GIT)
                .cwd(self.clone)
                .env(Env::current().real().for_repo());
        let listed = self.runner.run(&command)?.checked()?.stdout;
        let listed = String::from_utf8_lossy(&listed);
        // `<mode> <kind> <id>`, a tab and the path.
        let files = listed.split_terminator('\0').filter_map(|line| {
            let (about, path) = line.split_once('\t')?;
            Some((path.to_owned(), about.to_owned()))
        });
        Ok(Ids(files.collect()))
    }

    /// What `git cat-file` with `batch` says of what each line of `asks` names, in their order.
    fn asked(&self, batch: &str, asks: String) -> Result<Vec<u8>, RunError> {
        if asks.is_empty() {
            return Ok(Vec::new());
        }
        let command = Command::git(["cat-file", batch], GIT)
            .cwd(self.clone)
            .env(Env::current().real().for_repo())
            .input(asks);
        Ok(self.runner.run(&command)?.checked()?.stdout)
    }

    /// The bytes of what each line of `asks` names, in their order; none where it is no file.
    fn sized(&self, asks: String) -> Result<Vec<Option<u64>>, RunError> {
        let told = self.asked("--batch-check=%(objecttype) %(objectsize)", asks)?;
        let told = String::from_utf8_lossy(&told);
        // `blob <size>`, or `<what was asked> missing`.
        let sizes = told
            .lines()
            .map(|told| told.strip_prefix("blob ")?.parse().ok());
        Ok(sizes.collect())
    }

    /// The lines that ask git for `files`.
    fn asks(&self, files: &[&str]) -> String {
        let files = files.iter();
        files
            .map(|file| format!("{}:{file}\n", self.commit))
            .collect()
    }

    /// Those of `files` that git can be asked for: a path with a line's end in it is none.
    fn askable<'f>(files: impl IntoIterator<Item = &'f str>) -> Vec<&'f str> {
        let files = files.into_iter();
        files.filter(|file| !file.contains('\n')).collect()
    }

    /// The bytes of each of `files` that the commit holds, without their text.
    pub fn sizes<'f>(
        &self,
        files: impl IntoIterator<Item = &'f str>,
    ) -> Result<BTreeMap<&'f str, u64>, RunError> {
        let files = Files::askable(files);
        let sizes = self.sized(self.asks(&files))?;
        let sizes = files.into_iter().zip(sizes);
        Ok(sizes
            .filter_map(|(file, size)| Some((file, size?)))
            .collect())
    }

    /// The text of each of `files` that the commit holds. Its reader holds them all at once: [`Files::sizes`] tells how
    /// much that is.
    pub fn texts<'f>(
        &self,
        files: impl IntoIterator<Item = &'f str>,
    ) -> Result<Texts, RunError> {
        let files = Files::askable(files);
        let answered = self.asked("--batch", self.asks(&files))?;
        let (mut texts, mut rest) = (Texts::new(), answered.as_slice());
        for file in files {
            // `<id> blob <size>`, the bytes and a line's end; or `<what was asked> missing`.
            let Some(end) = rest.iter().position(|byte| *byte == b'\n') else {
                break;
            };
            let (head, after) = rest.split_at(end);
            let head = String::from_utf8_lossy(head);
            let size = head
                .rsplit_once(" blob ")
                .and_then(|(_, size)| size.parse::<usize>().ok());
            let after = after.get(1..).unwrap_or_default();
            let Some(bytes) = size.and_then(|size| after.get(..size)) else {
                rest = after;
                continue;
            };
            texts.insert(file.to_owned(), String::from_utf8_lossy(bytes).into_owned());
            rest = after.get(bytes.len() + 1..).unwrap_or_default();
        }
        Ok(texts)
    }

    /// The text of each of `files` that `ids`, all that the commit lists, names. One whose content the clone lacks is an
    /// error: git tells it apart from a file that is not there by no word.
    pub(crate) fn listed_texts<'f>(
        &self,
        ids: &Ids,
        files: impl IntoIterator<Item = &'f str>,
    ) -> Result<Texts, RunError> {
        let files = Files::askable(files);
        let texts = self.texts(files.iter().copied())?;
        // `<mode> blob <id>`: a submodule's content lies in no clone.
        let is_file =
            |file: &str| ids.0.get(file).is_some_and(|of| of.contains(" blob "));
        let lacks = |file: &&&str| is_file(file) && !texts.contains_key(**file);
        match files.iter().find(lacks) {
            Some(file) => Err(RunError::Lacks {
                file: (*file).to_owned(),
                commit: self.commit.clone(),
            }),
            None => Ok(texts),
        }
    }

    /// The same as [`Files::texts`] where they take no more than `most` bytes; else none.
    pub(crate) fn texts_within<'f>(
        &self,
        files: impl IntoIterator<Item = &'f str>,
        most: u64,
    ) -> Result<Option<Texts>, RunError> {
        let files = Files::askable(files);
        let sizes = self.sizes(files.iter().copied())?;
        if sizes.values().sum::<u64>() > most {
            return Ok(None);
        }
        self.texts(files).map(Some)
    }
}
