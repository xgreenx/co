//! The reminders `co remind` keeps: each open one is told to the manager as its day starts.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use co_core::MANAGER;
use co_ledger::{LogError, Reminder, Reminders};
use co_messages::messages::record::Wake;
use co_store::store::ReadStore;
use co_usage::stamp::UtcDay as _;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::day::NextDay as _;
use crate::duty::{Duty, Tell};

/// The due reminders duty: one pass as each UTC day starts. A reminder added or moved to a day already told of is
/// not told: the manager wrote it that day.
pub struct DueReminders {
    /// The store, whose reminders log it reads.
    pub store: Arc<ReadStore>,
}

/// What the due reminders duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RemindersTold {
    /// When the last pass ran, which told every reminder due by its day. The first pass, with none, tells every
    /// overdue one.
    #[serde(default)]
    pub at: Option<Timestamp>,
}

impl DueReminders {
    /// The notice's line of a reminder: its day, when the manager set it, how often it
    /// was postponed, and what it is for.
    fn line(text: &mut String, reminder: &Reminder) {
        let set = Timestamp::from(reminder.at).utc_day();
        let _ = write!(text, "\n- {}, due {}, set by you on {set}", reminder.id, reminder.due);
        if reminder.postponed > 0 {
            let _ = write!(text, ", postponed {}", reminder.postponed);
        }
        let _ = write!(text, ": {}", reminder.text);
        if let Some(link) = &reminder.link {
            let _ = write!(text, " ({link})");
        }
    }
}

impl Duty for DueReminders {
    const NAME: &'static str = "reminders";
    type Told = RemindersTold;
    type Error = LogError;

    /// Until the next UTC day starts.
    fn every(&self, now: Timestamp) -> Duration {
        now.until_next_day()
    }

    fn pass(&mut self, told: &mut RemindersTold, now: Timestamp) -> Result<Vec<Tell>, LogError> {
        let (today, last) = (now.utc_day(), told.at.map(|at| at.utc_day()));
        let reminders = Reminders::of(&*self.store)?;
        let mut text = String::new();
        for reminder in reminders.by_due() {
            let due = reminder.due.date();
            if due <= today && last.is_none_or(|last| due > last) {
                DueReminders::line(&mut text, reminder);
            }
        }
        told.at = Some(now);
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let text = format!("Reminders due. End each with `co remind done <id>` or `co remind move <id> <day>`:{text}");
        Ok(vec![Tell::notice(MANAGER, text, Wake::Now)])
    }
}
