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
    /// The session name of who looked; none for one that nobody took.
    pub by: Option<String>,
    /// When it said so.
    pub at: At,
    /// What it saw.
    pub saw: String,
}

impl Task {
    /// What the last look at `row` came to so far: who has it, or what it saw where the row does not work and nobody took
    /// it since.
    pub fn look_tells(&self, row: &str) -> Option<String> {
        if let Some(look) = self.look_at(row) {
            let waits = look.waits.as_ref();
            let waits =
                waits.map_or(String::new(), |on| format!(", and waits for: {on}"));
            return Some(match &look.holder {
                Some(holder) => format!(
                    "{} looks since {} whether it works{waits}",
                    holder.name, holder.at
                ),
                None => format!("its last look is free since {}{waits}", look.opened),
            });
        }
        let FailedLook { by, at, saw } = self.failed_looks.get(row)?;
        let by = by.as_deref().unwrap_or("somebody");
        Some(format!("{by} saw at {at} that it does not work: {saw}"))
    }

    /// The open look at `row`: its builder has nothing left to do there, so it counts among nobody's rows in work.
    pub fn look_at(&self, row: &str) -> Option<&LastLook> {
        self.last_looks.get(row)
    }

    /// What opens the look at `row` about `requests`; none where the last look there was about the same ones, open or
    /// ended.
    pub fn opens_look(
        &self,
        row: &str,
        requests: BTreeSet<PullRequestRef>,
    ) -> Option<LookOpened> {
        (self.looked_at.get(row) != Some(&requests)).then(|| LookOpened {
            row: row.to_owned(),
            requests,
        })
    }

    /// Takes in what `event` says of a look. A line about one that is not open says nothing.
    pub(crate) fn hears_of_look(&mut self, event: &Event, member: &str) {
        match &event.body {
            Body::LookOpened(opened) => {
                let row = Row::id_of(&opened.row).to_owned();
                self.looked_at.insert(row.clone(), opened.requests.clone());
                let look = LastLook {
                    requests: opened.requests.clone(),
                    opened: event.at,
                    holder: None,
                    waits: None,
                };
                self.last_looks.insert(row, look);
            }
            Body::LookLater(later) => {
                let said = Later {
                    requests: later.requests.clone(),
                    comes: later.comes.clone(),
                    at: event.at,
                };
                let row = Row::id_of(&later.row).to_owned();
                // A look that nobody took yet was opened too early.
                self.last_looks.remove(&row);
                self.looked_at.remove(&row);
                self.later.insert(row, said);
            }
            Body::LookTaken(taken) => {
                if let Some(look) = self.last_looks.get_mut(Row::id_of(&taken.row)) {
                    look.holder = Some(Looker {
                        member: member.to_owned(),
                        name: taken.name.clone(),
                        at: event.at,
                    });
                }
            }
            Body::LookWaits(waits) => {
                if let Some(look) = self.last_looks.get_mut(Row::id_of(&waits.row)) {
                    look.waits = Some(waits.on.clone());
                }
            }
            Body::LookEnded(ended) => {
                let row = Row::id_of(&ended.row);
                let look = self.last_looks.remove(row);
                if let (Some(look), Found::Fails(saw)) = (look, &ended.found) {
                    self.row_takes.shift_remove(row);
                    let failed = FailedLook {
                        by: look.holder.map(|holder| holder.name),
                        at: event.at,
                        saw: saw.clone(),
                    };
                    self.failed_looks.insert(row.to_owned(), failed);
                }
            }
            // Somebody works on the row again, or it is over.
            Body::Taken(taken) => {
                self.last_looks.remove(Row::id_of(&taken.row));
                self.failed_looks.remove(Row::id_of(&taken.row));
            }
            Body::Left(left) => {
                self.last_looks.remove(Row::id_of(&left.row));
            }
            Body::Finished(finished) => {
                self.last_looks.remove(Row::id_of(&finished.row));
                self.failed_looks.remove(Row::id_of(&finished.row));
            }
            _ => {}
        }
    }
}
