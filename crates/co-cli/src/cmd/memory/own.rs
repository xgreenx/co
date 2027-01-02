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
    /// The message that the note `id` rests on.
    fn message(&self, id: NoteId) -> Result<Option<String>, Refusal> {
        let notes = Notes::of(&*self.store)?;
        Ok(match &notes.note(id)?.note.form.source {
            Source::Message { id, .. } => Some(id.clone()),
            _ => None,
        })
    }

    /// Whether `writer` may open `message` now.
    fn opens(&self, writer: Option<&str>, message: &str) -> Result<bool, Refusal> {
        let sent = match message.parse() {
            Ok(message) => self.room.message(message)?,
            Err(_) => None,
        };
        match (writer, sent) {
            (Some(writer), Some(sent)) => Ok(self.room.opens(writer, &sent)?),
            _ => Ok(false),
        }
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
        let message = self.message(id)?;
        let unopened = match &message {
            Some(message) if !self.opens(writer, message)? => Some(message.clone()),
            _ => None,
        };
        let evidence = Evidence {
            unopened,
            ..Evidence::of(&company, self.store.reading(), id, &*self.room)?
        };
        let mut said = Vec::new();
        let Settled { is_live, dollars } = NoteReader::of(&company)?
            .settle(&self.store, id, evidence, &mut said)
            .map_err(|unsettled| match &message {
                Some(message) => unsettled.about(message),
                None => unsettled,
            })?;
        if is_live {
            company.note_tasks(&self.store, &mut io::sink());
        }
        Ok((
            String::from_utf8_lossy(&said).trim_end().to_owned(),
            dollars,
        ))
    }

    /// The reader's settings; else why none begins.
    pub(crate) fn settings(&self) -> Result<ReaderToml, Reading> {
        match ReaderToml::if_there(&self.build) {
            Ok(Some(config)) => Ok(config),
            Ok(None) => Err(Reading::Off),
            Err(error) => Err(Reading::Stopped(error.to_string())),
        }
    }

    /// What comes of `run`, which costs `dollars` at the most, where the day's purse has as much; what it did not cost goes
    /// back there.
    pub(crate) fn paid(
        &self,
        config: &ReaderToml,
        dollars: f64,
        now: Timestamp,
        run: impl FnOnce() -> (Reading, Option<f64>),
    ) -> Reading {
        let Some(most) = config.dollars_a_day else {
            return Reading::Off;
        };
        let day = now.utc_day();
        match self.purse.takes(day, dollars, most) {
            Ok(true) => {}
            Ok(false) => return Reading::Spent,
            Err(error) => {
                return Reading::Stopped(format!(
                    "what the day cost does not read: {error}"
                ));
            }
        }
        let (reading, cost) = run();
        // One that never told what it cost may have cost all.
        let left = cost.map_or(0.0, |cost| dollars - cost);
        if let Err(error) = self.purse.returns(day, left) {
            tracing::warn!(%error, "the note reader: a reading counts as more than it cost");
        }
        reading
    }
}

impl ReadsNotes for OwnReader {
    fn read(&self, id: NoteId, writer: Option<&str>, now: Timestamp) -> Reading {
        let config = match self.settings() {
            Ok(config) => config,
            Err(none) => return none,
        };
        self.paid(&config, config.dollars, now, || {
            match self.settle(id, writer) {
                Ok((said, dollars)) => (Reading::Done(said), Some(dollars)),
                Err(Unsettled {
                    why,
                    stops_all,
                    dollars,
                    ..
                }) => {
                    let reading = match stops_all {
                        true => Reading::Stopped(why.to_string()),
                        false => Reading::Failed(why.to_string()),
                    };
                    (reading, dollars)
                }
            }
        })
    }
}
