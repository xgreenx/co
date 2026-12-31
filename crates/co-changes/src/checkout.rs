//! A checkout of the repository: its files, and the programs that run in it.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    string::FromUtf8Error,
};

use thiserror::Error;
use toml::de::Error as TomlError;

use crate::{
    log::{
        LINE_ENDS,
        Log,
    },
    notes::{
        Note,
        Section,
    },
};

/// The file that tells the changes of each version.
pub(crate) const LOG: &str = "CHANGELOG.md";

/// Why the changes do not read, or what failed on the way to a number.
#[derive(Debug, Error)]
pub enum Refused {
    /// No folder from here up holds the changelog.
    #[error("no {LOG} in {} or a folder above it", .0.display())]
    NoCheckout(PathBuf),
    /// A file or folder that can't be read or written.
    #[error("{}: {source}", .path.display())]
    File {
        /// Which one.
        path: PathBuf,
        /// What the system says.
        source: io::Error,
    },
    /// A note of another name.
    #[error(
        "changes/{0}: name it <what>.<section>.md, the section one of {names}",
        names = Section::ALL.map(Section::name).join(", ")
    )]
    Name(String),
    /// A link, a folder or another thing that is no file.
    #[error("changes/{0}: it is no file of its own")]
    NoFile(String),
    /// A note that holds something else than list items.
    #[error(
        "changes/{0}: write list items, `- ` before each and two spaces before what follows"
    )]
    Shape(String),
    /// A changelog without a heading.
    #[error("{LOG} has no version")]
    NoVersions,
    /// An item of the open part that belongs to no section.
    #[error("{LOG}: an item stands above the first section of the open part")]
    Above,
    /// A section that stands twice in the open part.
    #[error("{LOG}: the open part has {} twice: join the two", .0.title())]
    Twice(Section),
    /// A line that a change adds to the changelog itself.
    #[error("{LOG}: give this a file in changes/ (see README.md): {0}")]
    Added(String),
    /// A word that is no number of a version.
    #[error("no version: {0}")]
    NoVersion(String),
    /// A version that the changelog tells already.
    #[error("{LOG} has a part {0} already")]
    Told(String),
    /// A cut with no change to tell.
    #[error("nothing has changed since the last version")]
    Nothing,
    /// A program that ended with an error.
    #[error("`{command}` failed: {said}")]
    Failed {
        /// Its first words.
        command: String,
        /// What it wrote on standard error.
        said: String,
    },
    /// A program that did not start.
    #[error("`{command}` did not start: {source}")]
    Unstarted {
        /// Its first words.
        command: String,
        /// What the system says.
        source: io::Error,
    },
    /// A program that printed something else than text.
    #[error("`{command}` printed no text: {source}")]
    NoText {
        /// Its first words.
        command: String,
        /// Where the text ends.
        source: FromUtf8Error,
    },
    /// GitHub's list of requests in another shape.
    #[error("the list of open requests does not read: {0}")]
    Requests(#[from] serde_json::Error),
    /// A manifest without a version, or that is no TOML.
    #[error("{file} at {rev} does not read: {source}")]
    Manifest {
        /// Which file.
        file: &'static str,
        /// At which commit.
        rev: String,
        /// What is wrong with it.
        source: Box<TomlError>,
    },
    /// The old number stands in a file at no place, or at several.
    #[error("'{}' stands {times} times, not once", .line.replace('\n', "\\n"))]
    Places {
        /// The lines that hold it.
        line: String,
        /// How often they stand there.
        times: usize,
    },
    /// A branch of a number whose commit names no state that served.
    #[error("the branch {0} names no state: delete it and call this again")]
    NoState(String),
}

/// A checkout of the repository.
#[derive(Clone, Debug)]
pub struct Checkout {
    root: PathBuf,
}

impl Checkout {
    /// The checkout whose files begin at `root`.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The checkout that `folder` lies in.
    pub fn around(folder: &Path) -> Result<Self, Refused> {
        folder
            .ancestors()
            .find(|above| above.join(LOG).is_file())
            .map(Self::at)
            .ok_or_else(|| Refused::NoCheckout(folder.into()))
    }

    /// The next version's part of the changelog.
    pub fn part(&self) -> Result<String, Refused> {
        let notes = self.notes()?;
        self.log()?.part(&notes)
    }

    /// The newest version's part of the changelog, as long as the text of a release may be. One that is longer ends after
    /// an item, with the link `whole` to the changelog.
    pub fn told(&self, whole: &str) -> Result<String, Refused> {
        Ok(self.log()?.told(whole))
    }

    /// Refuses a line under the changelog's open part that `rev` has not.
    pub fn check(&self, rev: &str) -> Result<(), Refused> {
        self.notes()?;
        let log = self.log()?;
        let old: Log = self
            .ran("git", &["show", &format!("{rev}:{LOG}")])?
            .parse()?;
        let old: Vec<_> = old.open.split(LINE_ENDS).collect();
        let added = log
            .open
            .split(LINE_ENDS)
            .find(|line| !line.is_empty() && !old.contains(line));
        added.map_or(Ok(()), |line| {
            Err(Refused::Added(line.chars().take(100).collect()))
        })
    }

    /// Writes the next version's part into the changelog under the number `version` and deletes the notes.
    pub fn cut(&self, version: &str) -> Result<(), Refused> {
        let notes = self.notes()?;
        let log = self.log()?;
        self.write(LOG, &log.cut(version, &notes)?)?;
        for note in notes {
            fs::remove_file(&note.path).map_err(|source| Refused::File {
                path: note.path,
                source,
            })?;
        }
        Ok(())
    }

    fn log(&self) -> Result<Log, Refused> {
        self.read(LOG)?.parse()
    }

    /// The notes by name. Git keeps no empty folder, so there is none after a cut.
    fn notes(&self) -> Result<Vec<Note>, Refused> {
        let folder = self.root.join("changes");
        let failed = |source| Refused::File {
            path: folder.clone(),
            source,
        };
        let entries = match fs::read_dir(&folder) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries.map_err(failed)?,
        };
        let mut names = Vec::new();
        for entry in entries {
            let name = entry.map_err(failed)?.file_name();
            if !name.as_encoded_bytes().starts_with(b".") {
                names.push(name);
            }
        }
        names.sort();
        names
            .into_iter()
            .map(|name| Note::read(folder.join(name)))
            .collect()
    }

    /// The text of `file`.
    pub(crate) fn read(&self, file: &str) -> Result<String, Refused> {
        let path = self.root.join(file);
        fs::read_to_string(&path)
            .map(unix)
            .map_err(|source| Refused::File { path, source })
    }

    pub(crate) fn write(&self, file: &str, text: &str) -> Result<(), Refused> {
        let path = self.root.join(file);
        fs::write(&path, text).map_err(|source| Refused::File { path, source })
    }

    /// What `program` prints, started in this checkout.
    pub(crate) fn ran(&self, program: &str, args: &[&str]) -> Result<String, Refused> {
        let words = [program].into_iter().chain(args.iter().copied());
        let command = words.take(3).collect::<Vec<_>>().join(" ");
        let done = match Command::new(program)
            .args(args)
            .current_dir(&self.root)
            .output()
        {
            Ok(done) => done,
            Err(source) => return Err(Refused::Unstarted { command, source }),
        };
        if !done.status.success() {
            let said = String::from_utf8_lossy(&done.stderr).trim().to_owned();
            return Err(Refused::Failed { command, said });
        }
        String::from_utf8(done.stdout)
            .map(unix)
            .map_err(|source| Refused::NoText { command, source })
    }
}

/// `text` with each line ended as Unix ends it.
pub(crate) fn unix(text: String) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text
    }
}
