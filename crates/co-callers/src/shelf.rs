//! The indexes on disk, packed, one file for each commit of main of the last days, and beside them why the newest one is
//! missing.

use crate::{
    Answer,
    Asked,
    Find,
    Index,
    Source,
    Traces,
    index::FORM,
};
use co_core::{
    Command,
    CommandRunner,
    Env,
    IfThere as _,
    PullRequestRef,
    Refuses,
    Replace as _,
    Repo,
    RunError,
    Sha,
};
use co_sys::OwnFolder as _;
use flate2::{
    Compression,
    read::GzDecoder,
    write::GzEncoder,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::{
        self,
        Display,
        Formatter,
    },
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufReader,
        Read as _,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        SystemTime,
    },
};

/// How long an index of main stays: a branch may be as old.
const KEPT: Duration = Duration::from_secs(4 * 24 * 60 * 60);
/// How many bytes they may take together; the newest stays whatever it takes.
const MOST: u64 = 256 * 1024 * 1024;
/// How many commits before a change's base an index may be. Later lines are told by git, but calls that were added
/// since are missing.
const BEHIND: &str = "--max-count=4000";
/// How long git may take to list them.
const GIT: Duration = Duration::from_secs(10);
/// The ending of a file of traces.
const TRACES: &str = ".json.gz";
/// The ending of every index's file, whatever its form.
const ENDING: &str = ".gz";
/// The file that says why no newer index is there.
const MISSING: &str = "missing.json";
/// Why a branch is not followed that left main before the oldest index: none of so old a commit is made any more.
const OLDER: &str =
    "the branch left the main one before the oldest index; merge the main branch into it";
/// Why the lints of Rust compare a head with nothing.
const NO_BASE: &str = "no commit before the branch has an index to compare it with";
/// The folder where a program before this one kept an index of each branch.
const BRANCHES: &str = "branches";
/// The folder of the indexes of the open requests' heads, and of the reasons why one has none.
const HEADS: &str = "heads";
/// The ending of such a reason.
const REASON: &str = ".json";

/// Why a repository's newest commit has no index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    /// The commit; none where the repository is not compiled at all.
    pub commit: Option<Sha>,
    /// When that was found.
    pub at: Timestamp,
    /// Why, in one sentence.
    pub why: String,
    /// The version of `co` that found the cause in the commit itself; none where it may pass.
    #[serde(default)]
    pub tried: Option<String>,
    /// Whether the repository holds no code that an index is made of, which is no fault of it.
    #[serde(default)]
    pub no_code: bool,
}

/// Why a commit is followed by no index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The repository holds no code that an index is made of: nobody has to do anything.
    NoCode,
    /// What stands in the way, in one sentence.
    Hindered(String),
}

impl Display for Why {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Why::NoCode => f.write_str("this repository holds no Rust code"),
            Why::Hindered(why) => f.write_str(why),
        }
    }
}

/// What a change brings by the lints of Rust, which read the index of its head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Brought {
    /// What they find.
    Finds(Vec<Find>),
    /// The head waits for its build.
    NotYet,
    /// The head has no index or nothing to compare it with: why, in one sentence.
    Never(String),
}

/// The file of an index, in the order in which they were written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Kept {
    written: SystemTime,
    bytes: u64,
    path: PathBuf,
}

/// The folder of a repository's indexes.
#[derive(Clone, Debug)]
pub struct Shelf {
    folder: PathBuf,
    /// Who made what it holds.
    source: Source,
}

/// Why the indexes gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum ShelfError {
    /// A file or the folder could not be read or written.
    #[error("{}: {source}", .path.display())]
    File {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A file is no index.
    #[error("{} is no index: {source}", .path.display())]
    Garbled {
        /// Which.
        path: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// Git gave no answer.
    #[error(transparent)]
    Git(#[from] RunError),
}

impl Refuses for ShelfError {}

impl Shelf {
    /// The indexes of `repo` below `state`: the daemon's folder, or the one of a member that made some by hand. The folder
    /// `callers` of versions up to 0.8 is not read.
    pub fn of(state: &Path, repo: &Repo) -> Shelf {
        Shelf {
            folder: state.join("indexes").join(repo.to_string()),
            source: Source::Run,
        }
    }

    /// The same indexes, as ones that a member made by hand.
    pub fn by_hand(self) -> Shelf {
        Shelf {
            source: Source::Member,
            ..self
        }
    }

    /// Whether it has the index of `commit`.
    pub fn holds(&self, commit: &Sha) -> Result<bool, ShelfError> {
        let there = |path: PathBuf| path.try_exists().map_err(failed(&path));
        Ok(there(self.path(commit))? || there(self.of_head(commit, &Shelf::ending()))?)
    }

    /// Keeps `index`, that of an open request's head, for as long as [`Shelf::keep_heads`] names its commit.
    pub fn keep_head(&self, index: &Index) -> Result<(), ShelfError> {
        self.folder
            .join(HEADS)
            .make_own()
            .map_err(failed(&self.folder))?;
        self.of_head(index.commit(), &Shelf::ending())
            .pack(index.written())?;
        let unmade = self.of_head(index.commit(), REASON);
        fs::remove_file(&unmade)
            .if_there()
            .map_err(failed(&unmade))
            .map(drop)
    }

    /// Keeps why the head `commit` of an open request has no index, for as long.
    pub fn keep_unmade(&self, commit: &Sha, why: &Missing) -> Result<(), ShelfError> {
        self.folder
            .join(HEADS)
            .make_own()
            .map_err(failed(&self.folder))?;
        self.of_head(commit, REASON).write_missing(why)
    }

    /// Why the head `commit` of an open request has no index; none where it has one or nobody tried yet.
    pub fn unmade(&self, commit: &Sha) -> Result<Option<Missing>, ShelfError> {
        self.of_head(commit, REASON).read_missing()
    }

    /// Lets go of what stands for a head that is none of `open`.
    pub fn keep_heads(&self, open: &BTreeSet<Sha>) -> Result<(), ShelfError> {
        for (name, path) in self.folder.join(HEADS).files()? {
            let commit = [Shelf::ending().as_str(), REASON]
                .iter()
                .find_map(|ending| name.strip_suffix(ending)?.parse::<Sha>().ok());
            if commit.is_none_or(|commit| !open.contains(&commit)) {
                fs::remove_file(&path).if_there().map_err(failed(&path))?;
            }
        }
        Ok(())
    }

    fn of_head(&self, commit: &Sha, ending: &str) -> PathBuf {
        self.folder.join(HEADS).join(format!("{commit}{ending}"))
    }

    /// Whether it has no index at all.
    pub fn is_empty(&self) -> Result<bool, ShelfError> {
        Ok(self.kept()?.is_empty())
    }

    /// Keeps why the newest commit has no index, until one is kept.
    pub fn keep_missing(&self, missing: &Missing) -> Result<(), ShelfError> {
        self.folder.make_own().map_err(failed(&self.folder))?;
        self.folder.join(MISSING).write_missing(missing)
    }

    /// Why the newest commit has no index; none where it has one or nobody tried yet.
    pub fn missing(&self) -> Result<Option<Missing>, ShelfError> {
        self.folder.join(MISSING).read_missing()
    }

    /// Why a commit is followed by none of these indexes: it is older than each, or the reason that there is none. None
    /// where nobody tried yet.
    pub fn why(&self) -> Result<Option<Why>, ShelfError> {
        if !self.is_empty()? {
            return Ok(Some(Why::Hindered(OLDER.to_owned())));
        }
        Ok(self.missing()?.map(|missing| match missing.no_code {
            true => Why::NoCode,
            false => Why::Hindered(missing.why),
        }))
    }

    /// Keeps `index`, and lets go of those that are too old or take too much room.
    pub fn keep(&self, index: &Index) -> Result<(), ShelfError> {
        self.folder.make_own().map_err(failed(&self.folder))?;
        self.path(index.commit()).pack(index.written())?;
        let missing = self.folder.join(MISSING);
        fs::remove_file(&missing)
            .if_there()
            .map_err(failed(&missing))?;
        self.drop_other_forms()?;
        let branches = self.folder.join(BRANCHES);
        fs::remove_dir_all(&branches)
            .if_there()
            .map_err(failed(&branches))?;
        let mut kept: Vec<Kept> = self.kept()?.into_values().collect();
        kept.sort_unstable();
        let since = SystemTime::now().checked_sub(KEPT);
        let mut bytes = 0;
        for one in kept.iter().rev() {
            bytes += one.bytes;
            let newest = bytes == one.bytes;
            if !newest && (bytes > MOST || since.is_some_and(|since| one.written < since))
            {
                fs::remove_file(&one.path)
                    .if_there()
                    .map_err(failed(&one.path))?;
            }
        }
        Ok(())
    }

    /// What `asked` reaches, by the index of its head, else of its base or of the nearest commit before that has one.
    pub fn reaches(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Answer, ShelfError> {
        Ok(match self.nearest(asked, runner)? {
            Some(index) => Answer::Reaches(index.reaches(asked, runner)?),
            None => Answer::NoIndex {
                base: asked.base.clone(),
                why: self.why()?,
            },
        })
    }

    /// Every way between what `asked` changes and the entry points, by the same index; none without one.
    pub fn traces(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Traces>, ShelfError> {
        let index = self.nearest(asked, runner)?;
        Ok(index.map(|index| index.traces(asked, runner)).transpose()?)
    }

    /// What the change of `asked` to the files `touched` brings by the lints of Rust.
    pub fn brings(
        &self,
        asked: &Asked<'_>,
        touched: &BTreeSet<&str>,
        runner: &dyn CommandRunner,
    ) -> Result<Brought, ShelfError> {
        let Some(head) = self.read(&asked.head)? else {
            return Ok(match self.unmade(&asked.head)? {
                Some(missing) => Brought::Never(missing.why),
                None => Brought::NotYet,
            });
        };
        let base = match self.read(&asked.base)? {
            None => self.before(asked, runner)?,
            index => index,
        };
        let finds = base.and_then(|base| {
            let mut finds = head.brings(&base, touched)?;
            // An older base has the calls that others took out since.
            if *base.commit() != asked.base {
                finds.retain(|find| touched.contains(find.file.as_str()));
            }
            Some(finds)
        });
        Ok(finds.map_or_else(|| Brought::Never(NO_BASE.to_owned()), Brought::Finds))
    }

    fn nearest(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Index>, ShelfError> {
        for commit in [&asked.head, &asked.base] {
            if let Some(index) = self.read(commit)? {
                return Ok(Some(index));
            }
        }
        self.before(asked, runner)
    }

    /// The index of the nearest commit before the base that has one.
    fn before(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Index>, ShelfError> {
        let kept = self.kept()?;
        if kept.is_empty() {
            return Ok(None);
        }
        let args = ["rev-list", BEHIND, asked.base.as_str(), "--"];
        let before = runner
            .run(
                &Command::git(args, GIT)
                    .cwd(asked.clone)
                    .env(Env::current().real().for_repo()),
            )?
            .checked()?;
        let before = String::from_utf8_lossy(&before.stdout).into_owned();
        let mut commits = before.lines().filter_map(|line| line.parse::<Sha>().ok());
        match commits.find(|commit| kept.contains_key(commit)) {
            Some(commit) => self.read(&commit),
            None => Ok(None),
        }
    }

    /// The index of `commit`; none where none is kept.
    fn read(&self, commit: &Sha) -> Result<Option<Index>, ShelfError> {
        let index = match self.path(commit).unpack(Index::read)? {
            None => self.of_head(commit, &Shelf::ending()).unpack(Index::read)?,
            index => index,
        };
        let source = self.source;
        Ok(index.map(|index| Index { source, ..index }))
    }

    fn path(&self, commit: &Sha) -> PathBuf {
        self.folder.join(format!("{commit}{}", Shelf::ending()))
    }

    /// The ending of a file that this program reads.
    fn ending() -> String {
        format!(".{FORM}{ENDING}")
    }

    /// Lets go of the files that a program with another form of the index wrote.
    fn drop_other_forms(&self) -> Result<(), ShelfError> {
        for (name, path) in self.folder.files()? {
            if name.ends_with(ENDING) && !name.ends_with(&Shelf::ending()) {
                fs::remove_file(&path).if_there().map_err(failed(&path))?;
            }
        }
        Ok(())
    }

    /// The files of the indexes by their commits.
    fn kept(&self) -> Result<BTreeMap<Sha, Kept>, ShelfError> {
        let mut kept = BTreeMap::new();
        for (name, path) in self.folder.files()? {
            let commit = name
                .strip_suffix(&Shelf::ending())
                .and_then(|commit| commit.parse::<Sha>().ok());
            if let Some(commit) = commit
                && let Some(about) =
                    fs::metadata(&path).if_there().map_err(failed(&path))?
            {
                let kept_one = Kept {
                    written: about.modified().map_err(failed(&path))?,
                    bytes: about.len(),
                    path,
                };
                kept.insert(commit, kept_one);
            }
        }
        Ok(kept)
    }
}

/// The traces of a pull request, one file for each head it had. They stay once it is merged, so that a later fault can be
/// held against them.
#[derive(Clone, Debug)]
pub struct TraceShelf(PathBuf);

impl TraceShelf {
    /// Those of `pr` below `state`, the folder of what co keeps between runs.
    pub fn of(state: &Path, pr: &PullRequestRef) -> TraceShelf {
        TraceShelf(
            state
                .join("traces")
                .join(pr.repo.to_string())
                .join(pr.number.to_string()),
        )
    }

    /// Keeps `traces` for good.
    pub fn keep(&self, traces: &Traces) -> Result<(), ShelfError> {
        self.0.make_own().map_err(failed(&self.0))?;
        self.path(&traces.head).pack(traces.written())
    }

    /// Whether those of `head` are kept.
    pub fn holds(&self, head: &Sha) -> Result<bool, ShelfError> {
        let path = self.path(head);
        path.try_exists().map_err(failed(&path))
    }

    /// Those of `head`; none where they are not kept.
    pub fn read(&self, head: &Sha) -> Result<Option<Traces>, ShelfError> {
        self.path(head).unpack(Traces::read)
    }

    /// Those kept last; none where none are.
    pub fn newest(&self) -> Result<Option<Traces>, ShelfError> {
        let mut newest: Option<(SystemTime, PathBuf)> = None;
        for (name, path) in self.0.files()? {
            if name.ends_with(TRACES)
                && let Some(about) =
                    fs::metadata(&path).if_there().map_err(failed(&path))?
            {
                let written = about.modified().map_err(failed(&path))?;
                newest = newest.max(Some((written, path)));
            }
        }
        Ok(newest
            .map(|(_, path)| path.unpack(Traces::read))
            .transpose()?
            .flatten())
    }

    fn path(&self, head: &Sha) -> PathBuf {
        self.0.join(format!("{head}{TRACES}"))
    }
}

/// A folder of packed files, or one of them.
trait Packed {
    /// Writes `missing` there.
    fn write_missing(&self, missing: &Missing) -> Result<(), ShelfError>;

    /// What stands there; none where there is no file.
    fn read_missing(&self) -> Result<Option<Missing>, ShelfError>;

    /// What the folder holds, each with its name; nothing where there is no folder.
    fn files(&self) -> Result<Vec<(String, PathBuf)>, ShelfError>;

    /// Writes what `bytes` hold.
    fn pack(&self, bytes: serde_json::Result<Vec<u8>>) -> Result<(), ShelfError>;

    /// What `read` reads there; none where there is no file.
    fn unpack<T>(
        &self,
        read: impl FnOnce(&[u8]) -> serde_json::Result<T>,
    ) -> Result<Option<T>, ShelfError>;
}

impl Packed for PathBuf {
    fn write_missing(&self, missing: &Missing) -> Result<(), ShelfError> {
        let text = serde_json::to_vec(missing).map_err(garbled(self))?;
        self.replace_with(&text).map_err(failed(self))
    }

    fn read_missing(&self) -> Result<Option<Missing>, ShelfError> {
        let text = fs::read(self).if_there().map_err(failed(self))?;
        text.map(|text| serde_json::from_slice(&text).map_err(garbled(self)))
            .transpose()
    }

    fn files(&self) -> Result<Vec<(String, PathBuf)>, ShelfError> {
        let Some(files) = fs::read_dir(self).if_there().map_err(failed(self))? else {
            return Ok(Vec::new());
        };
        files
            .map(|file| {
                let file = file.map_err(failed(self))?;
                Ok((file.file_name().to_string_lossy().into_owned(), file.path()))
            })
            .collect()
    }

    fn pack(&self, bytes: serde_json::Result<Vec<u8>>) -> Result<(), ShelfError> {
        let bytes = bytes.map_err(garbled(self))?;
        let mut packed = GzEncoder::new(Vec::new(), Compression::default());
        let packed = packed.write_all(&bytes).and_then(|()| packed.finish());
        self.replace_with(&packed.map_err(failed(self))?)
            .map_err(failed(self))
    }

    fn unpack<T>(
        &self,
        read: impl FnOnce(&[u8]) -> serde_json::Result<T>,
    ) -> Result<Option<T>, ShelfError> {
        let Some(file) = File::open(self).if_there().map_err(failed(self))? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        GzDecoder::new(BufReader::new(file))
            .read_to_end(&mut bytes)
            .map_err(failed(self))?;
        read(&bytes).map(Some).map_err(garbled(self))
    }
}

/// The error of the file `path`.
fn failed(path: &Path) -> impl FnOnce(io::Error) -> ShelfError {
    let path = path.to_owned();
    move |source| ShelfError::File { path, source }
}

/// The error of the file `path`, whose text is not what stands there.
fn garbled(path: &Path) -> impl FnOnce(serde_json::Error) -> ShelfError {
    let path = path.to_owned();
    move |source| ShelfError::Garbled { path, source }
}
