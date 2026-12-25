//! The files a member sends the owner with an answer or a note: taken from the member's own work folder alone, and
//! stored before the text names them.

use std::fs;
use std::io::{self, Read as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

use co_core::daemon::{Daemon, ask};
use co_core::{Approvals, Refusal};
use co_messages::files::{Attached, FileKind, Files, LARGEST, MOST};
use co_messages::word::AnswerRoomRoute;
use co_sys::{Bytes, OpenedFile as _, PlainFile as _};
use rustix::io::Errno;

use super::ANSWER;

/// Where a member's files come from and where they go.
pub struct Outbox {
    /// The member's own work folder.
    pub folder: PathBuf,
    /// The files of the owner's page.
    pub files: Files,
}

impl Outbox {
    /// Stores the files at `paths`, each once the daemon says that one more has room.
    pub fn store_all(&self, paths: &[PathBuf], daemon: &dyn Daemon) -> Result<Vec<Attached>, Refusal> {
        if paths.len() > MOST {
            return Err(Refusal::new(format!("at most {MOST} files go with one text")));
        }
        let store = |path: &PathBuf| match ask::<AnswerRoomRoute>(daemon, &(), ANSWER)? {
            true => self.store(path),
            false => Err(Refusal::new(
                "no room for a file now: files that no text names go after a day, or the disk is full",
            )),
        };
        paths.iter().map(store).collect()
    }

    /// `files`, unless one is a text that holds what looks like a credential. What a picture shows nobody reads here.
    pub fn without_secrets(&self, files: Vec<Attached>, approvals: &Approvals) -> Result<Vec<Attached>, Refusal> {
        for file in files.iter().filter(|file| file.kind == FileKind::Text) {
            let unread = |error: io::Error| Refusal::new(format!("cannot read {}: {error}", file.name));
            let text = match self.files.path(&file.sum).map_err(unread)? {
                Some(path) => fs::read_to_string(path).map_err(unread)?,
                None => {
                    return Err(Refusal::new(format!(
                        "{} is not stored any more: send it again",
                        file.name
                    )));
                }
            };
            if approvals.split_secret(&text).is_some() {
                let name = &file.name;
                return Err(Refusal::new(format!(
                    "{name} holds what looks like a credential, so nothing was sent"
                )));
            }
        }
        Ok(files)
    }

    /// Stores the file at `path`. What is checked is the file as opened: a path may lead elsewhere a moment later.
    /// Refused outside the member's folder, below a name that begins with a dot, where credentials lie, and for a file
    /// with a second name, which may be one of those.
    pub fn store(&self, path: &Path) -> Result<Attached, Refusal> {
        let named = path.display();
        let unread = |error: io::Error| match Errno::from_io_error(&error) {
            Some(Errno::LOOP) => Refusal::new(format!("{named} is a link: name the file itself")),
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
            return Err(Refusal::new(format!("{named} has more than {}", Bytes(LARGEST))));
        }
        let lies = file.real_path().map_err(unread)?;
        let own = self.folder.canonicalize().map_err(unread)?;
        let below = lies.strip_prefix(&own).map_err(|_| {
            Refusal::new(format!(
                "{named} is not in {}: a file goes out from there, so copy it",
                self.folder.display()
            ))
        })?;
        let dotted = |part: Component<'_>| part.as_os_str().as_encoded_bytes().starts_with(b".");
        if below.components().any(dotted) {
            return Err(Refusal::new(format!(
                "{named} lies below a name that begins with a dot, and nothing there goes out"
            )));
        }
        let name = below.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut incoming = self.files.receive().map_err(unread)?;
        // A file that grows while it is read stops one byte past the limit, and the store refuses that byte.
        io::copy(&mut file.take(LARGEST + 1), &mut incoming).map_err(unread)?;
        let stored = incoming.keep().map_err(unread)?;
        Ok(stored.named(name))
    }
}
