//! The column `after` given to a plan written before it had one: each row's cell holds what its other cells order it
//! after, as `co` read them until then, with what `co` can watch that its old order or its state names; and its state
//! reads as `co` reads a state. A table that has `after` gets the empty columns `points` and `feature` behind it.

use std::ops::Deref;

use jiff::civil::Date;
use serde::Deserialize;

use super::typed::{NOTHING, OPEN, WAITING, retyped, waits};
use super::{FEATURE, NEEDS, Need, Outside, POINTS, Plan, RowState, What, pipes};

/// States that hold a row without saying for what: its lead says it.
const UNSAID: [&str; 3] = ["waiting", "waits", "held"];

/// What a row's state became.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Became {
    /// As written: `co` reads it so, or the row has ended, or its table has no state.
    Kept,
    /// The state it has now.
    Now(String),
    /// Kept for now: it holds the row without saying for what, or notes something on `open`; only its lead can tell
    /// which state it means.
    Unsaid,
}

/// What a row's lead gives it by hand when its plan gets the column `after`, in place of what its cells said.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Given {
    /// The row's task.
    pub task: String,
    /// The row's id.
    pub row: String,
    /// Its `after` cell.
    pub after: Option<Cell>,
    /// Its state.
    pub state: Option<HandState>,
}

/// A cell given by hand: one line without a pipe that markdown does not escape, so it stays one cell of its row.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Cell(String);

/// A text given as a cell that would split its row: it holds a line end or a pipe without `\`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` splits its row: a cell holds no line end, and `\\|` for a pipe")]
pub struct Split(pub String);

impl TryFrom<String> for Cell {
    type Error = Split;

    fn try_from(text: String) -> Result<Self, Split> {
        match text.contains(['\n', '\r']) || pipes(&text).next().is_some() {
            true => Err(Split(text)),
            false => Ok(Cell(text)),
        }
    }
}

/// A state given by hand: `open` or `held (<why>)`, the states a lead writes; `co` alone ends a row or tells it taken.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct HandState(Cell);

/// A text given as a state that a lead does not write.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unstated {
    /// It would split its row.
    #[error(transparent)]
    Split(#[from] Split),
    /// A state `co` gives, or reads as another.
    #[error("`{0}` is no state a lead gives: `open` or `held (<why>)`")]
    Other(String),
}

impl TryFrom<String> for HandState {
    type Error = Unstated;

    fn try_from(text: String) -> Result<Self, Unstated> {
        let cell = Cell::try_from(text)?;
        match retyped(&cell) {
            None => Ok(HandState(cell)),
            Some(_) => Err(Unstated::Other(cell.into())),
        }
    }
}

impl From<HandState> for String {
    fn from(state: HandState) -> String {
        state.0.into()
    }
}

impl Deref for Cell {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<Cell> for String {
    fn from(cell: Cell) -> String {
        cell.0
    }
}

/// A row given by hand that names no one open row of its plan, which leaves the plan as it is.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Ungiven {
    /// The plan has no open row of that word.
    #[error("{task} has no open row {row} in a table without `after`, which its lead gave by hand")]
    Unopen {
        /// The task.
        task: String,
        /// The row it lacks.
        row: String,
    },
    /// The plan has two open rows of that word, so the cells given are for neither.
    #[error("{task} has two open rows {row}, so what its lead gave by hand is for neither: give each its own word")]
    Twice {
        /// The task.
        task: String,
        /// The word of both rows.
        row: String,
    },
}

/// One row of a plan given the column `after`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ordered {
    /// The row's id.
    pub id: String,
    /// Its `after` cell.
    pub after: String,
    /// Its state as written before; none in a table without the column `state`.
    pub was: Option<String>,
    /// What its state became.
    pub state: Became,
}

impl Plan {
    /// The text with the column `after`, ahead of `state`, in each table of rows that lacks it, and an empty `points`
    /// and `feature` behind each `after`, with what each row given `after` became; none where every such table has all
    /// three. A row that has not ended has its state read as a hand write's is, but where its state names what `co` can
    /// watch, which goes to `after` and opens it, and `waiting` or `waits`: open with something named, else held, since
    /// nothing would end that wait. A day counts from `today` on. A row of `given` has its cells as given on the open
    /// row of its word, what its `after` names waited for; one the plan has no open row for, or two, refuses it all.
    pub fn ordered(&self, today: Date, given: &[Given]) -> Result<Option<(String, Vec<Ordered>)>, Ungiven> {
        let rows = self.rows();
        let outside = Outside::default();
        let mut lines: Vec<String> = self.text.split_inclusive('\n').map(str::to_owned).collect();
        let mut found = Vec::new();
        let mut handed = Vec::new();
        let owned = self
            .tables
            .iter()
            .filter(|table| table.header.iter().any(|name| name == "owner"));
        for table in owned.filter(|table| !waits(Some(table))) {
            let state = table.header.iter().position(|name| name == "state");
            let at = state.unwrap_or(table.header.len());
            put(&mut lines[table.rule - 1], |line| {
                inserted(line, at, &format!(" {NEEDS} "))
            });
            put(&mut lines[table.rule], |line| inserted(line, at, "---"));
            for (i, text) in &table.body {
                let Some(row) = rows.iter().find(|row| row.line == text.trim()) else {
                    continue;
                };
                let mut named: Vec<String> = row
                    .needed(&rows, |_| None, &outside)
                    .into_iter()
                    .map(|one| one.need.text)
                    .collect();
                add(&mut named, watched(&row.beside, today, true));
                // An ended row keeps its cells: what its lead gives is for the open row of that word.
                let open = RowState::ended(row).is_none();
                let by_hand = given.iter().find(|one| open && one.row == row.id());
                handed.extend(by_hand.map(|one| one.row.as_str()));
                // What its lead gives the row to wait for is named as much as what its cells say.
                let handed = by_hand
                    .and_then(|one| one.after.as_deref())
                    .filter(|after| *after != NOTHING);
                add(&mut named, handed.map(str::to_owned).into_iter().collect());
                let was = row.state.as_deref().map(str::trim);
                let became = match was.filter(|_| open) {
                    None => Became::Kept,
                    Some(was) => match retyped(was) {
                        None => Became::Kept,
                        Some(now) => {
                            // A link in a note on `open` is the row's own request, not a wait.
                            let noted = was
                                .get(..OPEN.len())
                                .is_some_and(|word| word.eq_ignore_ascii_case(OPEN));
                            let first = was.split_whitespace().next().unwrap_or_default();
                            let waiting = WAITING.is_match(was) || first.eq_ignore_ascii_case("waits");
                            // Only a wait, or a note on `open`, waits for what it names; any other state keeps its hold.
                            let seen = match waiting || noted {
                                true => watched(was, today, !noted),
                                false => Vec::new(),
                            };
                            let opens = !seen.is_empty();
                            add(&mut named, seen);
                            let unsaid = UNSAID.iter().any(|word| was.eq_ignore_ascii_case(word));
                            let endless = waiting && named.is_empty();
                            if opens || (now == OPEN || waiting) && !endless {
                                Became::Now(OPEN.to_owned())
                            } else if unsaid || noted {
                                Became::Unsaid
                            } else if endless {
                                Became::Now(format!("held ({was})"))
                            } else {
                                Became::Now(now)
                            }
                        }
                    },
                };
                let after = match (
                    by_hand.and_then(|one| one.after.clone()).map(String::from),
                    named.is_empty(),
                ) {
                    (Some(after), _) => after,
                    (None, true) => NOTHING.to_owned(),
                    (None, false) => named.join(", "),
                };
                let became = match by_hand.and_then(|one| one.state.clone()).map(String::from) {
                    Some(state) if Some(state.trim()) != was => Became::Now(state),
                    Some(_) => Became::Kept,
                    None => became,
                };
                if let (Some(column), Became::Now(now)) = (state, &became) {
                    put(&mut lines[*i], |line| super::spliced(line, column, now));
                }
                put(&mut lines[*i], |line| inserted(line, at, &format!(" {after} ")));
                found.push(Ordered {
                    id: row.id().to_owned(),
                    after,
                    was: was.map(str::to_owned),
                    state: became,
                });
            }
        }
        for one in given {
            let (task, row) = (one.task.clone(), one.row.clone());
            match handed.iter().filter(|word| **word == one.row).count() {
                0 => return Err(Ungiven::Unopen { task, row }),
                1 => {}
                _ => return Err(Ungiven::Twice { task, row }),
            }
        }
        let text = Plan::from(lines.concat().as_str()).pointed();
        Ok((text != self.text).then_some((text, found)))
    }

    /// The text with the empty columns `points` and `feature`, in that order, behind `after` in each table of rows that
    /// has `after`; one that has either gets the other alone.
    fn pointed(&self) -> String {
        let mut lines: Vec<String> = self.text.split_inclusive('\n').map(str::to_owned).collect();
        for table in &self.tables {
            let column = |heading: &str| table.header.iter().position(|name| name == heading);
            let (Some(_), Some(after)) = (column("owner"), column(NEEDS)) else {
                continue;
            };
            let mut last = after;
            for heading in [POINTS, FEATURE] {
                if let Some(there) = column(heading) {
                    last = there;
                    continue;
                }
                last += 1;
                let mut put = |line: usize, piece: &str| put(&mut lines[line], |line| inserted(line, last, piece));
                put(table.rule - 1, &format!(" {heading} "));
                put(table.rule, "---");
                for (line, _) in &table.body {
                    put(*line, "  ");
                }
            }
        }
        lines.concat()
    }
}

/// What `text` names that `co` watches: a pull request and a release where `links`, a question, a day from `today`
/// on; rows left out.
fn watched(text: &str, today: Date, links: bool) -> Vec<String> {
    let words = text
        .split([' ', ',', ';'])
        .map(|word| word.trim_matches(['(', ')', '[', ']', '`', '*', '<', '>', '.', ':', '"']));
    words
        .filter(|word| !word.is_empty())
        .map(Need::of)
        .filter(|need| match &need.what {
            What::Row { .. } => false,
            What::Day(day) => *day >= today,
            What::Request(_) | What::Release(_) | What::Draft(_) => links,
            What::Question { .. } => true,
        })
        .map(|need| need.text)
        .collect()
}

/// `names` with each of `more` it lacks.
fn add(names: &mut Vec<String>, more: Vec<String>) {
    for name in more {
        if !names.contains(&name) {
            names.push(name);
        }
    }
}

/// `line`, one line of a text with its ending, changed by `change` and ending as before; as it was where `change`
/// gives none.
fn put(line: &mut String, change: impl FnOnce(&str) -> Option<String>) {
    let end = line.trim_end_matches(['\n', '\r']).len();
    if let Some(changed) = change(&line[..end]) {
        line.replace_range(..end, &changed);
    }
}

/// `line`, a table line, with `|` and `piece` put in before its pipe of `column`, so `piece` becomes that column's
/// cell; none where the line has fewer pipes.
fn inserted(line: &str, column: usize, piece: &str) -> Option<String> {
    let at = pipes(line).nth(column)?;
    Some(format!("{}|{piece}{}", &line[..at], &line[at..]))
}
