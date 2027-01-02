//! The reading of a note that the daemon begins by itself.

use std::{
    io,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Build,
    Env,
    NoteId,
    Refusal,
    SystemClock,
    WATCHER,
};
use co_ledger::notes::{
    Notes,
    Source,
};
use co_memory::finder::Purse;
use co_messages::messages::room::Room;
use co_reader::ReaderToml;
use co_store::{
    roster::Session,
    stamp::UtcDay as _,
    store::Store,
};
use co_watch::unjudged::{
    Reading,
    ReadsNotes,
};
use jiff::Timestamp;

use super::reader::{
    Evidence,
    NoteReader,
    Settled,
    Unsettled,
};
use crate::Company;

/// Reads notes for the daemon, which opens every message a note may rest on.
pub struct OwnReader {
    /// The notes.
    pub store: Arc<Store>,
    /// The settings, read anew for each note.
    pub build: Build,
    /// The environment of the daemon.
    pub env: Env,
    /// The messages.
    pub room: Arc<Room>,
    /// What the readings of the day cost.
    pub purse: Purse,
}

impl OwnReader {
    /// The message that the note `id` rests on, where `writer` may not open it now.
    fn unopened(
        &self,
        id: NoteId,
        writer: Option<&str>,
    ) -> Result<Option<String>, Refusal> {
        let notes = Notes::of(&*self.store)?;
        let Source::Message { id: named, .. } = &notes.note(id)?.note.form.source else {
            return Ok(None);
        };
        let sent = match named.parse() {
            Ok(message) => self.room.message(message)?,
            Err(_) => None,
        };
        let opens = match (writer, sent) {
            (Some(writer), Some(sent)) => self.room.opens(writer, &sent)?,
            _ => false,
        };
        Ok((!opens).then(|| named.clone()))
    }

    /// Reads the note `id` and moves it: what its writer may hear.
    fn settle(
        &self,
        id: NoteId,
        writer: Option<&str>,
    ) -> Result<(String, f64), Unsettled> {
        let seat = Session {
            id: writer.unwrap_or(WATCHER).to_owned(),
            claude: None,
        };
        // What the reading cost counts as its writer's, as where they start it.
        let company = Company::new(&self.env, self.build.clone(), SystemClock)
            .in_chat(seat, PathBuf::from("/"));
        let evidence = Evidence {
            unopened: self.unopened(id, writer)?,
            ..Evidence::of(&company, self.store.reading(), id, &*self.room)?
        };
        let mut said = Vec::new();
        let Settled { is_live, dollars } =
            NoteReader::of(&company)?.settle(&self.store, id, evidence, &mut said)?;
        if is_live {
            company.note_tasks(&self.store, &mut io::sink());
        }
        Ok((
            String::from_utf8_lossy(&said).trim_end().to_owned(),
            dollars,
        ))
    }
}

impl ReadsNotes for OwnReader {
    fn read(&self, id: NoteId, writer: Option<&str>, now: Timestamp) -> Reading {
        let config = match ReaderToml::of(&self.build) {
            Ok(config) => config,
            Err(error) => return Reading::Failed(error.to_string()),
        };
        let Some(most) = config.dollars_a_day else {
            return Reading::Off;
        };
        let day = now.utc_day();
        match self.purse.takes(day, config.dollars, most) {
            Ok(true) => {}
            Ok(false) => return Reading::Spent,
            Err(error) => {
                return Reading::Failed(format!(
                    "what the day cost does not read: {error}"
                ))
            }
        }
        let (reading, dollars) = match self.settle(id, writer) {
            Ok((said, dollars)) => (Reading::Done(said), Some(dollars)),
            Err(Unsettled { why, dollars }) => {
                (Reading::Failed(why.to_string()), dollars)
            }
        };
        // One that never told what it cost may have cost all.
        let left = dollars.map_or(0.0, |dollars| config.dollars - dollars);
        if let Err(error) = self.purse.returns(day, left) {
            tracing::warn!(%error, "the note reader: a reading counts as more than it cost");
        }
        reading
    }
}
