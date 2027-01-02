//! The unread rows duty: each row that the separate reader is to hold against an order of the owner's is read, one at a time, as
//! soon as its text or the order is written. Whoever answers for the row hears what was found.

use std::{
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
    store::ReadStore,
    task::Tasks as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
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
/// How long the duty rests after a reading that could not be written down.
const AGAIN: SignedDuration = SignedDuration::from_mins(1);

/// Has the separate reader read one row.
pub trait ComparesRows: Send + Sync {
    /// Holds `row` as it is now against `order` and writes down what was found, or that the reader gave no answer. Refused where
    /// neither could be written.
    fn compare(&self, row: &Subtask, order: DecisionId) -> Result<(), Refusal>;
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
        if !words.holds_rows() {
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
        let (_, lead) = self.staff.led(&row.task, &self.settings.now())?;
        if let Some(why) = &read.failed {
            let text = format!(
                "No separate reader held {row} against {order}, and the row goes on without one: {why}\nCompare them yourself: \
                 `co decision show {order} --said` prints the owner's words."
            );
            let lead = lead.unwrap_or_else(|| TEAM_LEAD.to_owned());
            return Ok(Some(Tell::notice(lead, text, Wake::Ride)));
        }
        let open = read.findings.iter().filter(|finding| {
            matches!(
                ledger.lack_of(finding, &read.row, None),
                Some(WordLack::Finding(_))
            )
        });
        let open: Vec<FindingId> = open.map(|finding| finding.id).collect();
        let writer = ledger.writer(order, row).map(|name| self.session(name));
        let writer = writer.transpose()?.flatten();
        let Some(writer) = writer.filter(|writer| Some(writer) != lead.as_ref()) else {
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
        if let Some((row, order)) = unread.first() {
            match self.reads.compare(row, *order) {
                Ok(()) => self.due = (unread.len() > 1).then_some(now),
                Err(error) => {
                    tracing::warn!(%row, %order, %error, "what a reader found of a row is not written down");
                    self.due = Some(now + AGAIN);
                }
            }
            ledger = Ledger::of(&*self.store)?;
        }
        let mut tells = Vec::new();
        for read in ledger.read_rows().iter().skip(told.heard) {
            tells.extend(self.tells(&ledger, read)?);
        }
        told.heard = ledger.read_rows().len();
        Ok(tells)
    }
}
