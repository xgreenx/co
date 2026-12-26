//! A program that the daemon starts and that outlives it.

use std::fs::{self, File};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::{io, thread};

/// Starts a process in a group of its own, which the daemon's end does not reach.
pub trait Apart {
    /// Starts this one, what it says in `log`, and calls `ended` once it ended.
    fn start_apart(&mut self, log: &Path, ended: impl FnOnce() + Send + 'static) -> io::Result<()>;
}

impl Apart for Process {
    fn start_apart(&mut self, log: &Path, ended: impl FnOnce() + Send + 'static) -> io::Result<()> {
        if let Some(folder) = log.parent() {
            fs::create_dir_all(folder)?;
        }
        let says = File::create(log)?;
        let mut child = self
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(says.try_clone()?)
            .stderr(says)
            .spawn()?;
        // Read once it ends, so that it leaves no dead entry while the daemon lives.
        thread::Builder::new()
            .name("a program apart".to_owned())
            .spawn(move || {
                child.wait().ok();
                ended();
            })
            .map(drop)
    }
}
