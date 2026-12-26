//! The files that go with a member's answer or note to the owner: each is judged as an answer's words are, before it
//! goes.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Refusal,
    daemon::Route,
};
use co_shown::Passage;

use crate::{
    answer::{
        Answer,
        Asking,
    },
    files::{
        Attached,
        Described,
        FileKind,
        Files,
        MOST,
        Picked,
    },
    messages::room::Room,
    msg::press::judged::Judges,
};

/// The most bytes of a text that is judged, which is read whole.
const JUDGED: u64 = 1024 * 1024;

/// `note.files`: refuses a note's stored files where the page may not show one, as an answer's are refused.
pub struct NoteFilesRoute;

impl Route for NoteFilesRoute {
    const NAME: &'static str = "note.files";
    type Ask = Vec<Picked>;
    type Answer = ();
    const WRITES: bool = false;
}

/// The `note.files` answer.
#[derive(Clone)]
pub struct NoteFiles {
    /// The files and their judge.
    pub files: AnswerFiles,
    /// The messages, whose buttons name repositories.
    pub room: Arc<Room>,
}

impl Answer<NoteFilesRoute> for NoteFiles {
    fn answer(&self, _: &Asking, picked: Vec<Picked>) -> Result<(), Refusal> {
        self.files.attached(&picked, &self.room).map(drop)
    }
}

/// Where the files are kept, and what judges them.
#[derive(Clone)]
pub struct AnswerFiles {
    /// The files.
    pub files: Files,
    /// The judge of what the page shows.
    pub judges: Judges,
}

impl AnswerFiles {
    /// `picked` as this machine holds them. Refused where the page may not show a name or what a text says; what a
    /// picture shows, or a file of another kind, nobody reads here.
    pub(crate) fn attached(
        &self,
        picked: &[Picked],
        room: &Room,
    ) -> Result<Vec<Attached>, Refusal> {
        if picked.is_empty() {
            return Ok(Vec::new());
        }
        if picked.len() > MOST {
            return Err(Refusal::new(format!(
                "at most {MOST} files go with one text"
            )));
        }
        let (screen, repos) = self.judges.read(room)?;
        let unread = |error| Refusal::new(format!("the files do not read: {error}"));
        let mut attached = Vec::new();
        for one in picked {
            let gone = || {
                Refusal::new(format!(
                    "{} is not stored any more: send it again",
                    one.name
                ))
            };
            let file = self.files.attached(one).map_err(unread)?.ok_or_else(gone)?;
            let mut texts = vec![file.name.to_string()];
            if file.kind == FileKind::Text {
                if file.size > JUDGED {
                    return Err(Refusal::new(format!(
                        "{} is too long to be judged: a text has at most 1 MB",
                        Described(&file)
                    )));
                }
                let path = self
                    .files
                    .path(&file.sum)
                    .map_err(unread)?
                    .ok_or_else(gone)?;
                texts.push(fs::read_to_string(path).map_err(unread)?);
            }
            for text in &texts {
                Passage::of(text, &[], &screen, &repos).map_err(|held| {
                    Refusal::new(format!(
                        "the page may not show {}: it is {held}",
                        Described(&file)
                    ))
                })?;
            }
            attached.push(file);
        }
        Ok(attached)
    }
}
