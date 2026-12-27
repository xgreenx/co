//! A log of JSON lines that is this user's alone to read, such as the owner's words.

use std::{
    fs::{
        File,
        OpenOptions,
    },
    io::{
        self,
        Read as _,
        Write as _,
    },
    os::unix::fs::OpenOptionsExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_sys::OwnFolder as _;
use serde::Serialize;
use thiserror::Error;

/// A log that could not be read or written.
#[derive(Debug, Error)]
#[error("{path}: {source}")]
pub struct OwnLinesError {
    path: PathBuf,
    source: io::Error,
}

/// The file, open to append.
#[derive(Debug)]
pub struct OwnLines {
    path: PathBuf,
    file: File,
    end: u64,
}

impl OwnLines {
    /// The log `name` in `folder`, both made where they are missing, and its lines. A last line without its end, which
    /// the daemon was writing when it stopped and never answered, is cut off.
    pub fn open(folder: &Path, name: &str) -> Result<(OwnLines, Vec<u8>), OwnLinesError> {
        let path = folder.join(name);
        let read = || {
            folder.make_own()?;
            let mut file = OpenOptions::new()
                .read(true)
                .append(true)
                .create(true)
                .mode(0o600)
                .open(&path)?;
            let mut text = Vec::new();
            file.read_to_end(&mut text)?;
            let whole = text
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(0, |last| last + 1);
            if whole < text.len() {
                let bytes = text.len() - whole;
                tracing::warn!(path = %path.display(), bytes, "a line cut short as the daemon stopped is dropped");
                file.set_len(whole as u64)?;
                text.truncate(whole);
            }
            Ok((file, text))
        };
        match read() {
            Ok((file, text)) => {
                let end = text.len() as u64;
                Ok((OwnLines { path, file, end }, text))
            }
            Err(source) => Err(OwnLinesError { path, source }),
        }
    }

    /// Its file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// How long the file is by what was read and written here.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// How long the file is on the disk.
    pub fn on_disk(&self) -> Result<u64, OwnLinesError> {
        self.file
            .metadata()
            .map(|file| file.len())
            .map_err(|source| self.error(source))
    }

    /// Writes `line` as the last one, on disk before it returns. A write that fails is cut off again.
    pub fn add(&mut self, line: &impl Serialize) -> Result<(), OwnLinesError> {
        let mut text =
            serde_json::to_vec(line).map_err(|source| self.error(source.into()))?;
        text.push(b'\n');
        if let Err(source) = self
            .file
            .write_all(&text)
            .and_then(|()| self.file.sync_all())
        {
            // A cut that fails leaves the file longer than `end`.
            if let Err(error) = self.file.set_len(self.end) {
                tracing::warn!(path = %self.path.display(), %error, "a failed write could not be cut off");
            }
            return Err(self.error(source));
        }
        self.end += text.len() as u64;
        Ok(())
    }

    /// `source`, met at this log.
    pub fn error(&self, source: io::Error) -> OwnLinesError {
        OwnLinesError {
            path: self.path.clone(),
            source,
        }
    }
}
