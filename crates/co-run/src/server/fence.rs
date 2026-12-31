//! The fence around a command. Every folder is built at one path, so what one has built counts in its copies. A `/tmp` of its
//! own, in memory, and all of its processes go with the run. It can neither write its limits nor reach the systemd manager, which
//! would start a program outside.

use std::{
    ffi::OsString,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read,
    },
    os::unix::process::ExitStatusExt as _,
    process::{
        Command,
        Stdio,
    },
    sync::{
        Arc,
        Mutex,
    },
    thread,
};

use co_core::{
    Exited,
    StartsAlone as _,
    Whole as _,
};

use super::{
    Memory,
    Server,
    ServerError,
    place::Place,
};
use crate::away::Fate;

/// Where the files of each run stand, below the home folder.
const CHECKOUT: &str = "checkout";
/// What of the home folder a run reads and never writes: the programs that the lints start, and what they read of a commit.
const KEPT: [&str; 2] = [PROGRAMS, ANSWERS];
/// The programs of `co`, each in a folder named by its commit.
const PROGRAMS: &str = "programs";
/// What was read, by repository and commit.
pub(crate) const ANSWERS: &str = "answers";

/// The fence of one run.
pub(crate) struct Fence<'a> {
    pub(crate) server: &'a Server,
    pub(crate) place: &'a Place,
}

impl Fence<'_> {
    /// Makes the folders that it opens, where one is missing.
    pub(crate) fn made(&self) -> Result<(), ServerError> {
        for name in KEPT.into_iter().chain([CHECKOUT]) {
            let folder = self.server.home.join(name);
            fs::create_dir_all(&folder).map_err(ServerError::at(&folder))?;
        }
        Ok(())
    }

    /// `words` within it, where `more` are further words of the fence's own.
    pub(crate) fn around(&self, more: &[OsString], words: &[String]) -> Command {
        let home = &self.server.home;
        let at = home.join(CHECKOUT);
        let mut command = Command::new(&self.server.fence);
        command
            .args(["--dev-bind", "/", "/", "--bind"])
            .args([&self.place.top, &at])
            .args(["--tmpfs", "/tmp", "--proc", "/proc"])
            .args(["--ro-bind", "/sys", "/sys", "--tmpfs", "/run/user"]);
        for kept in KEPT.map(|kept| home.join(kept)) {
            command.arg("--ro-bind").args([&kept, &kept]);
        }
        command
            .args(more)
            .args(["--unsetenv", "XDG_RUNTIME_DIR"])
            .args(["--unsetenv", "DBUS_SESSION_BUS_ADDRESS"])
            .args(["--unshare-pid", "--die-with-parent"])
            .arg("--chdir")
            .arg(&at)
            .args(["--setenv", "MADE"])
            .arg(&self.place.made)
            // `nextest.sh` asks this program which tests a run keeps to.
            .args(["--setenv", "CO_PROGRAM"])
            .arg(self.server.program.join("co"))
            .args(["--setenv", "GIT_DISCOVERY_ACROSS_FILESYSTEM", "1", "--"])
            .args(words);
        command
    }
}

impl Server {
    /// Runs `command` to its end, or to that of its time or of `input`, and gives the exit code for the caller, who hears both of
    /// its outputs by `output`.
    pub(crate) fn runs(
        &self,
        mut command: Command,
        output: &File,
        mut input: impl Read + Send + 'static,
    ) -> Result<Fate, ServerError> {
        let hears = || {
            let output = output.try_clone().map(Stdio::from);
            output.map_err(ServerError::Caller)
        };
        let (output, errors) = (hears()?, hears()?);
        let before = Memory::of(&self.events);
        let child = command
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(errors)
            .start_alone()
            .map_err(ServerError::Fence)?;
        let exited = Exited::watch(&child);
        let child = Arc::new(Mutex::new(child));
        let ends = Arc::clone(&child);
        thread::spawn(move || {
            // Nothing more is said by it: its end says that the caller is gone.
            let _ = io::copy(&mut input, &mut io::sink());
            // One that ended already is no fault.
            let _ = ends.lock().whole().kill();
        });
        let late = match exited.within(self.longest) {
            Ok(ended) => {
                ended.map_err(ServerError::Fence)?;
                false
            }
            Err(_) => {
                child.lock().whole().kill().map_err(ServerError::Fence)?;
                true
            }
        };
        let status = child.lock().whole().wait().map_err(ServerError::Fence)?;
        // As a shell gives the code of a program that a signal ended.
        let code = status.code().or(status.signal().map(|signal| 128 + signal));
        let code = code.and_then(|code| u8::try_from(code).ok());
        Ok(before.judges(code.unwrap_or(u8::MAX), late, &self.events))
    }
}
