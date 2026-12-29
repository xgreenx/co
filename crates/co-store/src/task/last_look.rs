//! With which merges a plan row ended, and what was found of it afterwards.
//!
//! The logs also hold looks that a member had at each merged row. What such a look saw is read still; one that is open
//! holds up nothing.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fmt,
};

use co_core::{
    At,
    Beginning,
    Body,
    ChangeName,
    Event,
    Finished,
    Found,
    NamesChange,
    OneLine as _,
    PartSeen,
    PullRequestRef,
};

use super::{
    Of,
    Task,
};
use crate::plan::Row;

/// The most letters of what a look found that a list of rows shows.
const FOUND_SHOWN: usize = 150;

/// An open look of a log, until the line that says what it showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenLook {
    /// The merged requests it is about.
    requests: BTreeSet<ChangeName>,
    /// The session name of who has it.
    holder: Option<String>,
}

/// The word of a row's builder that more is to come there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Later {
    /// The requests that were merged then: another merge ends the word.
    pub requests: BTreeSet<ChangeName>,
    /// What comes.
    pub comes: String,
    /// When it was said.
    pub at: At,
}

/// A look that ended with what it showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedLook {
    /// The merged requests it was about.
    pub requests: BTreeSet<ChangeName>,
    /// The session name of who looked; none for one that nobody took.
    pub by: Option<String>,
    /// When it said so.
    pub at: At,
    /// What it saw, all in all.
    pub found: Found,
    /// What each part of the row showed.
    pub shown: Vec<PartSeen>,
    /// The parts of a row seen to work that nothing was said of.
    pub unsaid: Vec<String>,
}

impl EndedLook {
    /// What it showed of the part `says` of its row, as the end of a line; nothing where it does not name that part.
    pub fn of_part(&self, says: &str) -> String {
        if self.unsaid.iter().any(|part| part == says) {
            return "; nothing was said of it live".to_owned();
        }
        let shown = self.shown.iter().find(|part| part.says == says);
        shown.map_or(String::new(), |part| {
            format!("; seen: {}", part.saw.one_line())
        })
    }
}

impl fmt::Display for EndedLook {
    /// `rel-1 saw at 2026-12-24T09:30:00+00:00 that it works: both rows show`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let by = self.by.as_deref().unwrap_or("somebody");
        let (works, saw) = match &self.found {
            Found::Works(saw) => ("it works", saw),
            Found::Fails(saw) => ("it does not work", saw),
        };
        write!(
            f,
            "{by} saw at {} that {works}: {}",
            self.at,
            saw.one_line()
        )
    }
}

/// The last look at a plan row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowLook {
    /// It is open.
    Open(OpenLook),
    /// It showed that the row does not work, and nobody took the row since.
    Failed(EndedLook),
    /// It ended with what it showed: the row works, or somebody took it since to mend it.
    Over(EndedLook),
}

impl Task {
    /// Who saw what of `row` once it was merged, also once somebody mends it.
    pub fn look_tells(&self, row: &str) -> Option<String> {
        self.ended_look(row).map(ToString::to_string)
    }

    /// The looks that closed a row, each with the row's id, the newest first.
    pub fn closing_looks(&self) -> Vec<(&str, &EndedLook)> {
        let mut looks: Vec<(&str, &EndedLook)> = self
            .row_looks
            .iter()
            .filter_map(|(row, look)| match look {
                RowLook::Over(look) if !look.found.fails() => Some((row.as_str(), look)),
                _ => None,
            })
            .collect();
        looks.sort_by_key(|(_, look)| Reverse(look.at));
        looks
    }

    /// Whether a look saw that `row` does not work with `requests`, those it has now: nothing that mends it is there yet.
    pub fn is_unmended<'r, N: NamesChange + 'r>(
        &self,
        row: &str,
        requests: impl IntoIterator<Item = &'r N>,
    ) -> bool {
        let failed = self.ended_look(row).filter(|look| look.found.fails());
        failed.is_some_and(|look| {
            let mut requests = requests.into_iter();
            requests.all(|pr| look.requests.iter().any(|one| self.is_one(pr, one)))
        })
    }

    /// What whoever may take `row` reads of it where somebody found that it does not work and nobody took it since: that it is
    /// built, and the first words of what was found.
    pub fn reopened(&self, row: &str) -> Option<String> {
        let RowLook::Failed(look) = self.row_looks.get(row)? else {
            return None;
        };
        let (Found::Works(saw) | Found::Fails(saw)) = &look.found;
        let first = saw.lines().next().unwrap_or_default();
        let first = first.first_words(FOUND_SHOWN);
        Some(format!("built, and does not work: {first}"))
    }

    /// The rows that a look found not to work and that nobody took since, by id.
    pub fn failed_rows(&self) -> impl Iterator<Item = &str> {
        let failed = |(row, look): (_, &RowLook)| {
            matches!(look, RowLook::Failed(_)).then_some(row)
        };
        self.row_looks.iter().filter_map(failed).map(String::as_str)
    }

    /// Whether the merges of `requests` end `row`: one of them is no request that its last end named or a member found not
    /// to do. So a row that somebody opened again waits for a new merge.
    pub fn ends_by(&self, row: &str, requests: &BTreeSet<ChangeName>) -> bool {
        let ended = self.ended_with.get(row);
        !requests
            .iter()
            .all(|pr| ended.is_some_and(|ended| ended.contains(pr)))
    }

    /// The merged requests that `row` last ended with, those of a row that another's requests built too.
    pub fn ended_with(&self, row: &str) -> BTreeSet<ChangeName> {
        self.ended_with.get(row).cloned().unwrap_or_default()
    }

    /// The merged requests that were linked for the work of `row`, whoever had it then.
    pub fn merged_for(&self, row: &str) -> BTreeSet<ChangeName> {
        self.requests_with_rows(Of::Work)
            .filter(|(pr, rows)| rows.iter().any(|one| one == row) && self.merged(*pr))
            .map(|(pr, _)| pr.clone())
            .collect()
    }

    /// The last look at `row`, once it ended with what it showed.
    pub fn ended_look(&self, row: &str) -> Option<&EndedLook> {
        match self.row_looks.get(row)? {
            RowLook::Failed(look) | RowLook::Over(look) => Some(look),
            RowLook::Open(_) => None,
        }
    }

    /// What was found of each row that does not work, with the row's id, also where somebody took the row since.
    pub fn failed_looks(&self) -> impl Iterator<Item = (&str, &EndedLook)> {
        let ended = self
            .row_looks
            .keys()
            .filter_map(|row| Some((row.as_str(), self.ended_look(row)?)));
        ended.filter(|(_, look)| look.found.fails())
    }

    /// The open look at the row that `named` gives, to change it.
    fn changes_look(&mut self, named: &str) -> Option<&mut OpenLook> {
        match self.row_looks.get_mut(Row::id_of(named))? {
            RowLook::Open(look) => Some(look),
            _ => None,
        }
    }

    /// Notes the merged requests that `end` names, and those linked for its row.
    fn ends_with(&mut self, end: &Finished) {
        let row = Row::id_of(&end.row);
        let mut requests = self.merged_for(row);
        let named = end.results.iter().flat_map(|text| {
            let change = text.parse::<ChangeName>().ok();
            let linked = PullRequestRef::linked(text)
                .into_iter()
                .map(ChangeName::from);
            change.into_iter().chain(linked)
        });
        let known = named.filter_map(|one| self.first_name(&one.subject()).change());
        requests.extend(known.collect::<Vec<_>>());
        self.ended_with.insert(row.to_owned(), requests);
    }

    /// Somebody works on the row that `named` gives again, or it is over: what was found stands as its history.
    fn ends_look(&mut self, named: &str) {
        let row = Row::id_of(named);
        match self.row_looks.remove(row) {
            Some(RowLook::Failed(ended) | RowLook::Over(ended)) => {
                self.row_looks.insert(row.to_owned(), RowLook::Over(ended));
            }
            Some(RowLook::Open(_)) | None => {}
        }
    }

    /// Takes in what `event` says of a row's end and of what was found of it afterwards.
    pub(crate) fn hears_of_look(&mut self, event: &Event) {
        match &event.body {
            Body::LookOpened(opened) => {
                let requests = opened.requests.of(&*self);
                let look = OpenLook {
                    requests: requests.map(|pr| pr.first().into_owned()).collect(),
                    holder: None,
                };
                let row = Row::id_of(&opened.row).to_owned();
                self.row_looks.insert(row, RowLook::Open(look));
            }
            Body::LookLater(later) => {
                let requests = later.requests.of(&*self);
                let said = Later {
                    requests: requests.map(|pr| pr.first().into_owned()).collect(),
                    comes: later.comes.clone(),
                    at: event.at,
                };
                let row = Row::id_of(&later.row).to_owned();
                // The row ended too early: the same merges end it once the word ran out.
                self.ended_with.remove(&row);
                self.row_looks.remove(&row);
                self.later.insert(row, said);
            }
            Body::LookTaken(taken) => {
                if let Some(look) = self.changes_look(&taken.row) {
                    look.holder = Some(taken.name.clone());
                }
            }
            Body::LookGiven(given) => {
                if let Some(look) = self.changes_look(&given.row) {
                    look.holder = Some(given.name.clone());
                }
            }
            Body::LookWaits(waits) => {
                if let Some(look) = self.changes_look(&waits.row) {
                    look.holder = None;
                }
            }
            Body::LookEnded(ended) => {
                let row = Row::id_of(&ended.row).to_owned();
                let Some(RowLook::Open(look)) = self.row_looks.remove(&row) else {
                    return;
                };
                let seen = EndedLook {
                    requests: look.requests,
                    by: look.holder,
                    at: event.at,
                    found: ended.found.clone(),
                    shown: ended.shown.clone(),
                    unsaid: ended.unsaid.clone(),
                };
                let look = if ended.found.fails() {
                    self.row_takes.shift_remove(&row);
                    let ended = self.ended_with.entry(row.clone()).or_default();
                    ended.extend(seen.requests.iter().cloned());
                    RowLook::Failed(seen)
                } else {
                    RowLook::Over(seen)
                };
                self.row_looks.insert(row, look);
            }
            Body::Taken(taken) => self.ends_look(&taken.row),
            Body::Finished(finished) => {
                if finished.dropped.is_none() {
                    self.ends_with(finished);
                }
                // An open look of an older log goes on beside the end, so that what it showed is read.
                let row = Row::id_of(&finished.row);
                if !matches!(self.row_looks.get(row), Some(RowLook::Open(_))) {
                    self.ends_look(row);
                }
            }
            _ => {}
        }
    }
}
