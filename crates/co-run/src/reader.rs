//! The command that waits for the end of a run to print it, so that no message has to tell that end too.

use std::{
    fs::{
        self,
        File,
        TryLockError,
    },
    io,
};

use co_core::IfThere as _;

use crate::runs::{
    Runs,
    RunsError,
};

/// The file that a waiting command keeps locked.
pub(crate) const READS: &str = "reads";
/// The name of that file once the end was printed.
pub(crate) const PRINTED: &str = "printed";

/// A command that waits for the end of a run. Its lock goes with its process, so an end that it did not print is told by a
/// message.
#[derive(Debug)]
#[must_use = "the end is told by a message once this is dropped"]
pub struct Reader {
    runs: Runs,
    id: u64,
    _lock: File,
}

/// Who reads the end of a run where it was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Nobody: a message tells it.
    Nobody,
    /// A command waits to print it.
    Waits,
    /// A command printed it.
    Printed,
}

impl Runs {
    /// A place among the commands that wait for the end of run `id`.
    pub fn reader(&self, id: u64) -> Result<Reader, RunsError> {
        let path = self.file(id, READS);
        let lock = Runs::own(&path)?;
        lock.lock_shared().map_err(RunsError::io(&path))?;
        Ok(Reader {
            runs: self.clone(),
            id,
            _lock: lock,
        })
    }

    /// Who reads the end of run `id` where it was started.
    pub fn reading(&self, id: u64) -> Result<Reading, RunsError> {
        let path = self.file(id, READS);
        // It is looked at first: a command that ends after this look has given it its other name before.
        if let Some(file) = File::open(&path).if_there().map_err(RunsError::io(&path))? {
            match file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Ok(Reading::Waits),
                Err(TryLockError::Error(source)) => {
                    return Err(RunsError::io(&path)(source))
                }
            }
        }
        let printed = self.file(id, PRINTED);
        match printed.try_exists().map_err(RunsError::io(&printed))? {
            true => Ok(Reading::Printed),
            false => Ok(Reading::Nobody),
        }
    }
}

impl Reader {
    /// Says that the end was printed. Another command that waited for the same run may have said it before.
    pub fn printed(self) -> Result<(), RunsError> {
        let path = self.runs.file(self.id, READS);
        fs::rename(&path, self.runs.file(self.id, PRINTED))
            .or_else(|error| match error.kind() {
                io::ErrorKind::NotFound => Ok(()),
                _ => Err(error),
            })
            .map_err(RunsError::io(&path))
    }
}
