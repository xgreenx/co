//! The unjudged notes duty: each note that waits for its reader is read, one at a time, soon after it is kept. While none is
//! due, a decision of the owner's that is done is judged, and a yes is the next note.

use std::{
    collections::BTreeMap,
    mem,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    DecisionId,
    NoteId,
    Refusal,
    TEAM_LEAD,
    TaskId,
};
use co_ledger::{
    decisions,
    notes::{
        Line,
        Notes,
        State,
    },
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

use crate::{
    decided::{
        JudgesDecisions,
        ToJudge,
    },
    duty::{
        Duty,
        PassError,
        Tell,
        To,
    },
};

/// How often a pass looks for a note whose reading the dollars of a day or a switch held back.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How long a note rests after a reading that failed.
const AGAIN: SignedDuration = SignedDuration::from_mins(10);
/// How many readings of a note may fail before a team lead hears of it.
const TRIES: u32 = 3;
/// How long it rests after each later one: what stopped it may be mended without a word.
const SELDOM: SignedDuration = SignedDuration::from_hours(24);

/// After how many readings in a row that what stops them all kept from a verdict a team lead hears of it.
const ENDURES: u32 = 2;
/// How long every note rests from then on.
const HOURLY: SignedDuration = SignedDuration::from_hours(1);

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
    /// The same by what stops the reading of every note: claude is signed out, say, or the account's limit is reached.
    Stopped(String),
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
    /// Judges a decision.
    pub judges: Arc<dyn JudgesDecisions>,
    /// When the next waiting note may be read or the next decision judged, by the last pass.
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
    /// The decisions whose judgement failed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub decisions: BTreeMap<DecisionId, Failed>,
    /// The last readings in a row that what stops them all kept from a verdict. They count for no note and no decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Failed>,
    /// The notes that were read while nobody knew who would hear it, each with its writer's session.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub untold: BTreeMap<NoteId, String>,
}

/// Readings that failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    /// How many.
    pub times: u32,
    /// When the last one ended.
    pub at: Timestamp,
}

impl Failed {
    /// Counts one more for `id` among `failed`, which ended `at`, and how many that makes.
    fn count<K: Ord>(failed: &mut BTreeMap<K, Failed>, id: K, at: Timestamp) -> u32 {
        let one = Failed::after(failed.remove(&id), at);
        let times = one.times;
        failed.insert(id, one);
        times
    }

    /// `before` and one more that ended `at`.
    fn after(before: Option<Failed>, at: Timestamp) -> Failed {
        let times = before.map_or(0, |before| before.times);
        Failed {
            times: times + 1,
            at,
        }
    }

    /// When the next one may begin: soon, and after the first `tries` once in `slow`.
    fn rested(&self, tries: u32, slow: SignedDuration) -> Timestamp {
        self.at + if self.times < tries { AGAIN } else { slow }
    }
}

impl Readings {
    /// When the note `id` may be read.
    fn due(&self, id: NoteId, now: Timestamp) -> Timestamp {
        self.rested(self.failed.get(&id), now)
    }

    /// When the decision `id` may be judged.
    fn decision_due(&self, id: DecisionId, now: Timestamp) -> Timestamp {
        self.rested(self.decisions.get(&id), now)
    }

    /// When what `failed` so far may be tried.
    fn rested(&self, failed: Option<&Failed>, now: Timestamp) -> Timestamp {
        let failed = failed.map(|failed| failed.rested(TRIES, SELDOM));
        let stopped = self.stopped.as_ref();
        let stopped = stopped.map(|stopped| stopped.rested(ENDURES, HOURLY));
        failed.into_iter().chain(stopped).fold(now, Timestamp::max)
    }

    /// Counts one more that what stops them all kept from a verdict, and how many in a row that makes.
    fn stops(&mut self, at: Timestamp) -> u32 {
        let stopped = Failed::after(self.stopped.take(), at);
        self.stopped.insert(stopped).times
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

    /// What `writer` hears of the note `id`, which has moved: no later reading tells of it. While the staff does not read it
    /// stands among the untold, since a message named now would fail the turn.
    fn outcome(
        &self,
        told: &mut Readings,
        (id, writer): (NoteId, String),
        said: String,
    ) -> Option<Tell> {
        match self.sends.reaches(&writer) {
            Ok(true) => Some(Tell::notice(To::chat(writer), said, Wake::Ride)),
            // Whoever would hear it in the writer's place may not open what it quotes.
            Ok(false) => None,
            Err(error) => {
                tracing::warn!(%id, %error, "the writer of a note that was read hears of it later");
                told.untold.insert(id, writer);
                None
            }
        }
    }

    /// What the writers of the untold notes hear once the staff reads: how each ended, without a word of its reader's.
    fn catches_up(&self, told: &mut Readings) -> Result<Vec<Tell>, PassError> {
        if told.untold.is_empty() {
            return Ok(Vec::new());
        }
        let notes = Notes::of(&*self.store)?;
        let mut tells = Vec::new();
        for (id, writer) in mem::take(&mut told.untold) {
            let ended = match notes.note(id)?.state {
                State::Live => "live",
                State::Ended(_) => "turned away",
                // It is to be read anew, and its writer hears of that.
                State::Waiting => continue,
            };
            tells.extend(self.outcome(told, (id, writer), format!("{id} is {ended}.")));
        }
        Ok(tells)
    }

    /// Reads the oldest note that is due; where none is, judges the oldest decision that is. Under a stop that leaves some rows
    /// out it does neither.
    fn reads_one(
        &mut self,
        told: &mut Readings,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.due = None;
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
        let decided = ToJudge {
            store: &self.store,
            build: &self.build,
            settings: &self.settings,
        }
        .at(now)?;
        told.decisions.retain(|id, _| decided.contains(id));
        let has_left = !waiting.is_empty() || !decided.is_empty();
        told.stopped = told.stopped.take().filter(|_| has_left);
        if self.store.roster()?.hold.is_some() {
            return Ok(Vec::new());
        }
        let mut ids = waiting.iter();
        let first = ids.find(|(id, _)| told.due(**id, now) <= now);
        let mut tells = Vec::new();
        let mut done = None;
        if let Some((&id, &by)) = first {
            let writer = self.writer(by)?;
            let reading = self.reads.read(id, writer.as_deref(), now);
            // A reading takes minutes, and a rest begins at its end.
            let ended = now.max(self.sends.clock.now());
            if matches!(reading, Reading::Done(_) | Reading::Failed(_)) {
                told.stopped = None;
            }
            match reading {
                Reading::Done(said) => {
                    told.failed.remove(&id);
                    told.spent = None;
                    done = Some(id);
                    tells
                        .extend(writer.and_then(|to| self.outcome(told, (id, to), said)));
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
                    if Failed::count(&mut told.failed, id, ended) == TRIES {
                        let text = format!(
                            "{id} was read {TRIES} times without a verdict, and is tried once a day from now on. The last time: \
                             {why}\nMend what stops it, or end the note with `co note end {id}`."
                        );
                        tells.push(Tell::act(self.lead()?, text, Wake::Now));
                    }
                }
                Reading::Stopped(why) => {
                    tracing::warn!(%id, why, "no note can be read for now");
                    tells.extend(self.stopped(told, &why, ended)?);
                }
            }
        }
        let mut judged = None;
        let next = decided
            .iter()
            .find(|id| told.decision_due(**id, now) <= now);
        if let (None, Some(&id)) = (first, next) {
            let judging = self.judges.judge(id, now);
            let ended = now.max(self.sends.clock.now());
            if matches!(judging, Reading::Done(_) | Reading::Failed(_)) {
                told.stopped = None;
            }
            match judging {
                Reading::Done(said) => {
                    tracing::info!(%id, said, "a decision was judged");
                    told.decisions.remove(&id);
                    judged = Some(id);
                }
                Reading::Spent | Reading::Off => return Ok(tells),
                Reading::Failed(why) => {
                    tracing::warn!(%id, why, "a decision was not judged");
                    if Failed::count(&mut told.decisions, id, ended) == TRIES {
                        let text = format!(
                            "{id} was judged {TRIES} times without an answer, and is tried once a day from now on. The last \
                             time: {why}\nMend what stops it."
                        );
                        tells.push(Tell::act(self.lead()?, text, Wake::Ride));
                    }
                }
                Reading::Stopped(why) => {
                    tracing::warn!(%id, why, "no decision can be judged for now");
                    tells.extend(self.stopped(told, &why, ended)?);
                }
            }
        }
        let left = waiting.keys().filter(|id| Some(**id) != done);
        let left = left.map(|id| told.due(*id, now));
        let decided = decided.iter().filter(|id| Some(**id) != judged);
        let decided = decided.map(|id| told.decision_due(*id, now));
        self.due = left.chain(decided).min();
        Ok(tells)
    }

    /// Counts one more that `why` kept from a verdict, as it keeps every other, and what the lead hears of it.
    fn stopped(
        &self,
        told: &mut Readings,
        why: &str,
        ended: Timestamp,
    ) -> Result<Option<Tell>, PassError> {
        if told.stops(ended) != ENDURES {
            return Ok(None);
        }
        let text = format!(
            "No waiting note can be read and no decision judged for now: {why}\nIt is no fault of theirs. One is tried each \
             hour, and the others follow once that went through."
        );
        Ok(Some(Tell::act(self.lead()?, text, Wake::Ride)))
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
        let logs = [Line::path(), decisions::Line::path()];
        logs.map(|log| self.store.root().join(log)).into()
    }

    fn pass(
        &mut self,
        told: &mut Option<Readings>,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let mut readings = told.take().unwrap_or_default();
        let mut tells = self.catches_up(&mut readings)?;
        // A turn that can't post them keeps no record, so nothing is read beside them.
        match tells.is_empty() {
            true => tells = self.reads_one(&mut readings, now)?,
            false => self.due = Some(now),
        }
        if !readings.untold.is_empty() {
            let again = self.sends.clock.now().max(now) + AGAIN;
            self.due = Some(self.due.map_or(again, |due| due.min(again)));
        }
        // None reads in every version, so one that serves again after this one goes on.
        *told = (readings != Readings::default()).then_some(readings);
        Ok(tells)
    }
}
