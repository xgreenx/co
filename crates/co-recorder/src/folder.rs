//! The folder of what each test ran, while the tests run.

use crate::{
    counts::{
        Counts,
        CountsError,
    },
    list::List,
    places::{
        Places,
        PlacesError,
    },
};
use co_callers::{
    RECORD,
    RanFunction,
    Record,
    Test,
};
use co_core::Sha;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    ffi::OsString,
    fs,
    io::{
        self,
        ErrorKind,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        Command,
        ExitStatus,
    },
};

/// How many tests may run at once, and `NUMBERS` of `name.c`: below what the limit of message queues is by default.
const NUMBERS: u32 = 400_000;
/// The program of Linux that starts another one with a limit.
const LIMITS: &str = "prlimit";
/// The ending of the file of what one start of a test ran.
const RAN: &str = "ran";
/// How many names a refusal lists.
const NAMED: usize = 5;

/// Why there is no record.
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    /// A file or a program does not read, write or start.
    #[error("{}: {source}", path.display())]
    File {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The counts of a program do not read.
    #[error("{}: {source}", path.display())]
    Counts {
        /// Their file.
        path: PathBuf,
        /// Why.
        source: CountsError,
    },
    /// The map of a program does not read.
    #[error("{}: {source}", path.display())]
    Places {
        /// The program.
        path: PathBuf,
        /// Why.
        source: PlacesError,
    },
    /// The file of a test holds something else.
    #[error("{} does not say what a test ran", .0.display())]
    Garbled(PathBuf),
    /// Some tests ran and are not among those of the folder.
    #[error("{many} tests have no record, such as {}", some.join(", "))]
    Missing {
        /// How many.
        many: usize,
        /// Some of them.
        some: Vec<String>,
    },
    /// A test ran functions of a program that is not in the list.
    #[error("{test} ran {many} functions that no program of the list holds")]
    Unknown {
        /// The test.
        test: String,
        /// How many.
        many: usize,
    },
}

/// The folder in which the programs leave their counters, `FOLDER` of `name.c`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder(pub PathBuf);

impl Folder {
    /// Runs `command`, which nextest starts for `test`, and keeps what it ran.
    pub fn run(
        &self,
        test: &Test,
        command: &[OsString],
    ) -> Result<ExitStatus, RecordError> {
        let Folder(folder) = self;
        fs::create_dir_all(folder).map_err(failed(folder))?;
        let (number, own) = self.own()?;
        // The soft limit alone: every program that the test starts inherits it.
        let ended = Command::new(LIMITS)
            .arg(format!("--msgqueue={number}:"))
            .args(command)
            .status();
        let ended = ended.map_err(failed(Path::new(LIMITS)))?;
        let mut ran = BTreeSet::new();
        for file in fs::read_dir(&own).map_err(failed(&own))? {
            let path = file.map_err(failed(&own))?.path();
            let raw = fs::read(&path).map_err(failed(&path))?;
            let counts = Counts(&raw).ran();
            ran.extend(counts.map_err(|source| RecordError::Counts { path, source })?);
        }
        let mut text = format!("{}\n", String::from(test.clone())).into_bytes();
        text.extend(ran.iter().flat_map(|name| name.to_le_bytes()));
        let kept = own.with_extension(RAN);
        fs::write(&kept, text).map_err(failed(&kept))?;
        // A program that outlives its test may still write there.
        fs::remove_dir_all(&own).ok();
        Ok(ended)
    }

    /// A folder with a number that no other test has.
    fn own(&self) -> Result<(u32, PathBuf), RecordError> {
        let Folder(folder) = self;
        let mut number = process::id() % NUMBERS;
        loop {
            let own = folder.join(number.to_string());
            let is_free = !own.with_extension(RAN).exists();
            match fs::create_dir(&own) {
                Ok(()) if is_free => return Ok((number, own)),
                Ok(()) => fs::remove_dir(&own).map_err(failed(&own))?,
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(failed(&own)(error)),
            }
            number = (number + 1) % NUMBERS;
        }
    }

    /// The record of all tests of `list` at `commit`, whose code was compiled in the folder `root`; none where one is missing.
    pub fn record(
        &self,
        list: &List,
        commit: Sha,
        root: &str,
    ) -> Result<Record, RecordError> {
        let mut places = Places::default();
        for path in list.programs() {
            let program = fs::read(&path).map_err(failed(&path))?;
            let taken = places.take(&program, root);
            taken.map_err(|source| RecordError::Places { path, source })?;
        }
        let mut numbers: HashMap<&RanFunction, u32> = HashMap::new();
        let mut functions = Vec::new();
        let mut tests: BTreeMap<Test, BTreeSet<u32>> = BTreeMap::new();
        for (test, names) in self.ran()? {
            let mut unknown = 0;
            let own = tests.entry(test.clone()).or_default();
            for name in names {
                match places.of(name) {
                    None => unknown += 1,
                    Some(None) => {}
                    Some(Some(function)) => {
                        let next = u32::try_from(functions.len()).unwrap_or(u32::MAX);
                        let number = *numbers.entry(function).or_insert(next);
                        if number == next {
                            functions.push(function.clone());
                        }
                        own.insert(number);
                    }
                }
            }
            if unknown > 0 {
                return Err(RecordError::Unknown {
                    test: test.into(),
                    many: unknown,
                });
            }
        }
        let (skipped, asked): (Vec<_>, Vec<_>) =
            list.tests().partition(|(_, ignored)| *ignored);
        let missing = asked
            .into_iter()
            .filter(|(test, _)| !tests.contains_key(test));
        let missing: Vec<String> = missing.map(|(test, _)| test.into()).collect();
        if !missing.is_empty() {
            return Err(RecordError::Missing {
                many: missing.len(),
                some: missing.into_iter().take(NAMED).collect(),
            });
        }
        Ok(Record {
            version: RECORD,
            commit,
            functions,
            tests,
            skipped: skipped.into_iter().map(|(test, _)| test).collect(),
        })
    }

    /// Each start of a test with the digests of the functions that it ran.
    fn ran(&self) -> Result<Vec<(Test, Vec<u64>)>, RecordError> {
        let Folder(folder) = self;
        let mut all = Vec::new();
        for file in fs::read_dir(folder).map_err(failed(folder))? {
            let path = file.map_err(failed(folder))?.path();
            if path.extension().is_none_or(|ending| ending != RAN) {
                continue;
            }
            let text = fs::read(&path).map_err(failed(&path))?;
            let garbled = || RecordError::Garbled(path.clone());
            let end = text.iter().position(|byte| *byte == b'\n');
            let (test, names) = end
                .and_then(|end| text.split_at_checked(end))
                .ok_or_else(garbled)?;
            let test = String::from_utf8(test.to_vec()).map_err(|_| garbled())?;
            let (names, rest) = names.get(1..).unwrap_or_default().as_chunks();
            if !rest.is_empty() {
                return Err(garbled());
            }
            let names = names.iter().map(|name| u64::from_le_bytes(*name));
            all.push((test.into(), names.collect()));
        }
        Ok(all)
    }
}

/// The refusal of the file or program at `path`.
fn failed(path: &Path) -> impl FnOnce(io::Error) -> RecordError {
    let path = path.to_owned();
    |source| RecordError::File { path, source }
}
