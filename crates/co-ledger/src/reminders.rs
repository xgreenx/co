//! Dated reminders for the owner, which the manager adds and marks done and the board shows; and the later looks at rows
//! which their members add: whether what was seen working still does, or a first one once there is something to see. One log outside every task, `reminders/events.jsonl` on the tasks branch.

use co_core::{
    At,
    Refusal,
    ReminderId,
    blank,
    pattern,
};
use co_store::{
    log::LogRow,
    order::Subtask,
    task::Tasks,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::BTreeMap,
    fmt,
    str::FromStr,
    sync::LazyLock,
};

use crate::{
    day::Day,
    log::{
        LogError,
        Rows,
        Version,
    },
};

/// A link written into a reminder's text, as reminders written before they kept one apart carry it: "…: <url>" or
/// "… (<url>)".
static LINK_IN_TEXT: LazyLock<Regex> =
    pattern!(r"\s*(?::\s*|\(\s*)(https://\S+?)\s*\)?\s*$");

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
    /// For a later look, at what and whose; none for a reminder of the owner's, which alone the board shows.
    #[serde(skip)]
    pub look: Option<Look>,
}

/// A later look at a row: its text says what to see and the number to compare it with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// The row.
    pub row: Subtask,
    /// The name of the member who wrote it.
    pub by: String,
    /// Their role: another member of it looks where they are gone.
    pub role: String,
}

/// What a later look found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Found {
    /// It still works, and this was seen.
    Works(String),
    /// It does not: the finding.
    Fails(String),
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Found::Works(seen) => write!(f, "still works: {seen}"),
            Found::Fails(finding) => write!(f, "works no more: {finding}"),
        }
    }
}

/// The open reminders, each one added less each one done, by id, and how many were ever added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reminders {
    open: BTreeMap<ReminderId, Reminder>,
    /// The later looks that were taken, each with what it found, in the order they ended.
    looked: Vec<(Reminder, Found)>,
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

impl Rows for Line {
    const LOG: &'static str = Self::FOLDER;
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
    Done {
        at: At,
        id: ReminderId,
        /// What a later look found.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        found: Option<Found>,
    },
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look: Option<Look>,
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
            look,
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
            look,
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
        for Line { row, .. } in Line::rows(log)? {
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
                Row::Done { id, found, .. } => {
                    let closed = reminders.open.remove(&id);
                    reminders.looked.extend(closed.zip(found));
                }
            }
        }
        Ok(reminders)
    }
}

impl Reminders {
    /// The reminders the store's log records.
    pub fn of(tasks: &(impl Tasks + ?Sized)) -> Result<Reminders, LogError> {
        Line::log_text(tasks)?.parse()
    }

    /// The open reminders of the owner, soonest due first, then by id.
    pub fn by_due(&self) -> Vec<&Reminder> {
        self.sorted(|reminder| reminder.look.is_none())
    }

    /// The later looks that nobody took yet, in the same order, each with whose it is.
    pub fn looks(&self) -> Vec<(&Reminder, &Look)> {
        let looks = self.sorted(|reminder| reminder.look.is_some()).into_iter();
        looks
            .filter_map(|reminder| Some((reminder, reminder.look.as_ref()?)))
            .collect()
    }

    /// The later looks at rows of `task` that were taken, each with what it found, the last first.
    pub fn looked<'r>(
        &'r self,
        task: &'r str,
    ) -> impl Iterator<Item = (&'r Look, &'r Found)> {
        let looked = self.looked.iter().rev();
        let looked =
            looked.filter_map(|(reminder, found)| Some((reminder.look.as_ref()?, found)));
        looked.filter(move |(look, _)| look.row.task.as_str() == task)
    }

    fn sorted(&self, of: impl Fn(&Reminder) -> bool) -> Vec<&Reminder> {
        let mut due: Vec<&Reminder> =
            self.open.values().filter(|reminder| of(reminder)).collect();
        due.sort_by_key(|r| (r.due, r.id));
        due
    }

    /// A new reminder due on `due` about `link`, added `now`, and the line that records it; its id counts every
    /// reminder ever added, so a done one's id is never given again.
    pub fn add(
        &self,
        due: Day,
        text: &str,
        link: Option<&str>,
        now: At,
    ) -> Result<(Reminder, Line), Refusal> {
        Reminders::added(Reminder {
            id: ReminderId::after(self.added),
            due,
            text: text.trim().to_owned(),
            at: now,
            link: link.filter(|link| !link.is_empty()).map(str::to_owned),
            postponed: 0,
            look: None,
        })
    }

    /// A later look, as [`Reminders::add`] makes a reminder: `text` is what to see on `due`, and the number to compare it
    /// with.
    pub fn add_look(
        &self,
        due: Day,
        text: &str,
        look: Look,
        now: At,
    ) -> Result<(Reminder, Line), Refusal> {
        Reminders::added(Reminder {
            id: ReminderId::after(self.added),
            due,
            text: text.trim().to_owned(),
            at: now,
            link: None,
            postponed: 0,
            look: Some(look),
        })
    }

    /// `reminder` and the line that adds it.
    fn added(reminder: Reminder) -> Result<(Reminder, Line), Refusal> {
        if reminder.text.is_empty() {
            return Err(Refusal::new("a reminder needs its text"));
        }
        let Reminder {
            id,
            due,
            text,
            at,
            link,
            look,
            ..
        } = reminder.clone();
        let added = Added {
            at,
            id,
            due,
            text,
            link,
            look,
        };
        let line = Line {
            v: Version,
            row: Row::Added(added),
        };
        Ok((reminder, line))
    }

    /// The open reminder `id` postponed to `due` at `now`, and the line that records it; the board counts how often
    /// it was postponed.
    pub fn postpone(
        &self,
        id: ReminderId,
        due: Day,
        now: At,
    ) -> Result<(Reminder, Line), Refusal> {
        let mut moved = self.open(id)?.clone();
        moved.postpone(due);
        let line = Line {
            v: Version,
            row: Row::Moved { at: now, id, due },
        };
        Ok((moved, line))
    }

    /// The open reminder `id`, marked done at `now`, and the line that records it. A later look ends with what it `found`,
    /// and nothing else does.
    pub fn close(
        &self,
        id: ReminderId,
        found: Option<Found>,
        now: At,
    ) -> Result<(Reminder, Line), Refusal> {
        let closed = self.open(id)?.clone();
        match (&closed.look, &found) {
            (Some(look), None) => {
                return Err(Refusal::new(format!(
                    "{id} is a later look at {}: say what it showed with `--seen \"<what>\"`, or `--fails \"<finding>\"`",
                    look.row
                )));
            }
            (None, Some(_)) => {
                return Err(Refusal::new(format!(
                    "{id} is no later look: it ends without a finding"
                )));
            }
            (Some(_), Some(Found::Works(said) | Found::Fails(said)))
                if said.trim().is_empty() =>
            {
                return Err(Refusal::new("say what the look showed"));
            }
            _ => {}
        }
        let line = Line {
            v: Version,
            row: Row::Done { at: now, id, found },
        };
        Ok((closed, line))
    }

    /// The open reminder `id`, or a refusal naming the open ones.
    pub fn open(&self, id: ReminderId) -> Result<&Reminder, Refusal> {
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
