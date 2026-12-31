//! What each commit gave, on disk: one packed file for a commit and the program that read it, with the index or why there
//! is none.

use crate::{
    Affected,
    Answer,
    Asked,
    Compiler,
    Files,
    Find,
    Found,
    Index,
    Picked,
    Read,
    Readers,
    Source,
    Switched,
    Test,
    Touched,
    Traces,
    Uses,
    contracts::{
        Contracts,
        Guard,
    },
    missing::Missing,
    ran::{
        RECORD,
        Record,
    },
    read_by::{
        Limits,
        ReadBy,
        USUAL,
    },
    reader::Taken as _,
    remarks::Remarks,
    script::holds_code,
    tests::Tests,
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
    ShortSha as _,
    SolidityPath as _,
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
    de::IgnoredAny,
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
        BufRead as _,
        BufReader,
        BufWriter,
        ErrorKind,
        IntoInnerError,
        Read as _,
        Write as _,
    },
    iter,
    ops::Not,
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        SystemTime,
    },
};

mod older;

use older::Needed;

/// How long a reading stays that no open request needs: the base of a branch may be as old.
const KEPT: Duration = Duration::from_secs(4 * 24 * 60 * 60);
/// How many bytes all may take together before one goes that none needs.
const MOST: u64 = 256 * 1024 * 1024;
/// How many bytes those of the reviewed commits may take together, beside the others, before the oldest goes.
const MOST_OF_REVIEWED: u64 = 1024 * 1024 * 1024;
/// How many commits before a change's base the index may be that its lints are compared with.
const BEHIND: &str = "--max-count=4000";
/// How long git may take to list commits, or files of one.
const GIT: Duration = Duration::from_secs(10);
/// The ending of a file of traces.
const TRACES: &str = ".json.gz";
/// The ending of every reading's file, whoever made it.
const ENDING: &str = ".gz";
/// The ending of the file of a commit's tests. Its number is that of the file's form: a change of that raises it, and each
/// version finds none of another's.
const TESTS: &str = ".tests-6.gz";
/// The ending of the file of what the tests of a commit ran, by the number of [`RECORD`]: a record of another form is none.
const RAN: &str = ".ran-1.gz";
const _: () = assert!(RECORD == 1, "the ending of a record's file names its form");
/// How many bytes those of all commits may take together before one goes that none needs.
const MOST_OF_TESTS: u64 = 64 * 1024 * 1024;
/// How the ending of the file begins of what clippy says of a commit; clippy's version follows. Its number is that of the
/// file's form.
const REMARKS: &str = ".clippy-2-";
/// How many bytes those of all commits may take together before one goes that none needs.
const MOST_OF_REMARKS: u64 = 16 * 1024 * 1024;
/// The file that names the newest commit of main.
const MAIN: &str = "main.json";
/// The file that holds what the settings say of the repository's indexes.
const SETTINGS: &str = "settings.json";
/// What programs before this one kept beside the indexes.
const BEFORE: [&str; 3] = ["missing.json", "heads", "branches"];
/// The folder of what the heads of strangers' requests gave, a folder for each request.
const STRANGERS: &str = "strangers";
/// The folder of what the commits gave that somebody pointed at.
const POINTED: &str = "pointed";
/// How often a commit is tried whose build something ended that may pass, and how long it is left alone after the first try.
pub const TRIES: u32 = 5;
const FIRST_WAIT: Duration = Duration::from_secs(60 * 60);
/// Why the lints compare a head with nothing.
pub const NO_BASE: &str = "no commit before the branch has an index to compare it with";

/// Why a commit gives no index, whenever this program reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// The repository holds no code that an index is made of: nobody has to do anything.
    NoCode,
    /// The commit is the head of a request that changes none of it: nobody has to do anything.
    Untouched,
    /// What stands in the way, in one sentence.
    Hindered(String),
}

impl Display for Why {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Why::NoCode => {
                f.write_str("this repository holds no code that can be read here")
            }
            Why::Untouched => {
                f.write_str("the change touches no code that can be read here")
            }
            Why::Hindered(why) => f.write_str(why),
        }
    }
}

/// Why a commit has no index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoIndex {
    /// By the commit itself: no other try gives one.
    Never(Why),
    /// By something else, which may pass.
    NotNow {
        /// What, in one sentence.
        why: String,
        /// When it is tried again.
        again: Timestamp,
    },
}

impl NoIndex {
    /// Whether it is that a change touches no code.
    pub fn is_untouched(&self) -> bool {
        matches!(self, NoIndex::Never(Why::Untouched))
    }

    fn into_why(self) -> Why {
        match self {
            NoIndex::Never(why) => why,
            NoIndex::NotNow { why, again } => {
                Why::Hindered(format!("{why}; the next try is at {again:.0}"))
            }
        }
    }
}

/// Which lints did not see a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unseen {
    /// Those that need types: a compiler's parser alone read it.
    ByTypes,
    /// All that a compiler reads files for.
    ByAll,
}

/// What a commit gave.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reading {
    /// An index, which stands behind this.
    Index {
        /// What the commit itself keeps the compiler from reading, a clause each, with why.
        unread: BTreeMap<String, String>,
        /// The same of what needs a folder that the commit's own `.gitignore` keeps out of it.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        ignored: BTreeMap<String, String>,
        /// When it is made again, where something that may pass kept a part out of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        again: Option<Timestamp>,
        /// Where a program would stand that reads more of it. It is made again once one does.
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        absent: BTreeSet<PathBuf>,
        /// What is missing from it, a sentence each, where it is made again.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lacks: Vec<String>,
        /// Whether it names nothing that anybody calls, since the code was not read.
        #[serde(default, skip_serializing_if = "Not::not")]
        bare: bool,
    },
    /// None.
    None(NoIndex),
}

/// The first line of a commit's file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// For the head of a request, the commit where its branch began, which it is compared with.
    pub base: Option<Sha>,
    /// For the head of a request that touches no code, what the request went into as that was found: a branch, or the commit
    /// that a change was opened from. An older version kept none.
    pub into: Option<String>,
    /// What else requests with that head went into as the same was found.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub also_into: BTreeSet<String>,
    /// How many tries, one after the other, something ended that may pass.
    #[serde(default)]
    pub tries: u32,
    /// How much the last build of it might take.
    #[serde(default, skip_serializing_if = "Limits::is_usual")]
    pub limits: Limits,
    /// What the commit gave.
    pub reading: Reading,
}

impl Reading {
    /// Whether a build that may take more could give more.
    fn is_short(&self) -> bool {
        match self {
            Reading::None(NoIndex::Never(why)) => matches!(why, Why::Hindered(_)),
            Reading::None(NoIndex::NotNow { .. }) => true,
            Reading::Index { unread, lacks, .. } => {
                !unread.is_empty() || !lacks.is_empty()
            }
        }
    }

    /// Whether another try is to come.
    fn waits(&self) -> bool {
        matches!(
            self,
            Reading::None(NoIndex::NotNow { .. }) | Reading::Index { again: Some(_), .. }
        )
    }
}

impl Note {
    /// Whether the commit is to be read again at `now`, where a build may take as much as the `limits` say.
    pub fn is_due(&self, now: Timestamp, limits: Limits) -> bool {
        if limits.allow_more_than(self.limits) && self.reading.is_short() {
            return true;
        }
        match &self.reading {
            Reading::None(NoIndex::NotNow { again, .. }) => *again <= now,
            Reading::None(NoIndex::Never(_)) => false,
            Reading::Index { again, absent, .. } => {
                again.is_some_and(|again| again <= now)
                    || absent.iter().any(|place| place.is_taken())
            }
        }
    }

    /// Whether its index stays as it is at `now`, until another try.
    fn is_put_off(&self, now: Timestamp) -> bool {
        matches!(&self.reading, Reading::Index { again: Some(again), .. } if *again > now)
    }

    /// Whether it was not read for something that may pass, and another try comes.
    fn is_tried_again(&self) -> bool {
        matches!(self.reading, Reading::None(NoIndex::NotNow { .. }))
    }

    /// Whether it was not read, as the head of a request that touches no code.
    pub fn is_untouched(&self) -> bool {
        matches!(&self.reading, Reading::None(why) if why.is_untouched())
    }

    /// Whether that was found, and never as a request of it went into `into`.
    pub fn is_untouched_elsewhere(&self, into: &str) -> bool {
        self.is_untouched()
            && self.into.as_deref() != Some(into)
            && !self.also_into.contains(into)
    }

    /// Whether that was found by another commit than `base`, which it is asked about now: it tells nothing then. A commit
    /// that a change starts from is compared with none.
    fn is_untouched_since_another(&self, base: Option<&Sha>) -> bool {
        // An older version kept no commit beside it.
        self.is_untouched()
            && base.is_none_or(|base| self.base.as_ref().is_some_and(|by| by != base))
    }

    /// Whether the commit itself keeps a part out of its index, so that a change of a setting alone may bring that.
    fn lacks_part(&self) -> bool {
        matches!(
            &self.reading,
            Reading::Index { unread, ignored, .. } if !unread.is_empty() || !ignored.is_empty()
        )
    }

    /// Whether an index stands behind it that names what somebody may call.
    fn names_callers(&self) -> bool {
        matches!(self.reading, Reading::Index { bare: false, .. })
    }

    /// Whether an index stands behind it.
    pub fn has_index(&self) -> bool {
        matches!(self.reading, Reading::Index { .. })
    }
}

/// The form of a commit's file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Written {
    /// The note as JSON on the first line, and the index behind it.
    V1(Note),
}

/// The main branch of a repository.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum MainBranch {
    /// Its newest commit.
    At(Sha),
    /// Why nothing of it was read: an older version kept that.
    #[serde(skip_serializing)]
    Unread(IgnoredAny),
}

/// The form of the file that tells of it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum WrittenMain {
    V1(MainBranch),
}

/// What a change brings by the lints that a compiler runs, which read the index of its head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Brought {
    /// The lints looked.
    Looked {
        /// What they find.
        finds: Vec<Find>,
        /// The changed files that the compiler did not read, before the change or after it.
        unread: BTreeMap<String, Unseen>,
        /// Those of them that something in the commit before the change keeps from the compiler there, each with why.
        before: BTreeMap<String, String>,
        /// What the change itself keeps the compiler from reading, with why.
        fault: Option<String>,
    },
    /// The head or its base waits for its first build.
    NotYet,
    /// The build of the head or of its base failed for something that may pass, and is tried again: why and when, in one
    /// sentence.
    Again(String),
    /// The commits hold no code of theirs, or the change touches none.
    Nothing,
    /// The head has its index, and no commit at or before its base has one.
    NoBase,
    /// The head has no index or its base can have none, and no other try gives one.
    Not {
        /// Why, in one sentence.
        why: String,
        /// Whether the change itself is why.
        by_change: bool,
    },
}

/// The heads that a review was given at and whose index stays, by the number of their request.
pub type ReviewedHeads = BTreeMap<u64, BTreeSet<Sha>>;

/// The file of a reading, in the order in which they were written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Kept {
    written: SystemTime,
    bytes: u64,
    path: PathBuf,
}

impl Kept {
    /// The file at `path`; none where there is none.
    fn at(path: PathBuf) -> Result<Option<Kept>, ShelfError> {
        let Some(about) = fs::metadata(&path).if_there().map_err(failed(&path))? else {
            return Ok(None);
        };
        Ok(Some(Kept {
            written: about.modified().map_err(failed(&path))?,
            bytes: about.len(),
            path,
        }))
    }
}

/// The folder of what each commit of a repository gave, a file for each. This program keeps those that it made, and answers
/// by the ones of the version before until it has read the same commits.
#[derive(Clone, Debug)]
pub struct Shelf {
    folder: PathBuf,
    /// The folder of the commits that its heads are compared with, where they are not in this one.
    bases: Option<PathBuf>,
    /// Who made what it holds.
    source: Source,
    /// What the settings say of its indexes, as this value was made.
    read_by: ReadBy,
    /// The code whose files it reads and the features that it read them with, by [`ReadBy::maker`].
    maker: String,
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

impl ShelfError {
    /// The file whose content does not read; none where the system kept it from being read.
    fn damaged(&self) -> Option<&Path> {
        match self {
            ShelfError::Garbled { path, .. } => Some(path),
            ShelfError::File { path, source } => matches!(
                source.kind(),
                ErrorKind::UnexpectedEof | ErrorKind::InvalidInput
            )
            .then_some(path),
            ShelfError::Git(_) => None,
        }
    }
}

impl Shelf {
    /// The indexes of `repo` below `state`: the daemon's folder, or the one of a member that made some by hand. The folder
    /// `callers` of versions up to 0.8 is not read.
    pub fn of(state: &Path, repo: &Repo) -> Shelf {
        let folder = state.join("indexes").join(repo.to_string());
        let read_by = Shelf::settings(&folder).unwrap_or_else(|error| {
            tracing::warn!(%error, "the settings of a repository's indexes count as none");
            USUAL.clone()
        });
        Shelf {
            folder,
            bases: None,
            source: Source::Run,
            maker: read_by.maker(),
            read_by,
        }
    }

    /// What the settings said last of the indexes in `folder`.
    fn settings(folder: &Path) -> Result<ReadBy, ShelfError> {
        let path = folder.join(SETTINGS);
        let text = fs::read(&path).if_there().map_err(failed(&path))?;
        let read = text.map(|text| serde_json::from_slice(&text));
        Ok(read
            .transpose()
            .map_err(garbled(&path))?
            .unwrap_or_default())
    }

    /// What the settings say of its indexes.
    pub fn read_by(&self) -> &ReadBy {
        &self.read_by
    }

    /// Keeps that the settings say `read_by` now, for each value that is made from here on.
    pub fn keep_settings(&self, read_by: &ReadBy) -> Result<(), ShelfError> {
        if Shelf::settings(&self.folder).is_ok_and(|kept| kept == *read_by) {
            return Ok(());
        }
        self.folder.make_own().map_err(failed(&self.folder))?;
        let path = self.folder.join(SETTINGS);
        let text = serde_json::to_vec(read_by).map_err(garbled(&path))?;
        path.replace_with(&text).map_err(failed(&path))
    }

    /// What the heads of a stranger's request gave, which tells of this request alone.
    pub fn stranger_s(&self, number: u64) -> Shelf {
        Shelf {
            folder: self.folder.join(STRANGERS).join(number.to_string()),
            bases: Some(self.folder.clone()),
            source: self.source,
            read_by: self.read_by.clone(),
            maker: self.maker.clone(),
        }
    }

    /// What the commits gave that a command pointed at in a clone. Whoever wrote them is not known, so nothing else is told by
    /// them.
    pub fn pointed(&self) -> Shelf {
        // This machine alone builds them.
        let read_by = ReadBy {
            target: None,
            ..self.read_by.clone()
        };
        Shelf {
            folder: self.folder.join(POINTED),
            bases: None,
            source: self.source,
            maker: read_by.maker(),
            read_by,
        }
    }

    /// The one that tells of `head` in request `number`: the stranger's, where this one does not know the commit.
    pub fn telling(self, number: u64, head: &Sha) -> Result<Shelf, ShelfError> {
        let stranger_s = self.stranger_s(number);
        let is_stranger_s = !self.knows(head)? && stranger_s.knows(head)?;
        Ok(if is_stranger_s { stranger_s } else { self })
    }

    /// The one of the commits that its heads are compared with.
    fn bases(&self) -> Shelf {
        Shelf {
            folder: self.bases.clone().unwrap_or_else(|| self.folder.clone()),
            bases: None,
            source: self.source,
            read_by: self.read_by.clone(),
            maker: self.maker.clone(),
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
        Ok(self.note(commit)?.is_some_and(|note| note.has_index()))
    }

    /// Whether another build tells no more of what `asked` brings: its head has an index, and so has the commit that it is
    /// compared with or one before, or that gives none at `now`.
    pub fn compares(
        &self,
        asked: &Asked<'_>,
        now: Timestamp,
        runner: &dyn CommandRunner,
    ) -> Result<bool, ShelfError> {
        let shelf = self.serving(&asked.head, Some(&asked.base))?;
        if !shelf.holds(&asked.head)? {
            return Ok(false);
        }
        let bases = shelf.bases();
        Ok(!bases.is_due(&asked.base, None, now)?
            || bases
                .last_indexed(asked.clone, &asked.base, runner)?
                .is_some())
    }

    /// Why the head of `asked` was not read, where it touches no code since another commit than the asked one.
    pub fn passed_over(&self, asked: &Asked<'_>) -> Result<Option<String>, ShelfError> {
        let note = self.note(&asked.head)?;
        let note = note.filter(|note| note.is_untouched_since_another(Some(&asked.base)));
        Ok(note.and_then(|note| note.base).map(|by| {
            format!(
                "it is not read, since it changes no code since {}, which it was compared with: ask in a clone of it, where a \
                 change from another commit is read too",
                by.short_sha()
            )
        }))
    }

    /// Whether the index of `commit`, compared with `base`, may still come: nobody read it yet, or what stood in the way may
    /// pass.
    pub fn waits(&self, commit: &Sha, base: Option<&Sha>) -> Result<bool, ShelfError> {
        Ok(match self.note(commit)? {
            Some(note) => note.is_tried_again() || note.is_untouched_since_another(base),
            None => self.why(commit)?.is_none(),
        })
    }

    /// Whether the index of `head`, that of a request, or of the commit that it is compared with may still come.
    pub fn change_waits(&self, head: &Sha) -> Result<bool, ShelfError> {
        let note = self.note(head)?;
        if note.as_ref().is_some_and(Note::is_untouched) {
            return Ok(false);
        }
        let base = note.and_then(|note| note.base);
        Ok(self.waits(head, base.as_ref())?
            || match &base {
                Some(base) => self.waits(base, None)?,
                None => false,
            })
    }

    /// Whether `commit`, compared with `base`, is to be read into it at `now`: nobody did yet, or what stood in the way may
    /// have passed.
    pub fn is_due(
        &self,
        commit: &Sha,
        base: Option<&Sha>,
        now: Timestamp,
    ) -> Result<bool, ShelfError> {
        Ok(self.note(commit)?.is_none_or(|note| {
            note.is_due(now, self.read_by.limits) || note.is_untouched_since_another(base)
        }))
    }

    /// Which of the commits of a change from `base` to `head` a build at `now` tells more of, the base first. One that a change
    /// starts from is asked for alone, as both: it is built again where it has no list of its tests, as behind another commit,
    /// but not before the next try of one that is put off.
    pub fn due<'c>(
        &self,
        (base, head): (&'c Sha, &'c Sha),
        now: Timestamp,
    ) -> Result<Vec<&'c Sha>, ShelfError> {
        if base == head {
            let is_put_off = self.note(head)?.is_some_and(|note| note.is_put_off(now));
            let is_due = self.is_due(head, None, now)?
                || (!is_put_off && self.lacks_tests(head)?);
            return Ok(is_due.then_some(head).into_iter().collect());
        }
        let mut due = Vec::new();
        for commit in [base, head] {
            if self.is_due(commit, None, now)? {
                due.push(commit);
            }
        }
        Ok(due)
    }

    /// What `commit` gave; none where nobody read it yet.
    pub fn note(&self, commit: &Sha) -> Result<Option<Note>, ShelfError> {
        let path = self.path(commit);
        self.or_none(
            path.unpacked()
                .and_then(|file| file.map(|mut file| file.note(&path)).transpose()),
        )
    }

    /// What was `read` of a file; none where it is damaged, or an older maker's that does not read. One of this maker is let go
    /// then: a commit without its index is read again, one without its record or its tests stands behind an earlier one.
    fn or_none<T>(
        &self,
        read: Result<Option<T>, ShelfError>,
    ) -> Result<Option<T>, ShelfError> {
        let error = match read {
            Err(error @ (ShelfError::File { .. } | ShelfError::Garbled { .. })) => error,
            read => return read,
        };
        if !self.is_own() {
            return Ok(None);
        }
        let Some(path) = error.damaged() else {
            return Err(error);
        };
        // Whoever may only read the folder cannot remove it: it counts as none all the same.
        let is_gone = fs::remove_file(path).if_there().is_ok();
        tracing::warn!(%error, is_gone, "a damaged file of a commit counts as none");
        Ok(None)
    }

    /// Keeps `index`, that of a request's head where it is compared with `base`.
    pub fn keep(&self, index: &Index, base: Option<&Sha>) -> Result<(), ShelfError> {
        self.keep_until(index, base, None)
    }

    /// The same of one that is made again at `again`, where that is given. One that reads less than the kept one does not take
    /// its place then: that one is put off.
    pub fn keep_until(
        &self,
        index: &Index,
        base: Option<&Sha>,
        again: Option<Timestamp>,
    ) -> Result<(), ShelfError> {
        let remarks = index.remarks.as_ref();
        let before = again.map(|_| self.read(index.commit())).transpose()?;
        let fuller = before.flatten().filter(|one| one.reads_beyond(index));
        let fuller = fuller.map(Index::waits_on);
        let index = fuller.as_ref().unwrap_or(index);
        let reading = Reading::Index {
            unread: index.unread.clone(),
            ignored: index.ignored.clone(),
            again,
            absent: index.absent.clone(),
            lacks: index.lacks_now(),
            bare: index.items.is_empty()
                && !(index.unread.is_empty() && index.ignored.is_empty()),
        };
        self.folder.make_own().map_err(failed(&self.folder))?;
        if let Some(tests) = &index.tests {
            let path = self.path_of_tests(index.commit());
            path.pack(&tests.written().map_err(garbled(&path))?)?;
        }
        if let Some(remarks) = remarks {
            let path = self.path_of_remarks(index.commit());
            path.pack(&serde_json::to_vec(remarks).map_err(garbled(&path))?)?;
        }
        self.write((index.commit(), base), reading, Some(index))
    }

    /// Keeps what `own` holds of `commit`; false where a build at `now` tells more of it, its list of tests too, and where `own`
    /// was read with other features.
    pub fn takes(
        &self,
        own: &Shelf,
        commit: &Sha,
        now: Timestamp,
    ) -> Result<bool, ShelfError> {
        if own.maker != self.maker
            || !own.holds(commit)?
            || !own.due((commit, commit), now)?.is_empty()
        {
            return Ok(false);
        }
        self.folder.make_own().map_err(failed(&self.folder))?;
        // Whoever finds the index looks for the list beside it.
        for place in [Shelf::path_of_tests, Shelf::path] {
            let from = place(own, commit);
            if let Some(kept) = fs::read(&from).if_there().map_err(failed(&from))? {
                let path = place(self, commit);
                path.replace_with(&kept).map_err(failed(&path))?;
            }
        }
        self.holds(commit)
    }

    /// How many tries at `commit`, one after the other, something ended that may pass.
    fn tries(&self, commit: &Sha) -> Result<u32, ShelfError> {
        Ok(self.note(commit)?.map_or(0, |note| note.tries))
    }

    /// When `commit` is tried again after one more try that failed at `now`: each wait is twice the one before; never after the
    /// last of [`TRIES`].
    pub fn next_try(
        &self,
        commit: &Sha,
        now: Timestamp,
    ) -> Result<Option<Timestamp>, ShelfError> {
        let before = self.tries(commit)?;
        Ok((before + 1 < TRIES).then(|| now + FIRST_WAIT * (1 << before)))
    }

    /// Leaves the kept index of `commit` as it is, to be made again at `again`, where that is given; false where none is kept.
    pub fn put_off(
        &self,
        commit: &Sha,
        base: Option<&Sha>,
        again: Option<Timestamp>,
    ) -> Result<bool, ShelfError> {
        let Some(index) = self.read(commit)? else {
            return Ok(false);
        };
        self.keep_until(&index.waits_on(), base, again)?;
        Ok(true)
    }

    /// Keeps why `commit` has no index.
    pub fn keep_none(
        &self,
        commit: &Sha,
        base: Option<&Sha>,
        why: NoIndex,
    ) -> Result<(), ShelfError> {
        self.write((commit, base), Reading::None(why), None)
    }

    /// Keeps that `head`, compared with `base`, touches no code, as its request goes into `into`, beside what else that was
    /// found for.
    pub fn keep_untouched(
        &self,
        head: &Sha,
        base: Option<&Sha>,
        into: String,
    ) -> Result<(), ShelfError> {
        let before = self.note(head)?.filter(Note::is_untouched);
        let mut also_into: BTreeSet<String> = before
            .into_iter()
            .flat_map(|note| note.also_into.into_iter().chain(note.into))
            .collect();
        also_into.remove(&into);
        let note = Note {
            base: base.cloned(),
            into: Some(into),
            also_into,
            tries: 0,
            limits: self.read_by.limits,
            reading: Reading::None(NoIndex::Never(Why::Untouched)),
        };
        self.write_note(head, note, None)
    }

    fn write(
        &self,
        (commit, base): (&Sha, Option<&Sha>),
        reading: Reading,
        index: Option<&Index>,
    ) -> Result<(), ShelfError> {
        let tries = match reading.waits() {
            true => self.tries(commit)?.saturating_add(1),
            false => 0,
        };
        let note = Note {
            base: base.cloned(),
            into: None,
            also_into: BTreeSet::new(),
            tries,
            limits: self.read_by.limits,
            reading,
        };
        self.write_note(commit, note, index)
    }

    fn write_note(
        &self,
        commit: &Sha,
        note: Note,
        index: Option<&Index>,
    ) -> Result<(), ShelfError> {
        self.folder.make_own().map_err(failed(&self.folder))?;
        let path = self.path(commit);
        let mut bytes = serde_json::to_vec(&Written::V1(note)).map_err(garbled(&path))?;
        bytes.push(b'\n');
        path.pack_all(&bytes, index)
    }

    /// Keeps that `newest` is the newest commit of the main branch.
    pub fn keep_main(&self, newest: &Sha) -> Result<(), ShelfError> {
        if self.main()?.as_ref() == Some(newest) {
            return Ok(());
        }
        self.folder.make_own().map_err(failed(&self.folder))?;
        let path = self.folder.join(MAIN);
        let main = WrittenMain::V1(MainBranch::At(newest.clone()));
        let text = serde_json::to_vec(&main).map_err(garbled(&path))?;
        path.replace_with(&text).map_err(failed(&path))
    }

    /// The newest commit of the main branch; none where nobody looked yet.
    pub fn main(&self) -> Result<Option<Sha>, ShelfError> {
        let path = self.folder.join(MAIN);
        let Some(text) = fs::read(&path).if_there().map_err(failed(&path))? else {
            return Ok(None);
        };
        let WrittenMain::V1(main) =
            serde_json::from_slice(&text).map_err(garbled(&path))?;
        Ok(match main {
            MainBranch::At(newest) => Some(newest),
            MainBranch::Unread(_) => None,
        })
    }

    /// Why `commit` has no index: by its own reading, or by what holds for the whole repository. None where nobody read it
    /// yet.
    pub fn why(&self, commit: &Sha) -> Result<Option<Why>, ShelfError> {
        if let Some(note) = self.note(commit)? {
            return Ok(match note.reading {
                Reading::Index { .. } => None,
                Reading::None(why) => Some(why.into_why()),
            });
        }
        let bases = self.bases();
        let Some(newest) = bases.main()? else {
            return Ok(None);
        };
        let newest = bases.note(&newest)?;
        let no_code = Reading::None(NoIndex::Never(Why::NoCode));
        Ok(newest
            .filter(|newest| newest.reading == no_code)
            .map(|_| Why::NoCode))
    }

    /// Why nothing is known of who calls what `asked` changes, where its head has no index. Git tells whether it touches code:
    /// that waits for no build, and it holds from this base. None where a build is to tell.
    pub fn why_none(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Why>, ShelfError> {
        let why = self.why(&asked.head)?;
        if !matches!(why, None | Some(Why::Untouched)) {
            return Ok(why);
        }
        Ok(match self.touches_code(asked, runner)? {
            Some(true) => None,
            Some(false) => Some(Why::Untouched),
            None => why,
        })
    }

    /// Whether `asked` changes something that a build reads; none where git gives no answer. A setting counts where the
    /// index that it starts from lacks a part, which that setting may bring.
    pub fn touches_code(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Option<bool>, ShelfError> {
        let mut before = self.note(&asked.base)?;
        if before.is_none() {
            before = self.bases().note(&asked.base)?;
        }
        let lacks = before.is_some_and(|note| note.lacks_part());
        let ends = (&asked.base, &asked.head);
        Ok(Readers::any_reads(asked.clone, ends, lacks, runner).ok())
    }

    /// Lets go of what another program made, once this one's answers in its place, and of the readings that are too old or
    /// beyond the room. The newest one of main stays, and so does what the requests at `heads` need, and those of `strangers`
    /// by their numbers: their own, and those that they are compared with.
    pub fn keep_only(
        &self,
        heads: &BTreeSet<Sha>,
        strangers: &BTreeMap<u64, Sha>,
    ) -> Result<(), ShelfError> {
        self.keep_with_reviewed((heads, strangers), &ReviewedHeads::new())
    }

    /// The same, and the index of each head of `reviewed` stays too, the last one of an older maker where this one has none. They
    /// take none of the room of the others, and have one of their own, in which the oldest goes first.
    pub fn keep_with_reviewed(
        &self,
        (heads, strangers): (&BTreeSet<Sha>, &BTreeMap<u64, Sha>),
        reviewed: &ReviewedHeads,
    ) -> Result<(), ShelfError> {
        for name in BEFORE {
            let path = self.folder.join(name);
            let gone = match path.is_dir() {
                true => fs::remove_dir_all(&path),
                false => fs::remove_file(&path),
            };
            gone.if_there().map_err(failed(&path))?;
        }
        let mut needed = Needed::default();
        for head in heads {
            needed.add(self, head)?;
        }
        self.keep_strangers(strangers, reviewed, &mut needed)?;
        let reviewed: BTreeSet<&Sha> = reviewed.values().flatten().collect();
        let newest = self.main()?;
        let older = self.drop_older(&needed, &reviewed, newest.as_ref())?;
        let mut needed = needed.all;
        needed.extend(newest);
        let (mut judged, kept): (BTreeMap<Sha, Kept>, BTreeMap<Sha, Kept>) = self
            .kept(&self.ending())?
            .into_iter()
            .partition(|(commit, _)| {
                reviewed.contains(commit) && !needed.contains(commit)
            });
        // No commit has both.
        judged.extend(older);
        judged.make_room_since(None, &needed, MOST_OF_REVIEWED)?;
        kept.make_room(&needed, MOST)?;
        self.kept(TESTS)?.make_room(&needed, MOST_OF_TESTS)?;
        self.kept(&Shelf::remarked())?
            .make_room(&needed, MOST_OF_REMARKS)?;
        self.kept(RAN)?.make_room(&needed, MOST_OF_TESTS)
    }

    /// Lets go of what the strangers' requests gave, but for the head of each that is open and the `reviewed` ones, and adds the
    /// open ones to `needed` with the commits that they are compared with.
    fn keep_strangers(
        &self,
        open: &BTreeMap<u64, Sha>,
        reviewed: &ReviewedHeads,
        needed: &mut Needed,
    ) -> Result<(), ShelfError> {
        for (name, folder) in self.folder.join(STRANGERS).files()? {
            let number = name.parse::<u64>().ok();
            let head = number.and_then(|number| open.get(&number));
            let judged = number.and_then(|number| reviewed.get(&number));
            let Some(number) = number.filter(|_| head.is_some() || judged.is_some())
            else {
                fs::remove_dir_all(&folder)
                    .if_there()
                    .map_err(failed(&folder))?;
                continue;
            };
            let shelf = self.stranger_s(number);
            let mut stays = BTreeSet::new();
            if let Some(head) = head {
                needed.add(&shelf, head)?;
                stays.extend([shelf.path(head), shelf.path_of_tests(head)]);
            }
            for head in judged.into_iter().flatten() {
                stays.extend(shelf.last_of(head)?);
            }
            for (_, path) in folder.files()? {
                if !stays.contains(&path) && !needed.older.contains(&path) {
                    fs::remove_file(&path).if_there().map_err(failed(&path))?;
                }
            }
        }
        Ok(())
    }

    /// What `asked` reaches, by the index of its head.
    pub fn reaches(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Answer, ShelfError> {
        let shelf = self.serving(&asked.head, Some(&asked.base))?;
        let before = shelf.bases().read(&asked.base)?;
        Ok(match shelf.read(&asked.head)? {
            Some(index) => {
                Answer::Reaches(index.reaches(asked, before.as_ref(), runner)?)
            }
            None => Answer::NoIndex {
                head: asked.head.clone(),
                why: self.why_none(asked, runner)?,
            },
        })
    }

    /// Where the names are used that `change` takes away or alters, by the indexes of its base, else of the nearest commit
    /// before that, and of its head.
    pub fn uses(
        &self,
        change: &Uses<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Found, ShelfError> {
        let asked = Asked {
            clone: change.clone,
            base: change.base.clone(),
            head: change.head.clone(),
        };
        let shelf = self.serving(&asked.head, Some(&asked.base))?;
        let Some(after) = shelf.read(change.head)? else {
            let why = match change.why_none {
                Some(why) => why.to_owned(),
                None => self.why_none(&asked, runner)?.map_or_else(
                    || "its last commit is not built yet".to_owned(),
                    |why| why.to_string(),
                ),
            };
            return Ok(change.found(Read::Not(&why), runner)?);
        };
        let bases = shelf.bases();
        let before = match bases.read_base(change.base)? {
            None => bases.before(&asked, runner)?,
            before => before,
        };
        let read = match &before {
            Some(before) => Read::Compiled {
                before,
                after: &after,
            },
            None => Read::Not(NO_BASE),
        };
        Ok(change.found(read, runner)?)
    }

    /// The tests that a change can affect which left main at `base` and whose files are those of `tree`, a commit or a tree
    /// of git, in a folder at `commit`: by the list of the nearest commit at or before `base` that has one, and by that of
    /// `tree`. Where these do not tell, by way of the last commit of the change up to `commit` that has a whole list. None
    /// where no commit of main has one.
    pub fn picked(
        &self,
        clone: &Path,
        (base, commit): (&Sha, &Sha),
        tree: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Affected>, ShelfError> {
        let after = self.tests(tree)?;
        let change = (tree, after.as_ref());
        let Some((nearest, picked)) = self.narrowest(clone, base, change, runner)? else {
            return Ok(None);
        };
        if !matches!(picked.picked, Picked::Unlisted(_)) {
            return Ok(Some(picked));
        }
        let own = Asked {
            clone,
            base: base.clone(),
            head: commit.clone(),
        };
        for one in own.commits(runner)? {
            let own = self.tests(&one)?;
            if let Some(own) = own.filter(|own| own.lacks.is_empty()) {
                let by = (&own, after.as_ref());
                return Ok(Some(nearest.through(by, picked, clone, runner)?));
            }
        }
        Ok(Some(picked))
    }

    /// The tests that a change can affect which left main at `base`, with the list that tells the fewest: that of the nearest
    /// commit, or that of the nearest with a record. An older one holds what main brought since for a part of the change.
    fn narrowest(
        &self,
        clone: &Path,
        base: &Sha,
        change: (&Sha, Option<&Tests>),
        runner: &dyn CommandRunner,
    ) -> Result<Option<(Nearest, Affected)>, ShelfError> {
        let mut narrowest: Option<(Nearest, Affected)> = None;
        for one in self.nearest(clone, base, runner)? {
            let picked = one.picked(clone, change, runner)?;
            let is_narrower = narrowest
                .as_ref()
                .is_none_or(|(_, least)| picked.picked.is_narrower(&least.picked));
            if is_narrower {
                narrowest = Some((one, picked));
            }
        }
        Ok(narrowest)
    }

    /// The list of the nearest commit at or before `base` that has one, then that of the nearest with a record too, where it
    /// is another.
    fn nearest(
        &self,
        clone: &Path,
        base: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Vec<Nearest>, ShelfError> {
        let bases = self.bases();
        let asked = Asked {
            clone,
            base: base.clone(),
            head: base.clone(),
        };
        let mut nearest = Vec::new();
        for commit in asked.before(runner)? {
            if !bases.path_of_tests(&commit).is_file() {
                continue;
            }
            let record = bases.path_of_record(&commit).unpack(Record::read);
            let record = bases.or_none(record)?.flatten();
            if record.is_some()
                && let Some(tests) = bases.tests(&commit)?
            {
                nearest.push(Nearest { tests, record });
                break;
            }
            if nearest.is_empty()
                && let Some(tests) = bases.tests(&commit)?
            {
                nearest.push(Nearest {
                    tests,
                    record: None,
                });
            }
        }
        Ok(nearest)
    }

    /// Every way between what `asked` changes and the entry points, by the same index; none without one.
    pub fn traces(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Traces>, ShelfError> {
        let shelf = self.serving(&asked.head, Some(&asked.base))?;
        let Some(index) = shelf.read(&asked.head)? else {
            return Ok(None);
        };
        let before = shelf.bases().read(&asked.base)?;
        Ok(Some(index.traces(asked, before.as_ref(), runner)?))
    }

    /// What the change of `asked` to the files `touched` brings by the lints that a compiler runs.
    pub fn brings<'t>(
        &self,
        asked: &Asked<'_>,
        touched: impl Into<Touched<'t>>,
        runner: &dyn CommandRunner,
    ) -> Result<Brought, ShelfError> {
        let all = touched.into();
        let touched = all.files;
        let not = |why: String| Brought::Not {
            why,
            by_change: false,
        };
        let shelf = self.serving(&asked.head, Some(&asked.base))?;
        let Some(head) = shelf.read(&asked.head)? else {
            if let Some(why) = self.passed_over(asked)? {
                return Ok(not(why));
            }
            let reading = self.note(&asked.head)?.map(|note| note.reading);
            let why = match reading {
                Some(Reading::Index { .. }) => return Ok(Brought::NotYet),
                Some(Reading::None(why @ NoIndex::NotNow { .. })) => {
                    return Ok(Brought::Again(why.into_why().to_string()));
                }
                Some(Reading::None(NoIndex::Never(why))) => Some(why),
                None => self.why_none(asked, runner)?,
            };
            return Ok(match why {
                None => Brought::NotYet,
                Some(Why::NoCode | Why::Untouched) => Brought::Nothing,
                Some(Why::Hindered(why)) => Brought::Not {
                    why,
                    by_change: self.fault(&asked.head, Some(&asked.base))?.is_some(),
                },
            });
        };
        let bases = shelf.bases();
        let mut never = None;
        let base = match bases.read_base(&asked.base)? {
            None => {
                let reading = bases.note(&asked.base)?.map(|note| note.reading);
                if let Some(Reading::None(why)) = reading {
                    let passes = matches!(why, NoIndex::NotNow { .. });
                    let why = why.into_why();
                    let why = format!("the commit where the branch began: {why}");
                    if passes {
                        return Ok(Brought::Again(why));
                    }
                    never = Some(why);
                }
                bases.before(asked, runner)?
            }
            index => index,
        };
        let brought = base.and_then(|base| Some((head.brings(&base, all)?, base)));
        let Some((mut finds, base)) = brought else {
            return Ok(match never {
                Some(why) => not(why),
                None if shelf.is_own() => Brought::NoBase,
                None => Brought::NotYet,
            });
        };
        // An older base has the calls that others took out since.
        if *base.commit() != asked.base {
            finds.retain(|find| touched.contains(find.file.as_str()));
        }
        let new = asked.unread_by(&base, touched, runner)?;
        let before = base.keeps(new.keys());
        // What was not read before the change may have stood there.
        finds.retain(|find| new.get(&find.file) != Some(&Unseen::ByAll));
        let mut unread = asked.unread_by(&head, touched, runner)?;
        for (file, by) in new {
            let known = unread.entry(file).or_insert(by);
            *known = by.max(*known);
        }
        Ok(Brought::Looked {
            finds,
            unread,
            before,
            fault: self.fault(&asked.head, Some(&asked.base))?,
        })
    }

    /// What of `head` can't be read by the fault of its change from `base`, or from the commit that it was read with where
    /// nobody read that one; none where that is not known, or where the commit that it began from can't be read either.
    pub fn fault(
        &self,
        head: &Sha,
        base: Option<&Sha>,
    ) -> Result<Option<String>, ShelfError> {
        let Some(head) = self.note(head)? else {
            return Ok(None);
        };
        let bases = self.bases();
        let mut before = None;
        for base in base.into_iter().chain(&head.base) {
            if before.is_none() {
                before = bases.note(base)?.map(|note| (base, note.reading));
            }
        }
        // What the base lacks for a cause that may pass is no reason to blame the change for the same.
        let (base, before) = match before {
            Some((
                base,
                Reading::Index {
                    mut unread,
                    ignored,
                    again: None,
                    ..
                },
            )) => {
                unread.extend(ignored);
                (base, unread)
            }
            Some((base, Reading::None(NoIndex::Never(Why::NoCode)))) => {
                (base, BTreeMap::new())
            }
            _ => return Ok(None),
        };
        Ok(match head.reading {
            Reading::None(NoIndex::Never(Why::Hindered(why))) => Some(why),
            Reading::None(_) => None,
            Reading::Index {
                unread, ignored, ..
            } => {
                let mut broken = bases.broken(base, &before, unread)?;
                broken.extend(bases.taken(base, ignored)?);
                let mut by_reason = BTreeMap::<String, Vec<String>>::new();
                for (part, why) in broken {
                    by_reason.entry(why).or_default().push(part);
                }
                let new: Vec<String> = by_reason
                    .into_iter()
                    .flat_map(|(why, parts)| Missing::told(&parts, &why))
                    .collect();
                (!new.is_empty()).then(|| new.join("\n"))
            }
        })
    }

    /// Those of the parts `unread` by a change that `base` did read, which itself lacked those of `before`.
    fn broken(
        &self,
        base: &Sha,
        before: &BTreeMap<String, String>,
        mut unread: BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, ShelfError> {
        let lacked: Vec<Missing<'_>> =
            before.keys().filter_map(|part| Missing::of(part)).collect();
        unread.retain(|part, _| {
            let was_missing = Missing::of(part)
                .is_some_and(|part| lacked.iter().any(|one| one.takes(part)));
            !before.contains_key(part) && !was_missing
        });
        if unread
            .keys()
            .all(|part| Missing::inside(part, &lacked).is_none())
        {
            return Ok(unread);
        }
        // Inside of a folder whose own code was missing the base may have read a package.
        let read = self.read(base)?.and_then(|index| index.files);
        let read = read.unwrap_or_default();
        unread.retain(|part, _| {
            Missing::inside(part, &lacked)
                .is_none_or(|part| read.iter().any(|file| part.covers(file)))
        });
        Ok(unread)
    }

    /// Those of the parts `ignored` by a change in which `base` did read a file.
    fn taken(
        &self,
        base: &Sha,
        mut ignored: BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, ShelfError> {
        if ignored.is_empty() {
            return Ok(ignored);
        }
        let read = self.read(base)?.and_then(|index| index.files);
        let read = read.unwrap_or_default();
        ignored.retain(|part, _| {
            Missing::of(part)
                .is_some_and(|part| read.iter().any(|file| part.covers(file)))
        });
        Ok(ignored)
    }

    /// The projects of contracts to which the change of `asked` adds a guard, each with a switch at it; none where the lints
    /// did not read the contracts of both its sides. A commit without such a project adds none.
    pub fn switched(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Vec<Switched>>, ShelfError> {
        let of = |commit| Files {
            clone: asked.clone,
            commit,
            runner,
        };
        if !Contracts::is_among(&of(&asked.head).paths()?) {
            return Ok(Some(Vec::new()));
        }
        let shelf = self.serving(&asked.head, Some(&asked.base))?;
        let base = shelf.bases().read_base(&asked.base)?;
        let sides = (shelf.read(&asked.head)?, base);
        let (Some(head), Some(base)) = sides else {
            return Ok(None);
        };
        let guards = |index: &Index| Some(index.lints.as_ref()?.guards()?.to_vec());
        let (Some(lints), Some(now)) = (head.lints.as_ref(), guards(&head)) else {
            return Ok(None);
        };
        let added = Guard::since(&now, &guards(&base).unwrap_or_default());
        let stood: BTreeSet<String> = of(&asked.base).paths()?.into_iter().collect();
        let was_read = |file: &str| {
            let lints = base.lints.as_ref();
            lints.is_some_and(|lints| lints.has_read(file))
        };
        // Then nobody knows which of its guards stood.
        if added
            .iter()
            .any(|guard| stood.contains(&guard.file) && !was_read(&guard.file))
        {
            return Ok(None);
        }
        Ok(Some(Switched::all(
            added,
            (lints, &head.test_files),
            &of(&asked.head),
        )?))
    }

    /// The nearest commit that has an index: `commit` of the repository at `clone`, or one before it.
    pub fn last_indexed(
        &self,
        clone: &Path,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Sha>, ShelfError> {
        self.last(clone, commit, Note::has_index, runner)
    }

    /// The nearest one whose index names callers.
    pub fn last_with_callers(
        &self,
        clone: &Path,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Sha>, ShelfError> {
        self.last(clone, commit, Note::names_callers, runner)
    }

    /// The nearest one whose note `is_wanted`.
    fn last(
        &self,
        clone: &Path,
        commit: &Sha,
        is_wanted: impl Fn(&Note) -> bool,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Sha>, ShelfError> {
        let kept = self.kept(&self.ending())?;
        if kept.is_empty() {
            return Ok(None);
        }
        let asked = Asked {
            clone,
            base: commit.clone(),
            head: commit.clone(),
        };
        for commit in asked.before(runner)? {
            // Those that gave none are few.
            if kept.contains_key(&commit)
                && self.note(&commit)?.as_ref().is_some_and(&is_wanted)
            {
                return Ok(Some(commit));
            }
        }
        Ok(None)
    }

    /// The index of the nearest commit before the base that has one.
    fn before(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Index>, ShelfError> {
        self.last_index(asked.clone, &asked.base, runner)
    }

    /// The index of the nearest commit that has one which names callers: `commit` of the repository at `clone`, or one
    /// before it.
    fn last_index(
        &self,
        clone: &Path,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Index>, ShelfError> {
        let last = self.last_with_callers(clone, commit, runner)?;
        Ok(last.map(|last| self.read(&last)).transpose()?.flatten())
    }

    /// Whether [`Shelf::nearest_index`] finds one, by the notes alone: no index is read.
    pub fn has_nearest(
        &self,
        clone: &Path,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<bool, ShelfError> {
        for shelf in iter::once(self.clone()).chain(self.older()?) {
            if shelf.last_with_callers(clone, commit, runner)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The same by an older maker, as long as this one has read none.
    pub fn nearest_index(
        &self,
        clone: &Path,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Index>, ShelfError> {
        for shelf in iter::once(self.clone()).chain(self.older()?) {
            if let Some(index) = shelf.last_index(clone, commit, runner)? {
                return Ok(Some(index));
            }
        }
        Ok(None)
    }

    /// The first of `commits` whose index names callers, by whichever maker, with the time at which it was written.
    pub fn first_with_callers(
        &self,
        commits: impl IntoIterator<Item = Sha>,
    ) -> Result<Option<(Index, SystemTime)>, ShelfError> {
        let shelves: Vec<_> = iter::once(self.clone()).chain(self.older()?).collect();
        for commit in commits {
            for shelf in &shelves {
                let note = shelf.note(&commit)?;
                if note.is_some_and(|note| note.names_callers())
                    && let Some(kept) = Kept::at(shelf.path(&commit))?
                    && let Some(index) = shelf.read(&commit)?
                {
                    return Ok(Some((index, kept.written)));
                }
            }
        }
        Ok(None)
    }

    /// Whether the code of `commit` was compiled and its index is here without the list of its tests.
    fn lacks_tests(&self, commit: &Sha) -> Result<bool, ShelfError> {
        let is_compiled = self
            .read(commit)?
            .is_some_and(|index| index.files.is_some());
        Ok(is_compiled && !self.path_of_tests(commit).is_there()?)
    }

    /// The tests of `commit`; none where they are not kept.
    fn tests(&self, commit: &Sha) -> Result<Option<Tests>, ShelfError> {
        self.or_none(self.path_of_tests(commit).unpack(Tests::read))
    }

    /// Keeps `record`, what the tests of a commit of main ran.
    pub fn keep_record(&self, record: &Record) -> Result<(), ShelfError> {
        self.folder.make_own().map_err(failed(&self.folder))?;
        let path = self.path_of_record(&record.commit);
        path.pack(&record.written().map_err(garbled(&path))?)
    }

    /// Which commits at or before `commit` of the repository at `clone` have a list of their tests, and which a record of what
    /// these ran. Git is asked where `last`, the look before this one, was at another commit or at other files.
    pub fn recorded(
        &self,
        clone: &Path,
        commit: &Sha,
        last: Option<Look>,
        runner: &dyn CommandRunner,
    ) -> Result<Look, ShelfError> {
        let look = Look {
            commit: commit.clone(),
            listed: self.kept(TESTS)?,
            records: self.kept(RAN)?,
            recorded: Recorded::default(),
        };
        let is_same = |last: &Look| {
            (&last.commit, &last.listed, &last.records)
                == (&look.commit, &look.listed, &look.records)
        };
        if let Some(last) = last.filter(is_same) {
            return Ok(last);
        }
        let Look {
            listed, records, ..
        } = &look;
        if listed.is_empty() {
            return Ok(look);
        }
        let asked = Asked {
            clone,
            base: commit.clone(),
            head: commit.clone(),
        };
        let before = asked.before(runner)?;
        let last = before.iter().enumerate().find_map(|(behind, commit)| {
            // Without the list of its tests a record picks nothing.
            let kept = records
                .get(commit)
                .filter(|_| listed.contains_key(commit))?;
            Some(LastRecord {
                commit: commit.clone(),
                behind,
                written: kept.written,
            })
        });
        let listed = before
            .into_iter()
            .find(|commit| listed.contains_key(commit));
        let recorded = Recorded { listed, last };
        Ok(Look { recorded, ..look })
    }

    fn path_of_record(&self, commit: &Sha) -> PathBuf {
        self.folder.join(format!("{commit}{RAN}"))
    }

    /// What clippy says of `commit`; none where the one that serves did not look at all of it.
    pub fn remarks(&self, commit: &Sha) -> Result<Option<Remarks>, ShelfError> {
        let path = self.path_of_remarks(commit);
        self.or_none(path.unpack(|bytes| serde_json::from_slice(bytes)))
    }

    fn path_of_remarks(&self, commit: &Sha) -> PathBuf {
        self.folder.join(format!("{commit}{}", Shelf::remarked()))
    }

    /// The ending of the file of what clippy says of a commit: what another version of it says is none.
    fn remarked() -> String {
        format!("{REMARKS}{}{ENDING}", Compiler::SERVES.version())
    }

    fn path_of_tests(&self, commit: &Sha) -> PathBuf {
        self.folder.join(format!("{commit}{TESTS}"))
    }

    /// The index of `commit`; none where none is kept.
    fn read(&self, commit: &Sha) -> Result<Option<Index>, ShelfError> {
        self.or_none(self.read_whole(commit))
    }

    /// That of `base`, the commit where a change began: one without code has an index that holds nothing, so that all code
    /// of the change is new.
    fn read_base(&self, base: &Sha) -> Result<Option<Index>, ShelfError> {
        if let Some(index) = self.read(base)? {
            return Ok(Some(index));
        }
        let reading = self.note(base)?.map(|note| note.reading);
        let is_empty = reading == Some(Reading::None(NoIndex::Never(Why::NoCode)));
        Ok(is_empty.then(|| Index::of_no_code(base.clone())))
    }

    /// The same as [`Shelf::read`], or why its file does not read.
    fn read_whole(&self, commit: &Sha) -> Result<Option<Index>, ShelfError> {
        let path = self.path(commit);
        let Some(mut file) = path.unpacked()? else {
            return Ok(None);
        };
        if !file.note(&path)?.has_index() {
            return Ok(None);
        }
        let index = Index::read(file).map_err(unread(&path))?;
        Ok(Some(Index {
            source: self.source,
            ..index
        }))
    }

    fn path(&self, commit: &Sha) -> PathBuf {
        self.folder.join(format!("{commit}{}", self.ending()))
    }

    /// Whether this program reads the file `name` by its ending alone.
    fn is_known(&self, name: &str) -> bool {
        name.ends_with(&self.ending())
            || [TESTS, RAN, &Shelf::remarked()]
                .iter()
                .any(|own| name.ends_with(own))
    }

    /// The files with this `ending`, by their commits.
    fn kept(&self, ending: &str) -> Result<BTreeMap<Sha, Kept>, ShelfError> {
        let mut kept = BTreeMap::new();
        for (name, path) in self.folder.files()? {
            let commit = name
                .strip_suffix(ending)
                .and_then(|commit| commit.parse::<Sha>().ok());
            if let Some(commit) = commit
                && let Some(kept_one) = Kept::at(path)?
            {
                kept.insert(commit, kept_one);
            }
        }
        Ok(kept)
    }
}

/// A look at what is kept of the tests of a line of commits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    commit: Sha,
    listed: BTreeMap<Sha, Kept>,
    records: BTreeMap<Sha, Kept>,
    /// What it saw.
    pub recorded: Recorded,
}

/// What is kept of the tests of a line of commits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// The nearest commit with a list of its tests.
    pub listed: Option<Sha>,
    /// The nearest record of what the tests ran.
    pub last: Option<LastRecord>,
}

/// A record of what the tests of a commit ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastRecord {
    /// The commit.
    pub commit: Sha,
    /// How many commits came after it.
    pub behind: usize,
    /// When it was kept.
    pub written: SystemTime,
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
        let path = match traces.later {
            true => self.path_of_part(&traces.head),
            false => self.path(&traces.head),
        };
        let bytes = traces.written().map_err(garbled(&path))?;
        path.pack(&bytes)
    }

    /// Whether those of `head` are to be made from its index, of which `note` tells: none are kept, or only those by an index
    /// that lacked something else than this one does.
    pub fn is_due(&self, head: &Sha, note: &Note) -> Result<bool, ShelfError> {
        let Reading::Index { lacks, .. } = &note.reading else {
            return Ok(false);
        };
        if self.path(head).is_there()? {
            return Ok(false);
        }
        let part = self.path_of_part(head).unpack(Traces::read)?;
        Ok(part.is_none_or(|part| part.lacked != *lacks))
    }

    /// Those of `head`; none where they are not kept.
    pub fn read(&self, head: &Sha) -> Result<Option<Traces>, ShelfError> {
        let whole = self.path(head).unpack(Traces::read)?;
        match whole {
            None => self.path_of_part(head).unpack(Traces::read),
            whole => Ok(whole),
        }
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

    /// Where those stand that were made from an index that lacks a part.
    fn path_of_part(&self, head: &Sha) -> PathBuf {
        self.0.join(format!("{head}.part{TRACES}"))
    }
}

/// A packed file as it is read.
type Unpacked = BufReader<GzDecoder<File>>;

/// The first line of a reading's file.
trait Noted {
    /// Reads it from the file `path`.
    fn note(&mut self, path: &Path) -> Result<Note, ShelfError>;
}

impl Noted for Unpacked {
    fn note(&mut self, path: &Path) -> Result<Note, ShelfError> {
        let mut line = Vec::new();
        self.read_until(b'\n', &mut line).map_err(failed(path))?;
        let Written::V1(note) = serde_json::from_slice(&line).map_err(garbled(path))?;
        Ok(note)
    }
}

/// The files of one kind.
trait Room: Sized {
    /// Lets go of those that were written before `since`, and of the oldest beyond `most` bytes, but for the ones of `needed`.
    fn make_room_since(
        self,
        since: Option<SystemTime>,
        needed: &BTreeSet<Sha>,
        most: u64,
    ) -> Result<(), ShelfError>;

    /// The same with those that are too old.
    fn make_room(self, needed: &BTreeSet<Sha>, most: u64) -> Result<(), ShelfError> {
        self.make_room_since(SystemTime::now().checked_sub(KEPT), needed, most)
    }
}

impl Room for BTreeMap<Sha, Kept> {
    fn make_room_since(
        self,
        since: Option<SystemTime>,
        needed: &BTreeSet<Sha>,
        most: u64,
    ) -> Result<(), ShelfError> {
        let (stay, mut may_go): (Vec<_>, Vec<_>) = self
            .into_iter()
            .partition(|(commit, _)| needed.contains(commit));
        let mut bytes: u64 = stay.iter().map(|(_, one)| one.bytes).sum();
        may_go.sort_unstable_by(|(_, one), (_, other)| other.cmp(one));
        for (_, one) in may_go {
            bytes += one.bytes;
            if bytes > most || since.is_some_and(|since| one.written < since) {
                fs::remove_file(&one.path)
                    .if_there()
                    .map_err(failed(&one.path))?;
            }
        }
        Ok(())
    }
}

/// The commits before a change.
trait Before {
    /// Its base and those before that, the nearest first.
    fn before(&self, runner: &dyn CommandRunner) -> Result<Vec<Sha>, RunError>;
}

impl Before for Asked<'_> {
    fn before(&self, runner: &dyn CommandRunner) -> Result<Vec<Sha>, RunError> {
        self.listed(&[self.base.as_str()], runner)
    }
}

impl Asked<'_> {
    /// The commits of the change, the last first.
    pub fn commits(&self, runner: &dyn CommandRunner) -> Result<Vec<Sha>, RunError> {
        let not = format!("^{}", self.base);
        self.listed(&[self.head.as_str(), &not], runner)
    }

    /// The commits that `from` names to `git rev-list`, the last first.
    fn listed(
        &self,
        from: &[&str],
        runner: &dyn CommandRunner,
    ) -> Result<Vec<Sha>, RunError> {
        let args = ["rev-list", BEHIND].iter().chain(from).chain(&["--"]);
        let listed = runner
            .run(
                &Command::git(args, GIT)
                    .cwd(self.clone)
                    .env(Env::current().real().for_repo()),
            )?
            .checked()?;
        let listed = String::from_utf8_lossy(&listed.stdout);
        Ok(listed
            .lines()
            .filter_map(|line| line.parse().ok())
            .collect())
    }
}

/// What a change does to files that an index should tell of.
trait Unread {
    /// The files of `touched` that stand in the commit of `index`, one of its two, and that their compiler did not read
    /// there, each with the lints that miss it.
    fn unread_by(
        &self,
        index: &Index,
        touched: &BTreeSet<&str>,
        runner: &dyn CommandRunner,
    ) -> Result<BTreeMap<String, Unseen>, ShelfError>;
}

impl Unread for Asked<'_> {
    fn unread_by(
        &self,
        index: &Index,
        touched: &BTreeSet<&str>,
        runner: &dyn CommandRunner,
    ) -> Result<BTreeMap<String, Unseen>, ShelfError> {
        let is_read = |file: &str| {
            index
                .files
                .as_ref()
                .is_none_or(|files| files.contains(file))
        };
        let is_linted = |file: &str| {
            let lints = index.lints.as_ref();
            lints.is_some_and(|lints| lints.has_read(file))
        };
        let missed: Vec<&str> = touched
            .iter()
            .copied()
            .filter(|file| {
                file.ends_with(".rs") && !is_read(file) && !is_linted(file)
                    || (holds_code(file) || file.is_deployed()) && !is_linted(file)
            })
            .collect();
        if missed.is_empty() {
            return Ok(BTreeMap::new());
        }
        let commit = index.commit().as_str();
        let words = [
            "ls-tree",
            "-r",
            "-z",
            "--name-only",
            "--full-tree",
            commit,
            "--",
        ];
        let there = runner
            .run(
                &Command::git(words.into_iter().chain(missed), GIT)
                    .cwd(self.clone)
                    .env(Env::current().real().for_repo()),
            )?
            .checked()?;
        let there = String::from_utf8_lossy(&there.stdout);
        let lints = index.lints.as_ref();
        let by = |file: &str| match lints.is_some_and(|lints| lints.has_parsed(file)) {
            true => Unseen::ByTypes,
            false => Unseen::ByAll,
        };
        let there = there.split_terminator('\0');
        Ok(there.map(|file| (file.to_owned(), by(file))).collect())
    }
}

/// A folder of packed files, or one of them.
trait Packed {
    /// What the folder holds, each with its name; nothing where there is no folder.
    fn files(&self) -> Result<Vec<(String, PathBuf)>, ShelfError>;

    /// Writes `bytes`.
    fn pack(&self, bytes: &[u8]) -> Result<(), ShelfError> {
        self.pack_all(bytes, None)
    }

    /// Writes `bytes` and the `index` behind them, which is packed as it is written.
    fn pack_all(&self, bytes: &[u8], index: Option<&Index>) -> Result<(), ShelfError>;

    /// Whether the file is there.
    fn is_there(&self) -> Result<bool, ShelfError>;

    /// Opens it; none where there is no file.
    fn unpacked(&self) -> Result<Option<Unpacked>, ShelfError>;

    /// What `read` reads there; none where there is no file.
    fn unpack<T>(
        &self,
        read: impl FnOnce(&[u8]) -> serde_json::Result<T>,
    ) -> Result<Option<T>, ShelfError>;
}

impl Packed for PathBuf {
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

    fn pack_all(&self, bytes: &[u8], index: Option<&Index>) -> Result<(), ShelfError> {
        let packed = GzEncoder::new(Vec::new(), Compression::default());
        let mut packed = BufWriter::new(packed);
        packed.write_all(bytes).map_err(failed(self))?;
        if let Some(index) = index {
            serde_json::to_writer(&mut packed, index).map_err(unread(self))?;
        }
        let packed = packed.into_inner().map_err(IntoInnerError::into_error);
        let packed = packed.and_then(GzEncoder::finish).map_err(failed(self))?;
        self.replace_synced(&packed).map_err(failed(self))
    }

    fn is_there(&self) -> Result<bool, ShelfError> {
        self.try_exists().map_err(failed(self))
    }

    fn unpacked(&self) -> Result<Option<Unpacked>, ShelfError> {
        let file = File::open(self).if_there().map_err(failed(self))?;
        Ok(file.map(|file| BufReader::new(GzDecoder::new(file))))
    }

    fn unpack<T>(
        &self,
        read: impl FnOnce(&[u8]) -> serde_json::Result<T>,
    ) -> Result<Option<T>, ShelfError> {
        let Some(mut file) = self.unpacked()? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(failed(self))?;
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

/// The error of the file `path` that was parsed as it was read: of the file itself, or of its text.
fn unread(path: &Path) -> impl FnOnce(serde_json::Error) -> ShelfError {
    let path = path.to_owned();
    move |source| match source.is_io() {
        true => failed(&path)(source.into()),
        false => garbled(&path)(source),
    }
}

/// The list of a commit of main, with what its tests ran there where that was recorded.
#[derive(Debug)]
struct Nearest {
    tests: Tests,
    record: Option<Record>,
}

impl Nearest {
    /// The tests that a change with the files of `tree` can affect, by this and by the list of the change, where it has one.
    fn picked(
        &self,
        clone: &Path,
        (tree, change): (&Sha, Option<&Tests>),
        runner: &dyn CommandRunner,
    ) -> Result<Affected, RunError> {
        let by = (self.record.as_ref(), change);
        self.tests.picked(clone, tree, by, runner)
    }

    /// Those of a change with the list `change`, which `straight` holds as this alone tells it, by way of `own`, the list of one
    /// of its commits: what affects a test between main and the change does so before that commit or after it.
    fn through(
        &self,
        (own, change): (&Tests, Option<&Tests>),
        straight: Affected,
        clone: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Affected, RunError> {
        let before = self.picked(clone, (&own.commit, Some(own)), runner)?;
        let after = own.picked(clone, &straight.head, (None, change), runner)?;
        let Affected {
            mut known,
            mut left_out,
            ..
        } = after;
        let picked = before.picked.or(after.picked);
        if let Picked::Some { tests, .. } = &picked {
            let run: BTreeSet<Test> = tests.iter().cloned().collect();
            left_out.retain(|_, test| test.as_ref().is_none_or(|one| !run.contains(one)));
            known.extend(run);
        }
        let named_by_none: BTreeSet<String> =
            before.unread.into_iter().chain(after.unread).collect();
        Ok(Affected {
            picked,
            known,
            left_out,
            unread: straight
                .unread
                .into_iter()
                .filter(|file| named_by_none.contains(file))
                .collect(),
            ..straight
        })
    }
}
