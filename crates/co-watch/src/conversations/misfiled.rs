//! Conversations of a review that versions before this one stored under the name of a row that was taken in them, put where they
//! are looked for, once for each store: the row's own one, which stepped aside for it, has its place back.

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
    Refusal,
    Replace as _,
};
use co_store::{
    action::Action,
    roster::Roster,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Conversations,
    exchange::{
        Chats,
        Exchange,
    },
};

/// The file beside the conversations with the renames that are under way: none are once they are done, and none are looked for
/// again, since what lies under a row's name from then on is the row's own.
const RENAMES: &str = ".renames.json";

/// A conversation in the store that gets another name there.
#[derive(Debug, Serialize, Deserialize)]
struct Rename {
    from: PathBuf,
    /// Free when it was chosen: something lies there once this is done.
    to: PathBuf,
}

impl Conversations {
    fn write_renames(&self, renames: &[Rename]) -> Result<(), Refusal> {
        let path = self.stored.join(RENAMES);
        let written = || -> io::Result<()> {
            fs::create_dir_all(&self.stored)?;
            path.replace_with(&serde_json::to_vec(renames)?)
        };
        written().map_err(|error| {
            Refusal::new(format!("{} was not written: {error}", path.display()))
        })
    }

    /// The renames that are under way; none where nobody looked for any yet.
    fn renames(&self) -> Result<Option<Vec<Rename>>, Refusal> {
        let path = self.stored.join(RENAMES);
        let unread = |why: &dyn std::fmt::Display| {
            Refusal::new(format!("{} does not read: {why}", path.display()))
        };
        match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text)
                .map(Some)
                .map_err(|error| unread(&error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(unread(&error)),
        }
    }

    /// The conversation that stepped aside last from `stored`.
    fn stepped_aside(stored: &Path) -> Result<Option<PathBuf>, Refusal> {
        let unread = |error: io::Error| {
            Refusal::new(format!(
                "what lies beside {} does not read: {error}",
                stored.display()
            ))
        };
        let (Some(folder), Some(name)) =
            (stored.parent(), stored.file_stem().and_then(OsStr::to_str))
        else {
            return Ok(None);
        };
        let mut last: Option<(i64, PathBuf)> = None;
        for entry in fs::read_dir(folder).map_err(unread)? {
            let path = entry.map_err(unread)?.path();
            let at = path
                .file_name()
                .and_then(OsStr::to_str)
                .and_then(|file| file.strip_prefix(name)?.strip_prefix('.'))
                .and_then(|file| file.strip_suffix(".jsonl")?.parse().ok());
            if let Some(at) = at {
                last = last.max(Some((at, path)));
            }
        }
        Ok(last.map(|(_, path)| path))
    }
}

impl<C: Chats> Exchange<C> {
    /// Gives each misfiled conversation its name, where nobody did for this store; whether one waits, since an exchange that is
    /// under way moves what `busy` keep.
    pub(crate) fn puts_right(
        &self,
        conversations: &Conversations,
        roster: &Roster,
        busy: &BTreeSet<Action>,
        now: Timestamp,
    ) -> Result<bool, Refusal> {
        let renames = match conversations.renames()? {
            Some(renames) => renames,
            None => {
                let misfiled: Vec<(&Action, &Action)> = roster.kept_by_rows().collect();
                if misfiled
                    .iter()
                    .any(|(row, first)| busy.contains(*row) || busy.contains(*first))
                {
                    return Ok(true);
                }
                let mut renames: Vec<Rename> = Vec::new();
                for (row, first) in misfiled {
                    let lies = conversations.stored(row);
                    let is_in_chat = roster
                        .in_chats()
                        .any(|(_, known)| known.contains(&row) && known.contains(&first));
                    // While a chat has it, what lies there is the row's own.
                    if is_in_chat || !lies.is_file() {
                        continue;
                    }
                    let place = conversations.stored(first);
                    // Another reader's may be the one that the review is kept by.
                    let is_known = roster.content(first).0.contains(row);
                    // Nothing is moved yet, so the disk does not tell of the names chosen here.
                    let is_meant = |name: &Path| renames.iter().any(|one| one.to == name);
                    let to = match is_known && !place.exists() && !is_meant(&place) {
                        true => place,
                        false => Self::beside(&place, now, is_meant)?,
                    };
                    let own = match roster.content(row).0.is_empty() {
                        true => None,
                        false => Conversations::stepped_aside(&lies)?,
                    };
                    renames.push(Rename {
                        from: lies.clone(),
                        to,
                    });
                    renames.extend(own.map(|from| Rename { from, to: lies }));
                }
                conversations.write_renames(&renames)?;
                renames
            }
        };
        if renames.is_empty() {
            return Ok(false);
        }
        for Rename { from, to } in &renames {
            if from.exists() && !to.exists() {
                self.carry(from, to)?;
                tracing::info!(from = %from.display(), to = %to.display(), "a stored conversation has the name of what it was begun for");
            }
        }
        conversations.write_renames(&[])?;
        Ok(false)
    }
}
