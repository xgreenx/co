//! The files that members' commands hand to the daemon: each laid whole in a folder of the members, from where the daemon
//! takes its own copy.

use std::{
    ffi::OsString,
    fs::{
        File,
        OpenOptions,
    },
    io::{
        self,
        Read,
        Write as _,
    },
    os::unix::fs::{
        MetadataExt as _,
        OpenOptionsExt as _,
    },
    path::PathBuf,
};

use co_core::{
    Hex as _,
    Home,
    IfThere as _,
    checked_text,
    daemon::StoreId,
};
use co_sys::{
    OwnFolder as _,
    PlainFolder,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    Files,
    HALF,
    LARGEST,
    Part,
    Stored,
};
use crate::door::Random as _;

/// What names a file that was laid: chance alone, so it leads to no other file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LaidName(String);

/// A text that names no laid file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("not a laid file's name: 32 digits of 0 to 9 and a to f")]
pub struct NotALaidName;

impl LaidName {
    /// How many hex digits it has.
    const DIGITS: usize = 32;

    fn new() -> io::Result<LaidName> {
        <[u8; 16]>::random().map(|chance| LaidName(hex::encode(chance)))
    }
}

checked_text!(
    LaidName,
    |text| text.len() == LaidName::DIGITS && text.is_hex(),
    NotALaidName,
    |_| NotALaidName
);

/// The folder in which files are handed over.
#[derive(Clone, Debug)]
pub struct Handing {
    /// The folder of what co keeps, which no member's command changes.
    state: PathBuf,
    /// Where in it this one lies, in the folder of what members' commands keep.
    part: PathBuf,
}

/// A file that waits to be taken. Dropped, it is gone.
pub struct Laid {
    /// Its name.
    pub name: LaidName,
    _part: Part,
}

impl Handing {
    /// The one for the store `id`.
    pub fn of(home: &Home, id: &StoreId) -> Handing {
        let (state, members) = (home.state(), home.members_dir(id));
        // The daemon refuses to open a part that is a whole path.
        let part = members
            .strip_prefix(&state)
            .unwrap_or(&members)
            .join("files");
        Handing { state, part }
    }

    /// Lays what `from` still reads, up to one byte past the most a file may have, which refuses it once it is taken.
    pub fn lay(&self, from: impl Read) -> io::Result<Laid> {
        self.folder().make_own()?;
        let name = LaidName::new()?;
        let path = self.path(&name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let part = Part(path);
        io::copy(&mut from.take(LARGEST + 1), &mut file)?;
        file.flush()?;
        Ok(Laid { name, _part: part })
    }

    /// Copies the file of this name into `files`.
    pub(crate) fn take(&self, name: &LaidName, files: &Files) -> io::Result<Stored> {
        let mut laid = self.opened(name)?;
        let mut incoming = files.receive()?;
        io::copy(&mut laid, &mut incoming)?;
        incoming.keep()
    }

    /// The folder as it stands now, no part of its path below co's state a link.
    fn held(&self) -> io::Result<PlainFolder> {
        PlainFolder::below(&self.state, &self.part)
    }

    /// The file as it was laid: no link, and no other file's second name.
    fn opened(&self, name: &LaidName) -> io::Result<File> {
        let file = self.held()?.open_plain(name.to_string().as_ref())?;
        let file = file.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "no regular file was laid")
        })?;
        match file.metadata()?.nlink() {
            0 | 1 => Ok(file),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "what was laid has a second name",
            )),
        }
    }

    /// Deletes what was laid more than an hour ago, which the command that laid it left.
    pub(crate) fn tidy(&self, now: Timestamp) -> io::Result<()> {
        let Some(folder) = self.held().if_there()? else {
            return Ok(());
        };
        let laid = |name: &OsString| {
            name.to_str()
                .is_some_and(|name| name.parse::<LaidName>().is_ok())
        };
        for name in folder.names()?.into_iter().filter(laid) {
            // A command that ends meanwhile takes its file with it.
            let Some(written) = folder.written(&name).if_there()?.flatten() else {
                continue;
            };
            let written = Timestamp::try_from(written).map_err(io::Error::other)?;
            if now.duration_since(written) >= HALF {
                folder.remove(&name).if_there()?;
            }
        }
        Ok(())
    }

    fn folder(&self) -> PathBuf {
        self.state.join(&self.part)
    }

    fn path(&self, name: &LaidName) -> PathBuf {
        self.folder().join(name.to_string())
    }
}
