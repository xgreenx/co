//! The look at a plan row whose work is merged: whether it works live, seen by somebody other than its builder.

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
    Found,
    LookOpened,
    NamesChange,
    OneLine as _,
    PartSeen,
    SeenOnce,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use super::{
    Of,
    Task,
};
use crate::plan::Row;

/// The most letters of what a look found that a list of rows shows.
const FOUND_SHOWN: usize = 150;
/// How long after a word that a look waits for an event somebody looks again.
const UNTOLD: SignedDuration = SignedDuration::from_hours(24);

/// The open look at a plan row. The row's last take names who built it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastLook {
    /// The merged requests it is about.
    pub requests: BTreeSet<ChangeName>,
    /// Since when it is open.
    pub opened: At,
    /// Who has it; none while it is free.
    pub holder: Option<Looker>,
    /// What it waits for, as whoever had it last said: what it has to see had not happened yet.
    pub waits: Option<LookWait>,
    /// The parts of the row that were seen, by it or by the look before at the same requests, where that did not see the row
    /// work whole: it is about the others alone.
    pub seen: Vec<PartSeen>,
}

/// What a look waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookWait {
    /// What has to happen or stand first.
    pub on: String,
    /// When it can be seen; none where nobody said.
    pub seen: Option<SeenOnce>,
    /// When it was said.
    pub at: At,
}

impl LookWait {
    /// When somebody looks again. Nobody tells of an event, so that is looked for after a day.
    pub fn due(&self) -> Timestamp {
        match self.seen {
            Some(SeenOnce::At(at)) => at.into(),
            Some(SeenOnce::Event(_)) | None => Timestamp::from(self.at) + UNTOLD,
        }
    }
}

impl fmt::Display for LookWait {
    /// On one line: `a guest, to be seen at 2026-12-24T09:30:00+00:00`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.on.one_line())?;
        match &self.seen {
            Some(seen) => write!(f, ", to be seen {}", seen.to_string().one_line()),
            None => Ok(()),
        }
    }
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

/// A member that took a look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Looker {
    /// Its id.
    pub member: String,
    /// Its session name.
    pub name: String,
    /// When it took the look, or the watcher gave it.
    pub at: At,
    /// The watcher gave it.
    pub given: bool,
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
    /// Whether it saw its row work whole.
    fn is_settled(&self) -> bool {
        !self.found.fails() && self.unsaid.is_empty()
    }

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

/// The parts of a row that an open look still has to see, each with its number among all; none of a row of one part.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartsLeft(Vec<(usize, String)>);

impl PartsLeft {
    /// Whether there is none to answer for apart.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What `co look works` takes to answer for each, a blank before each: ` --seen "2=<what it showed>"`.
    pub fn options(&self) -> String {
        let numbers = self.0.iter().map(|(number, _)| number);
        numbers
            .map(|number| format!(" --seen \"{number}=<what it showed>\""))
            .collect()
    }
}

impl fmt::Display for PartsLeft {
    /// A line each: `2. It prints.`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|(number, says)| writeln!(f, "{number}. {says}"))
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
    Open(LastLook),
    /// It showed that the row does not work, and nobody took the row since.
    Failed(EndedLook),
    /// It ended with what it showed: the row works, or somebody took it since to mend it.
    Over(EndedLook),
    /// It ended without a word, as somebody took the row or it was given up; it was about these merged requests.
    Dropped(BTreeSet<ChangeName>),
}

impl RowLook {
    /// The merged requests it is about.
    fn requests(&self) -> &BTreeSet<ChangeName> {
        match self {
            RowLook::Open(look) => &look.requests,
            RowLook::Failed(look) | RowLook::Over(look) => &look.requests,
            RowLook::Dropped(requests) => requests,
        }
    }
}

impl Task {
    /// What the last look at `row` came to so far: who has it, or who saw what, also once somebody mends it.
    pub fn look_tells(&self, row: &str) -> Option<String> {
        match self.row_looks.get(row)? {
            RowLook::Open(look) => Some(match (&look.holder, &look.waits) {
                (Some(holder), _) => {
                    let Looker { name, at, .. } = holder;
                    format!("{name} looks since {at} whether it works")
                }
                (None, Some(waits)) => format!("its last look waits for: {waits}"),
                (None, None) => format!("its last look is free since {}", look.opened),
            }),
            RowLook::Failed(look) | RowLook::Over(look) => Some(look.to_string()),
            RowLook::Dropped(_) => None,
        }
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

    /// What whoever may take `row` reads of it where a look found that it does not work and nobody took it since: that it is
    /// built, and the first words of what was found.
    pub fn reopened(&self, row: &str) -> Option<String> {
        let RowLook::Failed(look) = self.row_looks.get(row)? else {
            return None;
        };
        let (Found::Works(saw) | Found::Fails(saw)) = &look.found;
        let first = saw.lines().next().unwrap_or_default();
        let first = first.first_words(FOUND_SHOWN);
        Some(format!("built; the last look found: {first}"))
    }

    /// The open look at `row`: its builder has nothing left to do there, so it counts among nobody's rows in work.
    pub fn open_look(&self, row: &str) -> Option<&LastLook> {
        match self.row_looks.get(row)? {
            RowLook::Open(look) => Some(look),
            _ => None,
        }
    }

    /// Whether `member`, called `name`, ever took `row`, so it does not look at it: by its id, or by its name where it was
    /// hired anew since. Or it said that its requests built the row beside its own, or wrote one that the open look there is
    /// about.
    pub fn built_by(&self, row: &Row, member: &str, name: &str) -> bool {
        let look = self.open_look(row.id());
        let wrote = |look: &LastLook| {
            let mut requests = look.requests.iter();
            requests.any(|request| self.has_written(request, member))
        };
        self.has_held(row, member)
            || self.took(row.id(), member, Some(name))
            || self
                .built_beside
                .get(row.id())
                .is_some_and(|members| members.contains(member))
            || look.is_some_and(wrote)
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
    /// ended, or saw that the row does not work with each of them.
    pub fn opens_look(
        &self,
        row: &str,
        requests: BTreeSet<ChangeName>,
    ) -> Option<LookOpened> {
        let last = self.row_looks.get(row).map(RowLook::requests);
        let looked = last == Some(&requests) || self.is_unmended(row, &requests);
        (!looked).then(|| LookOpened {
            row: row.to_owned(),
            requests: requests.into(),
        })
    }

    /// What opens a look at `row` about `requests` whatever the last one there came to; none while one is open, or without
    /// a request.
    pub fn opens_again(
        &self,
        row: &str,
        requests: BTreeSet<ChangeName>,
    ) -> Option<LookOpened> {
        let opens = self.open_look(row).is_none() && !requests.is_empty();
        opens.then(|| LookOpened {
            row: row.to_owned(),
            requests: requests.into(),
        })
    }

    /// Whether the last look at `row` saw that it works with `requests`.
    pub fn works_with(&self, row: &str, requests: &BTreeSet<ChangeName>) -> bool {
        matches!(
            self.row_looks.get(row),
            Some(RowLook::Over(look)) if !look.found.fails() && look.requests == *requests
        )
    }

    /// The merged requests that were linked for the work of `row`, whoever had it then.
    pub fn merged_for(&self, row: &str) -> BTreeSet<ChangeName> {
        self.requests_with_rows(Of::Work)
            .filter(|(pr, rows)| rows.iter().any(|one| one == row) && self.merged(*pr))
            .map(|(pr, _)| pr.clone())
            .collect()
    }

    /// The parts of `row` that a look at it answers for, seen or not, each once: of a row that ended, the sentences it ended
    /// with that no other row has; else each sentence of its text.
    pub fn looked_parts(&self, row: &Row) -> Vec<String> {
        let mut ends = self
            .events
            .iter()
            .rev()
            .filter_map(|event| match &event.body {
                Body::Finished(end) if end.row == row.id() => Some(&end.parts),
                _ => None,
            });
        let mut parts = match ends.next().filter(|parts| row.ended() && !parts.is_empty())
        {
            Some(parts) => {
                let own = parts.iter().filter(|part| part.row.is_none());
                own.map(|part| part.says.clone()).collect()
            }
            None => row.sentences(),
        };
        let mut once = BTreeSet::new();
        parts.retain(|says| once.insert(says.clone()));
        parts
    }

    /// The parts of `row` that its open look still has to see.
    pub fn parts_left(&self, row: &Row) -> PartsLeft {
        let parts = self.looked_parts(row);
        let look = self.open_look(row.id()).filter(|_| parts.len() > 1);
        let left = look.map(|look| {
            let unseen = |says: &str| look.seen.iter().all(|part| part.says != says);
            let parts = (1..).zip(parts).filter(|(_, says)| unseen(says));
            parts.collect()
        });
        PartsLeft(left.unwrap_or_default())
    }

    /// The last look at `row`, once it ended with what it showed.
    pub fn ended_look(&self, row: &str) -> Option<&EndedLook> {
        match self.row_looks.get(row)? {
            RowLook::Failed(look) | RowLook::Over(look) => Some(look),
            RowLook::Open(_) | RowLook::Dropped(_) => None,
        }
    }

    /// The last looks that found a row not to work, or that said nothing of a part of it, each with the row's id, also where
    /// somebody took the row since.
    pub fn unsettled_looks(&self) -> impl Iterator<Item = (&str, &EndedLook)> {
        let ended = self
            .row_looks
            .keys()
            .filter_map(|row| Some((row.as_str(), self.ended_look(row)?)));
        ended.filter(|(_, look)| !look.is_settled())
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
            *look = match look.clone() {
                RowLook::Open(open) => RowLook::Dropped(open.requests),
                RowLook::Failed(ended) => RowLook::Over(ended),
                ended => ended,
            };
        }
    }

    /// Takes in what `event` says of a look. A line about one that is not open says nothing.
    pub(crate) fn hears_of_look(&mut self, event: &Event, member: &str) {
        match &event.body {
            Body::LookOpened(opened) => {
                let row = Row::id_of(&opened.row).to_owned();
                let requests: BTreeSet<ChangeName> = opened
                    .requests
                    .of(&*self)
                    .map(|pr| pr.first().into_owned())
                    .collect();
                let last = self
                    .ended_look(&row)
                    .filter(|last| !last.is_settled() && last.requests == requests);
                let look = LastLook {
                    seen: last.map_or(Vec::new(), |last| last.shown.clone()),
                    requests,
                    opened: event.at,
                    holder: None,
                    waits: None,
                };
                self.row_looks.insert(row, RowLook::Open(look));
            }
            Body::Finished(end) if end.beside.is_some() => {
                self.built_beside
                    .entry(Row::id_of(&end.row).to_owned())
                    .or_default()
                    .insert(member.to_owned());
            }
            Body::LookLater(later) => {
                let said = Later {
                    requests: later
                        .requests
                        .of(&*self)
                        .map(|pr| pr.first().into_owned())
                        .collect(),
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
                        given: false,
                    });
                }
            }
            Body::LookGiven(given) => {
                if let Some(look) = self.changes_look(&given.row) {
                    look.holder = Some(Looker {
                        member: given.member.clone(),
                        name: given.name.clone(),
                        at: event.at,
                        given: true,
                    });
                }
            }
            Body::LookWaits(waits) => {
                if let Some(look) = self.changes_look(&waits.row) {
                    look.holder = None;
                    look.waits = Some(LookWait {
                        on: waits.on.clone(),
                        seen: waits.seen.clone(),
                        at: event.at,
                    });
                    look.seen.retain(|part| {
                        waits.shown.iter().all(|shown| shown.says != part.says)
                    });
                    look.seen.extend(waits.shown.iter().cloned());
                }
            }
            Body::LookEnded(ended) => {
                let row = Row::id_of(&ended.row);
                let Some(look) = self.open_look(row).cloned() else {
                    return;
                };
                let seen = EndedLook {
                    requests: look.requests,
                    by: look.holder.map(|holder| holder.name),
                    at: event.at,
                    found: ended.found.clone(),
                    shown: ended.shown.clone(),
                    unsaid: ended.unsaid.clone(),
                };
                let look = if ended.found.fails() {
                    self.row_takes.shift_remove(row);
                    RowLook::Failed(seen)
                } else {
                    RowLook::Over(seen)
                };
                self.row_looks.insert(row.to_owned(), look);
            }
            // Somebody works on the row again, or it is over.
            Body::Taken(taken) => self.ends_look(&taken.row),
            // A row is done at its last merge, and its look goes on beside it.
            Body::Finished(finished)
                if finished.dropped.is_some()
                    || self.open_look(Row::id_of(&finished.row)).is_none() =>
            {
                self.ends_look(&finished.row);
            }
            // A row that failed is let go of right after its look, and stays failed.
            Body::Left(left) if self.open_look(Row::id_of(&left.row)).is_some() => {
                self.ends_look(&left.row);
            }
            _ => {}
        }
    }
}
