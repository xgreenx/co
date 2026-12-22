//! A process a session started, recorded by its pid and start time, so the session stops that process and no other.

use rustix::process::{Pid as RawPid, Signal, kill_process};
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use super::{Pid, ProcessStart};
use std::io;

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

    /// The record's path.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Records this process until the returned guard drops, refused while another recorded process runs. This
    /// process recorded already, as after an exec that kept its pid, holds it again.
    pub fn hold(&self) -> Result<Owned, HoldError> {
        let me = Pid::own()
            .read()
            .map(|proc| proc.start())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "this process reads as not running"))?;
        let lock = self.lock()?;
        if let Some(running) = self.running()
            && running != me.pid
        {
            return Err(HoldError::Held(running));
        }
        fs::write(&self.0, serde_json::to_vec(&me).map_err(io::Error::from)?)?;
        drop(lock);
        Ok(Owned { own: self.clone(), me })
    }

    /// Sends SIGTERM to the recorded process while it is still the one recorded: its pid, or none when none runs.
    /// The record goes either way.
    pub fn stop(&self) -> io::Result<Option<Pid>> {
        let lock = self.lock()?;
        let pid = self.running();
        match fs::remove_file(&self.0) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        drop(lock);
        if let Some(pid) = pid {
            // The pid runs with the start time recorded.
            let target = RawPid::from_raw(pid.0).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
            kill_process(target, Signal::TERM)?;
        }
        Ok(pid)
    }

    /// Whether the recorded process runs.
    pub fn runs(&self) -> bool {
        self.running().is_some()
    }

    fn running(&self) -> Option<Pid> {
        self.recorded().filter(ProcessStart::runs).map(|recorded| recorded.pid)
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

    fn recorded(&self) -> Option<ProcessStart> {
        serde_json::from_slice(&fs::read(&self.0).ok()?).ok()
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
        if self.own.recorded().as_ref() == Some(&self.me)
            && let Err(e) = fs::remove_file(&self.own.0)
            && e.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.own.0.display(), error = %e, "the process record stays");
        }
        drop(lock);
    }
}
