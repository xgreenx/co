//! The files a member sends the owner with an answer or a note: taken from the member's own work folder alone, and
//! handed to the daemon, which stores them before the text names them.

use std::{
    io,
    os::unix::fs::MetadataExt as _,
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::{
    Refusal,
    daemon::{
        Daemon,
        ask,
    },
};
use co_messages::{
    files::{
        Attached,
        Handing,
        LARGEST,
        MOST,
    },
    word::TakeFileRoute,
};
use co_sys::{
    Bytes,
    OpenedFile as _,
    PlainFile as _,
};
use rustix::io::Errno;

use super::ANSWER;

/// Where a member's files come from and where they go.
pub struct Outbox {
    /// The member's own work folder.
    pub folder: PathBuf,
    /// Where the daemon takes them from.
    pub handing: Handing,
}

impl Outbox {
    /// Has the daemon store the files at `paths`, each where one more has room.
    pub fn store_all(
        &self,
        paths: &[PathBuf],
        daemon: &dyn Daemon,
    ) -> Result<Vec<Attached>, Refusal> {
        if paths.len() > MOST {
            return Err(Refusal::new(format!(
                "at most {MOST} files go with one text"
            )));
        }
        paths.iter().map(|path| self.store(path, daemon)).collect()
    }

    /// Has the daemon store the file at `path`. What is checked is the file as opened: a path may lead elsewhere a moment later.
    /// Refused outside the member's folder, below a name that begins with a dot, where credentials lie, and for a file
    /// with a second name, which may be one of those.
    pub fn store(&self, path: &Path, daemon: &dyn Daemon) -> Result<Attached, Refusal> {
        let named = path.display();
        let unread = |error: io::Error| match Errno::from_io_error(&error) {
            Some(Errno::LOOP) => {
                Refusal::new(format!("{named} is a link: name the file itself"))
            }
            _ => Refusal::new(format!("cannot read {named}: {error}")),
        };
        let file = path
            .open_plain()
            .map_err(unread)?
            .ok_or_else(|| Refusal::new(format!("{named} is no regular file")))?;
        let found = file.metadata().map_err(unread)?;
        if found.nlink() > 1 {
            return Err(Refusal::new(format!(
                "{named} has a second name on this disk: send a copy of it"
            )));
        }
        if found.len() > LARGEST {
            return Err(Refusal::new(format!(
                "{named} has more than {}",
                Bytes(LARGEST)
            )));
        }
        let lies = file.real_path().map_err(unread)?;
        let own = self.folder.canonicalize().map_err(unread)?;
        let below = lies.strip_prefix(&own).map_err(|_| {
            Refusal::new(format!(
                "{named} is not in {}: a file goes out from there, so copy it",
                self.folder.display()
            ))
        })?;
        let dotted =
            |part: Component<'_>| part.as_os_str().as_encoded_bytes().starts_with(b".");
        if below.components().any(dotted) {
            return Err(Refusal::new(format!(
                "{named} lies below a name that begins with a dot, and nothing there goes out"
            )));
        }
        let name = below
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let laid = self.handing.lay(file).map_err(|error| {
            Refusal::new(format!("cannot hand {named} over: {error}"))
        })?;
        let stored = ask::<TakeFileRoute>(daemon, &laid.name, ANSWER)?.ok_or_else(|| {
            Refusal::new("no room for a file now: files that no text names go after a day, or the disk is full")
        })?;
        Ok(stored.named(name))
    }
}
