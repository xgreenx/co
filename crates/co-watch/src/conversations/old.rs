//! The stored conversations that nobody goes on with any more are deleted.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    Refusal,
};
use co_store::{
    action::Endings,
    roster::Roster,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use super::{
    Conversations,
    exchange::{
        Chats,
        Exchange,
        MOVES,
        Told,
    },
    lending::LOANS,
};

/// How long nothing was written in a conversation that is deleted.
const UNWRITTEN: SignedDuration = SignedDuration::from_hours(30 * 24);
/// How often they are looked for.
const LOOKS: SignedDuration = SignedDuration::from_hours(24);

impl Conversations {
    /// The conversations in `folder` of the store and below it, without what lies there for an exchange or a loan under way, or
    /// for the hooks, each of whose folders has an extension of `noted`.
    fn below(folder: &Path, noted: &[String]) -> io::Result<Vec<PathBuf>> {
        let mut all = Vec::new();
        let Some(entries) = fs::read_dir(folder).if_there()? else {
            return Ok(all);
        };
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            let extension = path.extension().and_then(OsStr::to_str);
            let kind = entry.file_type()?;
            if kind.is_file() && extension == Some("jsonl") {
                all.push(path);
            } else if kind.is_dir()
                && ![MOVES, LOANS].iter().any(|own| path.ends_with(own))
                && !noted.iter().any(|noted| extension == Some(noted))
            {
                all.extend(Conversations::below(&path, noted)?);
            }
        }
        Ok(all)
    }
}

impl<C: Chats> Exchange<C> {
    /// Deletes, once a day, each stored conversation in which nothing was written for [`UNWRITTEN`], unless it is kept by an
    /// action and knows one that is not over.
    pub(crate) fn deletes_old(
        &self,
        conversations: &Conversations,
        (roster, told): (&Roster, &mut Told),
        now: Timestamp,
    ) -> Result<(), Refusal> {
        if told.looked.is_some_and(|at| now.duration_since(at) < LOOKS) {
            return Ok(());
        }
        let store = self.store.reading();
        let mut endings = Endings::of(store);
        let mut kept = BTreeSet::new();
        for action in roster.given() {
            if !endings.is_over(action).map_err(Refusal::of)? {
                let keepers = roster.kept_by(action);
                kept.extend(keepers.map(|keeper| conversations.stored(keeper)));
            }
        }
        let noted: Vec<String> = self.beside_stored().collect();
        let all = Conversations::below(&conversations.stored, &noted);
        for path in all.map_err(Refusal::of)? {
            if kept.contains(&path) {
                continue;
            }
            match self.deletes(&path, now) {
                Ok(true) => {
                    tracing::info!(path = %path.display(), "a stored conversation that nobody goes on with is deleted");
                }
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(path = %path.display(), %error, "an old stored conversation stays");
                }
            }
        }
        told.looked = Some(now);
        Ok(())
    }

    /// Deletes the conversation at `path` and what the hooks know of it, where nothing was written in it for [`UNWRITTEN`].
    fn deletes(&self, path: &Path, now: Timestamp) -> io::Result<bool> {
        let written = fs::metadata(path)?.modified()?;
        let written = Timestamp::try_from(written).map_err(io::Error::other)?;
        if now.duration_since(written) < UNWRITTEN {
            return Ok(false);
        }
        // First: after a stop in between, the conversation is found again, and they would not be.
        for noted in self.beside_stored() {
            let noted = path.with_extension(noted);
            match fs::symlink_metadata(&noted).if_there()? {
                Some(kind) if kind.is_dir() => fs::remove_dir_all(&noted)?,
                Some(_) => fs::remove_file(&noted)?,
                None => {}
            }
        }
        fs::remove_file(path)?;
        Ok(true)
    }
}
