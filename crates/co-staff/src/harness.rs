//! The harness that runs members' sessions.

use std::{
    ffi::OsStr,
    io,
    path::PathBuf,
};

use co_adapters::Written;
use co_core::{
    Home,
    IfThere as _,
    LauncherRecord,
    Presence,
};
use co_sys::PlainFolder;
use jiff::Timestamp;

/// The launchers' folders, `~/.cache/co-harness/<member name>`, one per member in another harness.
#[derive(Clone, Debug)]
pub struct Launchers(pub PathBuf);

impl Launchers {
    /// The launchers' folders under `home`.
    pub fn of(home: &Home) -> Launchers {
        Launchers(home.launchers())
    }

    /// The member's state as `co staff list` gives it: down unless its launcher runs as the record names it; working
    /// while the CLI it started for a summon runs that turn; idle between summons. A record that does not read is no
    /// launcher, with a warning.
    pub fn state(&self, name: &str) -> Presence {
        let record = LauncherRecord::look(&self.0.join(name));
        match (record.launcher_runs(), record.busy && record.harness_runs()) {
            (true, true) => Presence::Working,
            (true, false) => Presence::Idle,
            (false, _) => Presence::Down,
        }
    }

    /// Whether the usage limit of the member's plan refuses its turns at `now`. False for a member without a launcher.
    pub fn limited(&self, name: &str, now: Timestamp) -> bool {
        let record = LauncherRecord::look(&self.0.join(name));
        record.refused_until.is_some_and(|until| now < until)
    }
}

/// Writing a file whole into a folder, the one way every start does it.
pub trait WritePlain {
    /// Writes `bytes` as `name` in this folder, whole and with `mode`. A link in the file's place is refused, and
    /// nothing is written through one, so a link cannot redirect the write. The temporary file the write renames into
    /// place is named from `name`, so the same rules that close the final file close it too.
    fn write_plain(&self, name: &OsStr, bytes: &[u8], mode: u32) -> io::Result<()>;
}

impl WritePlain for PlainFolder {
    fn write_plain(&self, name: &OsStr, bytes: &[u8], mode: u32) -> io::Result<()> {
        // Opened for the refusal of a link alone; a link gives `ELOOP`, not `if_there`'s `NotFound`.
        self.open_plain(name).if_there()?;
        let spare = format!("{}-", name.to_string_lossy());
        self.replace_as(name, &spare, bytes, mode)
    }
}

/// Laying a start's files under a CLI's home folder.
pub trait Lay {
    /// Writes each of `files` into this folder, whole and for everybody to read. Each must have a plain name; a link
    /// in a file's place is refused, and nothing is written through one, so a link cannot redirect a write to the
    /// file it names. For a start that lays its files outside the launcher's own
    /// [`Launch::write`](launcher::Launch), such as a person's `co harness cli`.
    fn lay(&self, files: &[Written]) -> io::Result<()>;
}

impl Lay for PlainFolder {
    fn lay(&self, files: &[Written]) -> io::Result<()> {
        for file in files {
            let name = file.path.as_os_str();
            if file.path.file_name() != Some(name) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{}: not a plain file name", file.path.display()),
                ));
            }
            self.write_plain(name, file.text.as_bytes(), 0o644)?;
        }
        Ok(())
    }
}

/// The check that a vendor CLI's local service refuses a call without a token before each turn.
pub mod guard;
/// A harness member's launcher: `co harness run <member>`.
pub mod launcher;
mod tokens;
