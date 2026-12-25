//! The reminders `co remind` keeps: each open one of the owner's is told to the manager as its day starts, and each later
//! look to its member, from its day on each day until it ends.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use co_core::MANAGER;
use co_ledger::reminders::Look;
use co_ledger::{LogError, Reminder, Reminders};
use co_messages::messages::record::Wake;
use co_store::roster::{Roster, RosterError};
use co_store::store::ReadStore;
use co_usage::stamp::UtcDay as _;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use thiserror::Error;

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

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum RemindersError {
    /// The reminders did not read.
    #[error(transparent)]
    Log(#[from] LogError),
    /// The roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
}

impl DueReminders {
    /// What asks for each of the later looks due by `today`: their writer, or a member of their role once they are gone.
    fn looks(&self, reminders: &Reminders, today: Date) -> Result<Vec<Tell>, RosterError> {
        let due = reminders.looks().into_iter();
        let due: Vec<(&Reminder, &Look)> = due.filter(|(reminder, _)| reminder.due.date() <= today).collect();
        if due.is_empty() {
            return Ok(Vec::new());
        }
        let roster = Roster::of(&*self.store)?;
        let tells = due.into_iter().map(|(Reminder { id, text, .. }, Look { row, by, role })| {
            let address = match roster.member(by) {
                Some(_) => by,
                None => role,
            };
            let text = format!(
                "The later look at {row} is due, {id}: {text}\nLook once, some 15 minutes. It still works: `co remind done \
                 {id} --seen \"<what you looked at and the number>\"`. It does not: `co remind done {id} --fails \"<the \
                 finding>\"`, which the lead of its task hears."
            );
            Tell::notice(address, text, Wake::Now)
        });
        Ok(tells.collect())
    }
}

impl Duty for DueReminders {
    const NAME: &'static str = "reminders";
    type Told = RemindersTold;
    type Error = RemindersError;

    /// Until the next UTC day starts.
    fn every(&self, now: Timestamp) -> Duration {
        now.until_next_day()
    }

    fn pass(&mut self, told: &mut RemindersTold, now: Timestamp) -> Result<Vec<Tell>, RemindersError> {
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
        // Once a day, however often the daemon starts.
        let mut tells = match last.is_none_or(|last| today > last) {
            true => self.looks(&reminders, today)?,
            false => Vec::new(),
        };
        if text.is_empty() {
            return Ok(tells);
        }
        let text = format!("Reminders due. End each with `co remind done <id>` or `co remind move <id> <day>`:{text}");
        tells.push(Tell::notice(MANAGER, text, Wake::Now));
        Ok(tells)
    }
}
