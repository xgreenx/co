//! The look at a plan row whose work is merged: whether it works live, seen by somebody other than its builder.

use std::collections::BTreeSet;

use co_core::{
    At,
    Body,
    Event,
    Found,
    LookOpened,
    PullRequestRef,
};

use super::Task;
use crate::plan::Row;

/// The open look at a plan row. The row's last take names who built it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastLook {
    /// The merged requests it is about.
    pub requests: BTreeSet<PullRequestRef>,
    /// Since when it is open.
    pub opened: At,
    /// Who has it; none while it is free.
    pub holder: Option<Looker>,
    /// What it waits for, as its holder said: what it has to see has not happened yet.
    pub waits: Option<String>,
}

/// The word of a row's builder that more is to come there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Later {
    /// The requests that were merged then: another merge ends the word.
    pub requests: BTreeSet<PullRequestRef>,
    /// What comes.
    pub comes: String,
    /// When it was said.
    pub at: At,
}

/// A member that took a look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Looker {
    /// Its id.
    pub member: String,
    /// Its session name.
    pub name: String,
    /// When it took the look.
    pub at: At,
}

/// A look that showed that a row does not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedLook {
    /// The merged requests it was about.
    pub requests: BTreeSet<PullRequestRef>,
    /// The session name of who looked; none for one that nobody took.
    pub by: Option<String>,
    /// When it said so.
    pub at: At,
    /// What it saw.
    pub saw: String,
}

/// The last look at a plan row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowLook {
    /// It is open.
    Open(LastLook),
    /// It showed that the row does not work, and nobody took the row since.
    Failed(FailedLook),
    /// It is over; it was about these merged requests.
    Over(BTreeSet<PullRequestRef>),
}

impl RowLook {
    /// The merged requests it is about.
    fn requests(&self) -> &BTreeSet<PullRequestRef> {
        match self {
            RowLook::Open(look) => &look.requests,
            RowLook::Failed(look) => &look.requests,
            RowLook::Over(requests) => requests,
        }
    }
}

impl Task {
    /// What the last look at `row` came to so far: who has it, or what it saw where the row does not work and nobody took
    /// it since.
    pub fn look_tells(&self, row: &str) -> Option<String> {
        match self.row_looks.get(row)? {
            RowLook::Open(look) => {
                let waits = look.waits.as_ref();
                let waits =
                    waits.map_or(String::new(), |on| format!(", and waits for: {on}"));
                Some(match &look.holder {
                    Some(holder) => format!(
                        "{} looks since {} whether it works{waits}",
                        holder.name, holder.at
                    ),
                    None => {
                        format!("its last look is free since {}{waits}", look.opened)
                    }
                })
            }
            RowLook::Failed(FailedLook { by, at, saw, .. }) => {
                let by = by.as_deref().unwrap_or("somebody");
                Some(format!("{by} saw at {at} that it does not work: {saw}"))
            }
            RowLook::Over(_) => None,
        }
    }

    /// What whoever may take `row` reads of it where a look found that it does not work and nobody took it since: that it is
    /// built, and the first line of what was found.
    pub fn reopened(&self, row: &str) -> Option<String> {
        let RowLook::Failed(look) = self.row_looks.get(row)? else {
            return None;
        };
        let found = look.saw.lines().next().unwrap_or_default();
        Some(format!("built; the last look found: {found}"))
    }

    /// The open look at `row`: its builder has nothing left to do there, so it counts among nobody's rows in work.
    pub fn open_look(&self, row: &str) -> Option<&LastLook> {
        match self.row_looks.get(row)? {
            RowLook::Open(look) => Some(look),
            _ => None,
        }
    }

    /// Whether `member`, called `name`, ever took `row`, so it does not look at it: by its id, or by its name where it was
    /// hired anew since.
    pub fn built_by(&self, row: &Row, member: &str, name: &str) -> bool {
        self.has_held(row, member) || self.took(row.id(), member, Some(name))
    }

    /// The rows with an open look, by id.
    pub fn looked_rows(&self) -> impl Iterator<Item = &str> {
        let open =
            |(row, look): (_, &RowLook)| matches!(look, RowLook::Open(_)).then_some(row);
        self.row_looks.iter().filter_map(open).map(String::as_str)
    }

    /// The rows that a look found not to work and that nobody took since, by id.
    pub fn failed_rows(&self) -> impl Iterator<Item = &str> {
        let failed = |(row, look): (_, &RowLook)| {
            matches!(look, RowLook::Failed(_)).then_some(row)
        };
        self.row_looks.iter().filter_map(failed).map(String::as_str)
    }

    /// What opens the look at `row` about `requests`; none where the last look there was about the same ones, open or
    /// ended.
    pub fn opens_look(
        &self,
        row: &str,
        requests: BTreeSet<PullRequestRef>,
    ) -> Option<LookOpened> {
        let last = self.row_looks.get(row).map(RowLook::requests);
        (last != Some(&requests)).then(|| LookOpened {
            row: row.to_owned(),
            requests,
        })
    }

    /// The open look at the row that `named` gives, to change it.
    fn changes_look(&mut self, named: &str) -> Option<&mut LastLook> {
        match self.row_looks.get_mut(Row::id_of(named))? {
            RowLook::Open(look) => Some(look),
            _ => None,
        }
    }

    /// The look at the row that `named` gives is over, whatever it came to.
    fn ends_look(&mut self, named: &str) {
        if let Some(look) = self.row_looks.get_mut(Row::id_of(named)) {
            *look = RowLook::Over(look.requests().clone());
        }
    }

    /// Takes in what `event` says of a look. A line about one that is not open says nothing.
    pub(crate) fn hears_of_look(&mut self, event: &Event, member: &str) {
        match &event.body {
            Body::LookOpened(opened) => {
                let look = LastLook {
                    requests: opened.requests.clone(),
                    opened: event.at,
                    holder: None,
                    waits: None,
                };
                let row = Row::id_of(&opened.row).to_owned();
                self.row_looks.insert(row, RowLook::Open(look));
            }
            Body::LookLater(later) => {
                let said = Later {
                    requests: later.requests.clone(),
                    comes: later.comes.clone(),
                    at: event.at,
                };
                let row = Row::id_of(&later.row).to_owned();
                // A look that nobody took yet was opened too early: the same merges open it again.
                self.row_looks.remove(&row);
                self.later.insert(row, said);
            }
            Body::LookTaken(taken) => {
                if let Some(look) = self.changes_look(&taken.row) {
                    look.holder = Some(Looker {
                        member: member.to_owned(),
                        name: taken.name.clone(),
                        at: event.at,
                    });
                }
            }
            Body::LookWaits(waits) => {
                if let Some(look) = self.changes_look(&waits.row) {
                    look.waits = Some(waits.on.clone());
                }
            }
            Body::LookEnded(ended) => {
                let row = Row::id_of(&ended.row);
                let Some(look) = self.open_look(row).cloned() else {
                    return;
                };
                let look = match &ended.found {
                    Found::Works(_) => RowLook::Over(look.requests),
                    Found::Fails(saw) => {
                        self.row_takes.shift_remove(row);
                        RowLook::Failed(FailedLook {
                            requests: look.requests,
                            by: look.holder.map(|holder| holder.name),
                            at: event.at,
                            saw: saw.clone(),
                        })
                    }
                };
                self.row_looks.insert(row.to_owned(), look);
            }
            // Somebody works on the row again, or it is over.
            Body::Taken(taken) => self.ends_look(&taken.row),
            Body::Finished(finished) => self.ends_look(&finished.row),
            // A row that failed is let go of right after its look, and stays failed.
            Body::Left(left) if self.open_look(Row::id_of(&left.row)).is_some() => {
                self.ends_look(&left.row);
            }
            _ => {}
        }
    }
}
