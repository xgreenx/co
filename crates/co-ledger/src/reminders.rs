//! Dated reminders for the owner: the manager adds them and marks them done, and the board shows the open ones. One log
//! outside every task, `reminders/events.jsonl` on the tasks branch.

use co_core::{At, Refusal, ReminderId, pattern};
use co_store::log::{self, LogRow};
use co_store::task::Tasks;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::LazyLock;

use crate::blank;
use crate::day::Day;
use crate::log::{Log, LogError, Version};

const LOG: Log = Log { folder: Line::FOLDER };

/// A link written into a reminder's text, as reminders written before they kept one apart carry it: "…: <url>" or
/// "… (<url>)".
static LINK_IN_TEXT: LazyLock<Regex> = pattern!(r"\s*(?::\s*|\(\s*)(https://\S+?)\s*\)?\s*$");

/// A reminder: when it is due, its short text, the link it is about, when it was added, and how often it was
/// postponed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reminder {
    /// Its id.
    pub id: ReminderId,
    /// The day it is due.
    pub due: Day,
    /// What to do.
    pub text: String,
    /// When it was added.
    pub at: At,
    /// The issue or PR it is about; the board reads none as `""`.
    #[serde(serialize_with = "blank::serialize")]
    pub link: Option<String>,
    /// How often it was moved to a later day.
    pub postponed: u32,
}

/// The open reminders, each one added less each one done, by id, and how many were ever added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reminders {
    open: BTreeMap<ReminderId, Reminder>,
    added: u32,
}

/// A line of the reminders log, which only a change of the [`Reminders`] makes.
#[derive(Debug, Serialize, Deserialize)]
pub struct Line {
    v: Version,
    #[serde(flatten)]
    row: Row,
}

impl LogRow for Line {
    const FOLDER: &'static str = "reminders";
}

impl log::Log for Reminders {
    type Row = Line;
}

/// What a line of the reminders log records.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Row {
    /// A reminder added.
    Added(Added),
    /// A reminder postponed to `due`.
    Moved { at: At, id: ReminderId, due: Day },
    /// A reminder done: it leaves the board and stays in the log.
    Done { at: At, id: ReminderId },
}

/// A reminder added; lines written before reminders kept a link apart have none.
#[derive(Debug, Serialize, Deserialize)]
struct Added {
    at: At,
    id: ReminderId,
    due: Day,
    text: String,
    #[serde(default, with = "blank")]
    link: Option<String>,
}

impl From<Added> for Reminder {
    /// The reminder an `added` row records: a link written into its text, with none kept apart, comes out of it.
    fn from(
        Added {
            at,
            id,
            due,
            text,
            link,
        }: Added,
    ) -> Reminder {
        let (text, link) = match (link, LINK_IN_TEXT.captures(&text)) {
            (None, Some(found)) => {
                let start = found.get(0).map_or(text.len(), |whole| whole.start());
                (
                    text[..start].to_owned(),
                    found.get(1).map(|url| url.as_str().to_owned()),
                )
            }
            (link, _) => (text, link),
        };
        Reminder {
            id,
            due,
            text,
            at,
            link,
            postponed: 0,
        }
    }
}

impl Reminder {
    /// Moves it to `due`, once more postponed.
    fn postpone(&mut self, due: Day) {
        self.due = due;
        self.postponed += 1;
    }
}

impl FromStr for Reminders {
    type Err = LogError;

    /// The reminders the log's text records.
    fn from_str(log: &str) -> Result<Self, Self::Err> {
        let mut reminders = Reminders::default();
        for Line { row, .. } in LOG.rows(log)? {
            match row {
                Row::Added(added) => {
                    reminders.added += 1;
                    reminders.open.insert(added.id, added.into());
                }
                Row::Moved { id, due, .. } => {
                    if let Some(reminder) = reminders.open.get_mut(&id) {
                        reminder.postpone(due);
                    }
                }
                Row::Done { id, .. } => {
                    reminders.open.remove(&id);
                }
            }
        }
        Ok(reminders)
    }
}

impl Reminders {
    /// The reminders the store's log records.
    pub fn of(tasks: &(impl Tasks + ?Sized)) -> Result<Reminders, LogError> {
        LOG.text(tasks)?.parse()
    }

    /// The open reminders, soonest due first, then by id.
    pub fn by_due(&self) -> Vec<&Reminder> {
        let mut due: Vec<&Reminder> = self.open.values().collect();
        due.sort_by_key(|r| (r.due, r.id));
        due
    }

    /// A new reminder due on `due` about `link`, added `now`, and the line that records it; its id counts every
    /// reminder ever added, so a done one's id is never given again.
    pub fn add(&self, due: Day, text: &str, link: Option<&str>, now: At) -> Result<(Reminder, Line), Refusal> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Refusal::new("a reminder needs its text"));
        }
        let id = ReminderId::after(self.added);
        let link = link.filter(|link| !link.is_empty()).map(str::to_owned);
        let line = Line {
            v: Version,
            row: Row::Added(Added {
                at: now,
                id,
                due,
                text: text.to_owned(),
                link: link.clone(),
            }),
        };
        let reminder = Reminder {
            id,
            due,
            text: text.to_owned(),
            at: now,
            link,
            postponed: 0,
        };
        Ok((reminder, line))
    }

    /// The open reminder `id` postponed to `due` at `now`, and the line that records it; the board counts how often
    /// it was postponed.
    pub fn postpone(&self, id: ReminderId, due: Day, now: At) -> Result<(Reminder, Line), Refusal> {
        let mut moved = self.open(id)?.clone();
        moved.postpone(due);
        let line = Line {
            v: Version,
            row: Row::Moved { at: now, id, due },
        };
        Ok((moved, line))
    }

    /// The open reminder `id`, marked done at `now`, and the line that records it.
    pub fn close(&self, id: ReminderId, now: At) -> Result<(Reminder, Line), Refusal> {
        let closed = self.open(id)?.clone();
        let line = Line {
            v: Version,
            row: Row::Done { at: now, id },
        };
        Ok((closed, line))
    }

    /// The open reminder `id`, or a refusal naming the open ones.
    fn open(&self, id: ReminderId) -> Result<&Reminder, Refusal> {
        self.open.get(&id).ok_or_else(|| {
            let open: Vec<String> = self.open.keys().map(ToString::to_string).collect();
            let open = match open.is_empty() {
                true => "none".to_owned(),
                false => open.join(", "),
            };
            Refusal::new(format!("{id} is done or unknown; open: {open}"))
        })
    }
}
