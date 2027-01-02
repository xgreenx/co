//! The unread rows duty: each row that the separate reader is to hold against an order of the owner's is read, one at a time, as
//! soon as its text or the order is written. Whoever answers for the row hears what was found.

use std::{
    collections::BTreeMap,
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    DecisionId,
    FindingId,
    Refusal,
    TEAM_LEAD,
    TaskId,
};
use co_ledger::decisions::{
    Compared,
    Ledger,
    OrderWords,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        record::Wake,
        room::Room,
    },
};
use co_store::{
    OrderWord as _,
    WordLack,
    order::Subtask,
    roster::Directory,
    settings::Settings,
    stamp::UtcDay as _,
    store::ReadStore,
    task::Tasks as _,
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
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
    },
    resolved::PlanNews,
};

/// How often a pass looks where no news brings one.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How long a row rests after a reading of it that could not be written down.
const AGAIN: SignedDuration = SignedDuration::from_mins(10);
/// How long all of them rest where no reading begins.
const HOURLY: SignedDuration = SignedDuration::from_hours(1);

/// What came of the reading of a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowReading {
    /// It is written down: what was found, or that the reader gave no answer.
    Done,
    /// None of any row begins for now, and nothing is written down: why.
    NoneBegins(String),
}

/// Has the separate reader read one row.
pub trait ComparesRows: Send + Sync {
    /// Holds `row` as it is now against `order` and writes down what was found, or that the reader gave no answer. Refused where
    /// neither could be written.
    fn compare(&self, row: &Subtask, order: DecisionId) -> Result<RowReading, Refusal>;
}

/// The unread rows duty.
pub struct UnreadRows {
    /// The plans, the orders and the owner's stop.
    pub store: Arc<ReadStore>,
    /// Who leads a row's task.
    pub staff: Arc<KeptStaff>,
    /// Whether rows rest for the word on an order, and who is off.
    pub settings: Settings,
    /// Says which rows are read.
    pub build: Build,
    /// Counts the changes of the store.
    pub room: Arc<Room>,
    /// Reads a row.
    pub reads: Arc<dyn ComparesRows>,
    /// When the next row may be read, by the last pass; none while none waits.
    pub due: Option<Timestamp>,
}

/// What the duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReadingsHeard {
    /// How many readings of the log somebody heard of.
    #[serde(default)]
    pub heard: usize,
    /// The rows whose reading could not be written down.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stuck: Vec<StuckRow>,
    /// Since when no reading began; none where the last one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Stopped>,
}

/// A row whose reading could not be written down.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StuckRow {
    /// The row.
    pub row: Subtask,
    /// The order that it is held against.
    pub order: DecisionId,
    /// When the last try ended.
    pub at: Timestamp,
}

impl StuckRow {
    fn is(&self, (row, order): &(Subtask, DecisionId)) -> bool {
        self.row == *row && self.order == *order
    }
}

/// That no reading of any row began.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stopped {
    /// When the last one was asked for.
    pub at: Timestamp,
    /// The day on which the leads heard of it.
    pub told: Date,
}

impl ReadingsHeard {
    /// When `unread` may be read, where a reading begins at all.
    fn due(&self, unread: &(Subtask, DecisionId), now: Timestamp) -> Timestamp {
        let stuck = self.stuck.iter().find(|one| one.is(unread));
        stuck.map_or(now, |stuck| stuck.at + AGAIN)
    }
}

impl UnreadRows {
    /// The rows of open tasks that no reader held against an order as they are now, each with that order.
    fn unread(
        &self,
        ledger: &Ledger,
        now: Timestamp,
    ) -> Result<Vec<(Subtask, DecisionId)>, PassError> {
        let projects = OrderWords::<Ledger, ReadStore>::projects(&self.build);
        let words =
            OrderWords::of(ledger, projects, &*self.store, now).with_reader(&self.build);
        if !words.reads_rows() {
            return Ok(Vec::new());
        }
        let mut unread = Vec::new();
        let tasks = self.staff.read(|index, _| index.shared())?;
        for task in tasks.iter().filter(|task| task.open()) {
            let id: TaskId = task.id.parse().map_err(Refusal::of)?;
            let plan = self.store.plan(&task.id)?;
            for (row, lacks) in words.lacks(&task.id, &plan, None) {
                let row = Subtask {
                    task: id.clone(),
                    row,
                };
                let orders = lacks.into_iter().filter_map(|lack| match lack {
                    WordLack::Unread(order) => Some((row.clone(), order)),
                    _ => None,
                });
                unread.extend(orders);
            }
        }
        Ok(unread)
    }

    /// Who leads the task of `row`, else any team lead.
    fn lead(&self, row: &Subtask) -> Result<String, PassError> {
        let (_, lead) = self.staff.led(&row.task, &self.settings.now())?;
        Ok(lead.unwrap_or_else(|| TEAM_LEAD.to_owned()))
    }

    /// Has the first of `unread` read that is due, and says to their leads what stands in the way: of that one, or of all.
    fn reads_one(
        &mut self,
        told: &mut ReadingsHeard,
        mut unread: Vec<(Subtask, DecisionId)>,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        told.stuck
            .retain(|one| unread.iter().any(|row| one.is(row)));
        let stopped = told.stopped.as_ref().map(|stopped| stopped.at + HOURLY);
        if let Some(until) = stopped.filter(|until| *until > now) {
            self.due = (!unread.is_empty()).then_some(until);
            return Ok(Vec::new());
        }
        let mut tells = Vec::new();
        if let Some(at) = unread.iter().position(|one| told.due(one, now) <= now) {
            let (row, order) = &unread[at];
            match self.reads.compare(row, *order) {
                Ok(RowReading::Done) => {
                    told.stopped = None;
                    told.stuck.retain(|one| !one.is(&unread[at]));
                    unread.remove(at);
                }
                Ok(RowReading::NoneBegins(why)) => {
                    tracing::warn!(why, "no row is held against the owner's words");
                    let today = now.utc_day();
                    let heard = told.stopped.as_ref().map(|stopped| stopped.told);
                    if heard != Some(today) {
                        tells = self.none_begins(&unread, &why)?;
                    }
                    told.stopped = Some(Stopped {
                        at: now,
                        told: today,
                    });
                    self.due = Some(now + HOURLY);
                    return Ok(tells);
                }
                Err(error) => {
                    tracing::warn!(%row, %order, %error, "what a reader found of a row is not written down");
                    let known = told.stuck.iter().position(|one| one.is(&unread[at]));
                    match known {
                        Some(known) => told.stuck[known].at = now,
                        None => {
                            let text = format!(
                                "No separate reader can hold {row} against {order}, so nobody begins it: {error}\nMend what stops it: it is \
                                 tried again every {} minutes.",
                                AGAIN.as_mins()
                            );
                            tells.push(Tell::act(self.lead(row)?, text, Wake::Now));
                            told.stuck.push(StuckRow {
                                row: row.clone(),
                                order: *order,
                                at: now,
                            });
                        }
                    }
                }
            }
        }
        self.due = unread.iter().map(|one| told.due(one, now)).min();
        Ok(tells)
    }

    /// What each lead of a row of `unread` hears where none is read: why, and which of theirs rest for it.
    fn none_begins(
        &self,
        unread: &[(Subtask, DecisionId)],
        why: &str,
    ) -> Result<Vec<Tell>, PassError> {
        let mut leads: BTreeMap<String, String> = BTreeMap::new();
        for (row, order) in unread {
            let rows = leads.entry(self.lead(row)?).or_default();
            rows.push_str(&format!("\n- {row}, for {order}"));
        }
        let tells = leads.into_iter().map(|(lead, rows)| {
            let text = format!(
                "No separate reader holds a row against the owner's words for now: {why}\nIt is tried again every hour. Until then nobody \
                 begins these:{rows}"
            );
            Tell::notice(lead, text, Wake::Ride)
        });
        Ok(tells.collect())
    }

    /// The session of the member `name`; none where it names nobody, or several.
    fn session(&self, name: &str) -> Result<Option<String>, Refusal> {
        let directory = Directory::load(&self.store).map_err(Refusal::from)?;
        let found = directory.resolve(name).unwrap_or_default();
        Ok(<[String; 1]>::try_from(found).ok().map(|[session]| session))
    }

    /// What is said of `read`: to whoever gave the word on the row what was found there, and to its lead that nobody read it. A lead
    /// hears of a finding with the row that rests for it.
    fn tells(&self, ledger: &Ledger, read: &Compared) -> Result<Option<Tell>, PassError> {
        let (order, row) = (read.order, &read.row.row);
        let lead = self.lead(row)?;
        let why = match (&read.failed, read.unquoted) {
            (Some(why), _) => Some(why.clone()),
            (None, 0) => None,
            (None, count) => Some(format!(
                "{count} of what it found quotes no words of the owner's, and is not kept"
            )),
        };
        if let Some(why) = why.filter(|_| read.findings.is_empty()) {
            let text = format!(
                "No separate reader held {row} against {order}, and the row goes on without one: {why}\nCompare them yourself: \
                 `co decision show {order} --said` prints the owner's words."
            );
            return Ok(Some(Tell::notice(lead, text, Wake::Ride)));
        }
        let open = read.findings.iter().filter(|finding| {
            matches!(
                ledger.lack_of(finding, &read.row),
                Some(WordLack::Finding(_))
            )
        });
        let open: Vec<FindingId> = open.map(|finding| finding.id).collect();
        let writer = ledger.writer(order, row).map(|name| self.session(name));
        let writer = writer.transpose()?.flatten();
        let Some(writer) = writer.filter(|writer| *writer != lead) else {
            return Ok(None);
        };
        let lines: String = open
            .iter()
            .map(|id| format!("\n- {}", WordLack::Finding(*id).told(row)))
            .collect();
        let text = format!(
            "A separate reader held {row} against {order}, and the row rests until each of these has its answer:{lines}"
        );
        Ok((!open.is_empty()).then(|| Tell::act(writer, text, Wake::Now)))
    }
}

impl Duty for UnreadRows {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "unread-rows";
    const EVERY: Duration = EVERY;
    type Told = ReadingsHeard;
    type Error = PassError;

    fn next(&self, _now: Timestamp) -> Option<Timestamp> {
        self.due
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let news = PlanNews::of(&self.store, &self.staff, &self.room);
        Ok(Some(Box::new(news)))
    }

    fn pass(
        &mut self,
        told: &mut ReadingsHeard,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.due = None;
        let asks_word = self.settings.now().config.routing.asks_word;
        if !asks_word || self.store.roster()?.hold.is_some() {
            return Ok(Vec::new());
        }
        let mut ledger = Ledger::of(&*self.store)?;
        let unread = self.unread(&ledger, now)?;
        let has_unread = !unread.is_empty();
        let mut tells = self.reads_one(told, unread, now)?;
        if has_unread {
            ledger = Ledger::of(&*self.store)?;
        }
        for read in ledger.read_rows().iter().skip(told.heard) {
            tells.extend(self.tells(&ledger, read)?);
        }
        told.heard = ledger.read_rows().len();
        Ok(tells)
    }
}
