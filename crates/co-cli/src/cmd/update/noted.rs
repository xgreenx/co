//! The settings a long-running job read, written down as it reads them, so an update starts anew only the jobs whose
//! files changed.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::Mutex,
};

use co_core::{
    IfThere as _,
    Realpath as _,
    Replace as _,
    Seen,
    Whole as _,
    listen,
};
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

/// The notes of this process, once a job names their file: every read of a setting in the process reaches them.
static NOTES: Mutex<Option<Noted>> = Mutex::new(None);

/// What a job found where it looked for a setting.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Found {
    /// No file stood there.
    Missing,
    /// A file stood there; only that it stood was read.
    There,
    /// The file's text, by its SHA-256 in hex.
    Text(String),
}

impl Found {
    /// The text read, by its digest.
    pub fn text(text: impl AsRef<[u8]>) -> Found {
        Found::Text(hex::encode(Sha256::digest(text)))
    }

    /// What a read of `path` from the disk finds now, as [`Found::of`] says it.
    pub fn again(&self, path: &Path) -> io::Result<Found> {
        match std::fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Found::Missing),
            Err(e) => Err(e),
            Ok(text) => Ok(self.of(Some(text))),
        }
    }

    /// `text`, or no file, as a note of `self`'s kind says it: one that only saw a file stand is answered by whether
    /// one stands.
    pub fn of(&self, text: Option<Vec<u8>>) -> Found {
        match (self, text) {
            (_, None) => Found::Missing,
            (Found::There, Some(_)) => Found::There,
            (_, Some(text)) => Found::text(text),
        }
    }
}

/// The settings a job read since its start, each by the path it read and what it found there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Noted {
    /// The note's own file; it is not written into the note.
    #[serde(skip)]
    file: PathBuf,
    /// Files read from the disk, each with every find since the start: a job may hold what it read first.
    pub disk: BTreeMap<PathBuf, BTreeSet<Found>>,
    /// Files read as origin's main holds them, each by the path it has in the checkout.
    pub main: BTreeMap<PathBuf, BTreeSet<Found>>,
}

/// Where a setting was read from.
#[derive(Clone, Copy, Debug)]
pub enum Source {
    /// The disk.
    Disk,
    /// Origin's main.
    Main,
}

impl From<Seen<'_>> for Found {
    fn from(seen: Seen<'_>) -> Found {
        match seen {
            Seen::Text(text) | Seen::Main(text) => Found::text(text),
            Seen::Stands => Found::There,
            Seen::Missing => Found::Missing,
        }
    }
}

impl Noted {
    /// Notes written to `file`, empty until a setting is read.
    pub fn new(file: PathBuf) -> Noted {
        Noted {
            file,
            ..Noted::default()
        }
    }

    /// Starts the notes of this process in `file`, empty, in place of any before: every setting read after this is
    /// written there as it is read.
    pub fn begin(file: PathBuf) -> io::Result<()> {
        let noted = Noted::new(file);
        noted.write()?;
        *NOTES.lock().whole() = Some(noted);
        listen(Noted::read);
        Ok(())
    }

    /// Writes to `file` what stands at `paths` on the disk, in place of any notes before: for a job that is about to start,
    /// reads these alone and can write no notes itself.
    pub fn ahead(
        file: PathBuf,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> io::Result<()> {
        let mut noted = Noted::new(file);
        for path in paths {
            let found = Found::Missing.of(std::fs::read(&path).if_there()?);
            noted.disk.insert(path, [found].into());
        }
        noted.write()
    }

    /// Notes in the notes of this process that a read of `path` from `source` found `seen`. Nothing happens before a job
    /// began its notes; notes that cannot be written are logged, and the update starts that job anew.
    fn read(path: &Path, seen: Seen<'_>) {
        let source = match seen {
            Seen::Main(_) => Source::Main,
            Seen::Text(_) | Seen::Stands | Seen::Missing => Source::Disk,
        };
        let mut notes = NOTES.lock().whole();
        let Some(noted) = notes.as_mut() else {
            return;
        };
        if let Err(error) = noted.note(source, path, seen.into()) {
            tracing::warn!(file = %noted.file.display(), %error, "co: the settings read are not written down");
        }
    }

    /// Notes that `found` stood at `path` in `source`, beside what was found there before, and writes the notes again
    /// where that is new. A file outside the checkout is no setting of the job: it checks a commit's settings in a folder
    /// that goes away, which would read as a change.
    pub fn note(&mut self, source: Source, path: &Path, found: Found) -> io::Result<()> {
        let read = match source {
            Source::Disk => &self.disk,
            Source::Main => &self.main,
        };
        if read.get(path).is_some_and(|finds| finds.contains(&found))
            || !self.is_own(path)
        {
            return Ok(());
        }
        let read = match source {
            Source::Disk => &mut self.disk,
            Source::Main => &mut self.main,
        };
        read.entry(path.to_owned()).or_default().insert(found);
        self.write()
    }

    /// Whether `path` lies in the checkout whose `bin` holds these notes, however either is written. A setting that is
    /// itself a link lies where the link does.
    fn is_own(&self, path: &Path) -> bool {
        let folder = |path: &Path| path.parent().map(Path::realpath);
        let checkout =
            folder(&self.file).and_then(|bin| bin.parent().map(Path::to_owned));
        checkout.is_some_and(|checkout| {
            folder(path).is_some_and(|folder| folder.starts_with(checkout))
        })
    }

    /// Reads the notes in `file`; none where there are none or they do not read.
    pub fn of(file: &Path) -> Option<Noted> {
        let text = std::fs::read(file).ok()?;
        serde_json::from_slice(&text).ok()
    }

    /// Writes the notes to their file whole.
    pub fn write(&self) -> io::Result<()> {
        let text = serde_json::to_vec(self).map_err(io::Error::other)?;
        self.file.as_path().replace_with(&text)
    }
}
