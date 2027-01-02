//! The unjudged notes duty: each note that waits for its reader is read, one at a time, soon after it is kept.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    NoteId,
    Refusal,
    TEAM_LEAD,
    TaskId,
};
use co_ledger::notes::{
    Line,
    Notes,
    State,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
    msg::notices::WatcherSends,
};
use co_store::{
    log::LogRow as _,
    roster::Directory,
    settings::Settings,
    stamp::UtcDay as _,
    store::ReadStore,
};
use jiff::{
    SignedDuration,
    Timestamp,
    civil::Date,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    PassError,
    Tell,
    To,
};

/// How often a pass looks for a note whose reading the dollars of a day or a switch held back.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How long a note rests after a reading that failed.
const AGAIN: SignedDuration = SignedDuration::from_mins(10);
/// How many readings of a note may fail before a team lead hears of it.
const TRIES: u32 = 3;
/// How long it rests after each later one: what stopped it may be mended without a word.
const SELDOM: SignedDuration = SignedDuration::from_hours(24);

/// What came of the reading of a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    /// It went live or out, and this is what its writer may hear of it.
    Done(String),
    /// None began: the readings of the day cost all that they may.
    Spent,
    /// None began: the settings have none begin by itself.
    Off,
    /// It gave no verdict, and the note waits still.
    Failed(String),
}

/// Has the notes' reader read one.
pub trait ReadsNotes: Send + Sync {
    /// Reads the waiting note `id` at `now`, whose writer has the session `writer`; none where no member has its name any more.
    fn read(&self, id: NoteId, writer: Option<&str>, now: Timestamp) -> Reading;
}

/// The unjudged notes duty.
pub struct Unjudged {
    /// The notes and the owner's stop.
    pub store: Arc<ReadStore>,
    /// Takes back what a version before this one asked of a team lead.
    pub sends: WatcherSends,
    /// Who leads the notes' task.
    pub staff: Arc<KeptStaff>,
    /// The settings, which say who is off.
    pub settings: Settings,
    /// Names the notes' task.
    pub build: Build,
    /// Reads a note.
    pub reads: Arc<dyn ReadsNotes>,
    /// When the next waiting note may be read, by the last pass.
    pub due: Option<Timestamp>,
}

/// What the duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Readings {
    /// What a version before this one asked of a team lead, while the ask stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The waiting notes whose reading failed.
    #[serde(default)]
    pub failed: BTreeMap<NoteId, Failed>,
    /// The day whose dollars are spent, while notes wait for the next one.
    #[serde(default)]
    pub spent: Option<Date>,
}

/// The readings of a note that failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    /// How many.
    pub times: u32,
    /// When the last one did.
    pub at: Timestamp,
}

impl Readings {
    /// When the note `id` may be read.
    fn due(&self, id: NoteId, now: Timestamp) -> Timestamp {
        self.failed.get(&id).map_or(now, |failed| {
            let rests = if failed.times < TRIES { AGAIN } else { SELDOM };
            now.max(failed.at + rests)
        })
    }

    /// Counts one more failed reading of `id`, and how many that makes.
    fn fails(&mut self, id: NoteId, at: Timestamp) -> u32 {
        let failed = self.failed.entry(id).or_insert(Failed { times: 0, at });
        failed.times += 1;
        failed.at = at;
        failed.times
    }
}

impl Unjudged {
    /// The session of the writer `name`.
    fn writer(&self, name: &str) -> Result<Option<String>, Refusal> {
        let directory = Directory::load(&self.store).map_err(Refusal::from)?;
        let found = directory.resolve(name).unwrap_or_default();
        Ok(match <[String; 1]>::try_from(found) {
            Ok([session]) => Some(session),
            Err(_) => None,
        })
    }

    /// Whether the note `id` waits no more, or has another event than in `before`.
    fn has_changed(&self, before: &Notes, id: NoteId) -> Result<bool, PassError> {
        let now = Notes::of(&*self.store)?;
        let (before, now) = (before.note(id)?, now.note(id)?);
        Ok(now.state != State::Waiting || now.event() != before.event())
    }

    /// Who leads the notes' task, else any team lead.
    fn lead(&self) -> Result<String, PassError> {
        let task = self.build.notes_task()?;
        let task: Option<TaskId> = task.and_then(|task| task.parse().ok());
        let Some(task) = task else {
            return Ok(TEAM_LEAD.to_owned());
        };
        let (_, lead) = self.staff.led(&task, &self.settings.now())?;
        Ok(lead.unwrap_or_else(|| TEAM_LEAD.to_owned()))
    }
}

impl Duty for Unjudged {
    const NAME: &'static str = "unjudged-notes";
    const EVERY: Duration = EVERY;
    type Told = Option<Readings>;
    type Error = PassError;

    fn next(&self, _now: Timestamp) -> Option<Timestamp> {
        self.due
    }

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.store.root().join(Line::path())]
    }

    /// Reads the oldest note that is due. Under a stop that leaves some rows out none is read either.
    fn pass(
        &mut self,
        told: &mut Option<Readings>,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.due = None;
        let told = told.get_or_insert_default();
        if let Some(text) = told.text.take() {
            self.sends.take_back(&text)?;
        }
        let notes = Notes::of(&*self.store)?;
        let waiting: BTreeMap<NoteId, &str> = notes
            .waiting()
            .map(|standing| (standing.note.id, standing.note.by.as_str()))
            .collect();
        told.failed.retain(|id, _| waiting.contains_key(id));
        told.spent = told
            .spent
            .filter(|day| *day == now.utc_day() && !waiting.is_empty());
        if self.store.roster()?.hold.is_some() {
            return Ok(Vec::new());
        }
        let mut ids = waiting.iter();
        let first = ids.find(|(id, _)| told.due(**id, now) <= now);
        let mut tells = Vec::new();
        let mut done = None;
        if let Some((&id, &by)) = first {
            let writer = self.writer(by)?;
            match self.reads.read(id, writer.as_deref(), now) {
                Reading::Done(said) => {
                    told.failed.remove(&id);
                    told.spent = None;
                    done = Some(id);
                    tells.extend(
                        writer.map(|writer| {
                            Tell::notice(To::chat(writer), said, Wake::Ride)
                        }),
                    );
                }
                Reading::Spent => {
                    told.spent = Some(now.utc_day());
                    return Ok(tells);
                }
                Reading::Off => return Ok(tells),
                // Whoever moved it meanwhile, or gave it another event, stopped no reader.
                Reading::Failed(_) if self.has_changed(&notes, id)? => {}
                Reading::Failed(why) => {
                    tracing::warn!(%id, why, "a note was not read");
                    if told.fails(id, now) == TRIES {
                        let text = format!(
                            "{id} was read {TRIES} times without a verdict, and is tried once a day from now on. The last time: \
                             {why}\nMend what stops it, or end the note with `co note end {id}`."
                        );
                        tells.push(Tell::act(self.lead()?, text, Wake::Now));
                    }
                }
            }
        }
        let left = waiting.keys().filter(|id| Some(**id) != done);
        self.due = left.map(|id| told.due(*id, now)).min();
        Ok(tells)
    }
}
