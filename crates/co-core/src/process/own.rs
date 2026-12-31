//! A process a session started, recorded by its pid and start time, so the session stops that process and no other.

use rustix::process::{
    Pid as RawPid,
    Signal,
    kill_process,
};
use std::{
    fs::{
        self,
        File,
    },
    io,
    path::PathBuf,
};

use super::{
    Pid,
    ProcessStart,
};
use crate::{
    IfThere as _,
    Replace as _,
};

/// The record of a process a session started, at `path`: every session runs as one system user, so a name or
/// pattern matches every session's processes. A pid the kernel gave to a later process has another start time and
/// is never signalled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own(PathBuf);

/// Why [`Own::hold`] recorded nothing.
#[derive(Debug, thiserror::Error)]
pub enum HoldError {
    /// Another process is recorded there and still runs: its pid.
    #[error("pid {} already holds it", .0.0)]
    Held(Pid),
    /// The record or its lock could not be read or written.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// This process recorded at an [`Own`]'s path while it lives: dropping it removes the record if it is still this
/// process's.
#[derive(Debug)]
#[must_use = "the record goes when this is dropped"]
pub struct Owned {
    own: Own,
    me: ProcessStart,
}

impl Own {
    /// The record at `path`.
    pub fn new(path: impl Into<PathBuf>) -> Own {
        Own(path.into())
    }

    /// Records this process until the returned guard drops, refused while another recorded process runs. This
    /// process recorded already, as after an exec that kept its pid, holds it again. A record that does not read is an
    /// error: the process it named may still run.
    pub fn hold(&self) -> Result<Owned, HoldError> {
        let me = Pid::own().read().map(|proc| proc.start()).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "this process reads as not running")
        })?;
        let lock = self.lock()?;
        if let Some(running) = self.running()?
            && running != me.pid
        {
            return Err(HoldError::Held(running));
        }
        self.0
            .replace_with(&serde_json::to_vec(&me).map_err(io::Error::from)?)?;
        drop(lock);
        Ok(Owned {
            own: self.clone(),
            me,
        })
    }

    /// Sends SIGTERM to the recorded process while it is still the one recorded: its pid, or none when none runs.
    /// The record goes either way, but for one that does not read: it stays, and the error names it.
    pub fn stop(&self) -> io::Result<Option<Pid>> {
        let lock = self.lock()?;
        let pid = self.running()?;
        fs::remove_file(&self.0).if_there()?;
        drop(lock);
        if let Some(pid) = pid {
            // The pid runs with the start time recorded.
            let target = RawPid::from_raw(pid.0)
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
            kill_process(target, Signal::TERM)?;
        }
        Ok(pid)
    }

    /// The pid of the process recorded, while it runs; none when none does.
    pub fn running(&self) -> io::Result<Option<Pid>> {
        let recorded = self.recorded()?.filter(ProcessStart::runs);
        Ok(recorded.map(|recorded| recorded.pid))
    }

    /// The lock every change of the record takes, a file beside it: a hold and a stop each read the record and then
    /// write or remove it.
    fn lock(&self) -> io::Result<File> {
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.0.with_extension("lock"))?;
        file.lock()?;
        Ok(file)
    }

    /// The process recorded; none where there is no record.
    fn recorded(&self) -> io::Result<Option<ProcessStart>> {
        let unread = |e: io::Error| {
            let path = self.0.display();
            io::Error::new(
                e.kind(),
                format!(
                    "the record {path} does not read ({e}): end the process it named, if it runs, and remove the file"
                ),
            )
        };
        let Some(record) = fs::read(&self.0).if_there().map_err(unread)? else {
            return Ok(None);
        };
        serde_json::from_slice(&record)
            .map(Some)
            .map_err(|e| unread(e.into()))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        let lock = match self.own.lock() {
            Ok(lock) => lock,
            Err(e) => {
                tracing::warn!(path = %self.own.0.display(), error = %e, "the process record stays: no lock");
                return;
            }
        };
        let removed = match self.own.recorded() {
            Ok(recorded) if recorded.as_ref() == Some(&self.me) => {
                fs::remove_file(&self.own.0).if_there().map(drop)
            }
            Ok(_) => Ok(()),
            Err(e) => Err(e),
        };
        if let Err(e) = removed {
            tracing::warn!(path = %self.own.0.display(), error = %e, "the process record stays");
        }
        drop(lock);
    }
}
