//! What a hand write of a plan may not say of a row, since `co` alone knows it: a state other than `open`, `dropped` or
//! `held (<why>)`, that a row is done, a take, a wait or a hold for what nothing names, a circle of waits, an owner cell nobody can
//! be offered, a second open row of the same first word, a new or changed row without its points, and one in a table
//! that has no column for its state.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        btree_map::Entry,
    },
    fmt,
    ptr,
    sync::{
        Arc,
        LazyLock,
    },
};

use co_core::{
    company::{
        OWNER,
        OWNER_NAME_WORD,
        OWNER_WORD,
    },
    pattern,
};
use regex::Regex;

use super::{
    DROPPED,
    NEEDS,
    Need,
    OffScale,
    OwnerCell,
    POINTS,
    Plan,
    Points,
    Row,
    RowState,
    Table,
    WHAT,
    What,
    points::scale,
};

/// The state of a row a person holds, with why.
static HELD: LazyLock<Regex> = pattern!(r"(?i)^held \(.+\)$");
/// The states `co` works out from a linked request.
static REVIEW: LazyLock<Regex> = pattern!(r"(?i)^(?:in )?review\b");
/// The state of a row that waits, which its `after` cell says.
static WAITING: LazyLock<Regex> = pattern!(r"(?i)^waiting\b");
/// The state of a row anybody it names may begin.
pub(crate) const OPEN: &str = "open";
/// The heading of the column that says where a row stands.
const STATE: &str = "state";
/// The cell of an `after` column that names nothing.
pub(crate) const NOTHING: &str = "any";

/// A row of a hand write that says what only `co` may, and the line that mends all of it where one can be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    /// The row's id, or the heading of a table.
    pub id: String,
    /// What it says, each fault once.
    pub why: Vec<Untyped>,
    /// The line as it should read, every fault mended; none where one of them has no mend in its cells.
    pub line: Option<String>,
}

/// What a row says that only `co` may.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Untyped {
    /// A state that is neither `open` nor `held (<why>)`, nor the one it had.
    State(String),
    /// That it is done, which `co finish` alone writes.
    Done {
        /// The plan's task.
        task: String,
        /// The row's id.
        row: String,
    },
    /// A take added, changed or taken away.
    Took,
    /// A name in its `after` cell that is no row of any plan, nor a request, release, run or question.
    Unnamed(String),
    /// The owner in its `after` cell, with no question.
    Unasked,
    /// A hold, new or changed, whose words name nothing that `co` can see end; whether they name the owner.
    Endless {
        /// Whether it waits for the owner's word.
        owner: bool,
    },
    /// Waits that come back to it, through these rows.
    Circle(Vec<String>),
    /// An owner cell of none of the forms by which a row is offered.
    Owner,
    /// Another open row of its plan, of this first cell, begins with the same word.
    Twice(String),
    /// A row taken and not ended that the write leaves out.
    Left,
    /// An open row, new or changed, that says not how much work it is.
    Unpointed,
    /// How much work it is in another number, or in words.
    Points(OffScale),
    /// A new open row whose table has columns for plain words, and that says there not what it does.
    Unplain,
    /// A table that had this column of its rows and has it no more.
    Lost(&'static str),
    /// A table of open rows, new or changed, without a column for their state.
    Stateless,
}

impl fmt::Display for Typed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.id)?;
        for why in &self.why {
            write!(f, " {why}")?;
        }
        match &self.line {
            Some(line) => write!(f, " As it should read:\n  {line}"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for Untyped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Untyped::State(state) if WAITING.is_match(state) => write!(
                f,
                "`{state}` is `co`'s to say: name what the row waits for in `after`, and its state is `open`."
            ),
            Untyped::State(state) if REVIEW.is_match(state) => write!(
                f,
                "`{state}` is `co`'s to say once `co pr link` links the row's request; its state is `open`."
            ),
            Untyped::State(state) => write!(
                f,
                "the state `{state}` is none of `open`, `held (<why>)` or the one `co` wrote; a row a person holds \
                 back is `held (<why>)`, with the name of what it waits for."
            ),
            Untyped::Done { task, row } => write!(
                f,
                "`done` is `co finish {task} {row}`'s to write, with what the row leaves: it tells whoever waited for \
                 it. `--result` names what is no merged request."
            ),
            Untyped::Took => f.write_str(
                "`(took …)` is written by `co take` alone, and ended by `co leave` or `co unassign`: keep the cell as \
                 it was.",
            ),
            Untyped::Unnamed(name) => write!(
                f,
                "`after` names `{name}`, which no plan has: a row of this plan by its first word, `T-0001 Row` of \
                 another, a request's or a release's link, a run, `run 128`, or a question, `Q-0001`."
            ),
            Untyped::Unasked => write!(
                f,
                "`after` names {OWNER} without a question: ask it with `co ask`, and name the question, `Q-0001`."
            ),
            Untyped::Endless { owner: true } => write!(
                f,
                "it is held for {OWNER} without a question, so no answer lets it go on: ask it with `co ask`, and write \
                 `held (until Q-0001)` with its number."
            ),
            Untyped::Endless { owner: false } => f.write_str(
                "it is held for nothing that `co` can see end: name another row in `after`, or the request, release, \
                 run or question it is held for, as in `held (until run 128)`. A day is none: do what can be done now, \
                 and keep a date with `co remind`.",
            ),
            Untyped::Circle(rows) => write!(f, "it waits for itself: {}.", rows.join(" → ")),
            Untyped::Owner => f.write_str(
                "its owner cell is none of `free (<role>)`, a name, `only <names>` or `co`'s take, so nobody is \
                 offered it.",
            ),
            Untyped::Twice(other) => write!(
                f,
                "another open row of this plan begins with the same word, `{other}`: give one of them its own."
            ),
            Untyped::Unpointed => write!(f, "its cell `{POINTS}` says not how much work it is: {}.", scale()),
            Untyped::Points(number) => write!(f, "its cell `{POINTS}`: {number}."),
            Untyped::Unplain => write!(
                f,
                "its cell `{WHAT}` is empty: say there in a plain sentence what it does, in `why` what is wrong without it and \
                 in `gives` what it brings, for a reader who does not work on it."
            ),
            Untyped::Lost(heading) => write!(f, "the table loses its column `{heading}`."),
            Untyped::Stateless => write!(
                f,
                "the table has no column `{STATE}`, so each of its rows is offered as open: add it, with `{OPEN}` in \
                 the rows that are."
            ),
            Untyped::Left => f.write_str(
                "it is taken, and a taken row leaves the plan by `dropped` in its state, which ends the take, never \
                 by its line taken out.",
            ),
        }
    }
}

impl Row {
    /// The take its owner cell holds: who took it, and the cell before.
    fn take(&self) -> Option<(&str, &str)> {
        match self.cell()? {
            OwnerCell::Took { by, was } => Some((by, was)),
            OwnerCell::Free(_) | OwnerCell::Wish(_) | OwnerCell::Only(_) => None,
        }
    }
}

impl Table {
    /// Whether it has the column that holds what its rows wait for.
    fn waits(&self) -> bool {
        self.has(NEEDS)
    }

    /// Whether it has a column of that heading.
    fn has(&self, heading: &str) -> bool {
        self.header.iter().any(|name| name == heading)
    }
}

impl Plan {
    /// What each row this text adds or changes over `before`, the plan of task `task`, says that only `co` may; `plans`
    /// reads the plan of another task, none where it has none.
    pub fn typed<E>(
        &self,
        before: &Plan,
        task: &str,
        plans: impl Fn(&str) -> Result<Arc<Plan>, E>,
    ) -> Result<Vec<Typed>, E> {
        let rows = self.rows();
        let lines: BTreeSet<&str> = rows.iter().map(|row| row.line.as_str()).collect();
        let was = before.rows();
        let kept: BTreeSet<&str> = was.iter().map(|row| row.line.as_str()).collect();
        let mut read = BTreeMap::from([(task.to_owned(), rows.clone())]);
        let mut found = Vec::new();
        let mut tables = Vec::new();
        let olds = Plan::olds(&was, &rows);
        for (row, &old) in rows
            .iter()
            .zip(&olds)
            .filter(|(row, _)| !kept.contains(row.line.as_str()))
        {
            let mut why = Vec::new();
            let mut line = Some(row.line.clone());
            let mend = |line: Option<String>, heading: &str, cell: &str| {
                line.and_then(|line| self.mended(row, &line, heading, cell))
            };
            let table = self.table_of(row);
            // A finished row may go to a table of finished rows, which needs no order.
            let open = RowState::ended(row).is_none();
            let had = |heading: &str| {
                old.and_then(|old| before.table_of(old))
                    .is_some_and(|table| table.has(heading))
            };
            let has = |heading: &str| table.is_some_and(|table| table.has(heading));
            let lost = [NEEDS, POINTS, WHAT]
                .into_iter()
                .filter(|heading| had(heading) && !has(heading));
            let stateless = (!has(STATE)).then_some(Untyped::Stateless);
            for why in lost.map(Untyped::Lost).chain(stateless).filter(|_| open) {
                let named = (table.map(ToString::to_string).unwrap_or_default(), why);
                if !tables.contains(&named) {
                    tables.push(named);
                }
            }
            let done = |rows: &[Row]| {
                rows.iter()
                    .filter(|one| {
                        one.id() == row.id()
                            && RowState::ended(one) == Some(RowState::Done)
                    })
                    .count()
            };
            if RowState::ended(row) == Some(RowState::Done) && done(&rows) > done(&was) {
                why.push(Untyped::Done {
                    task: task.to_owned(),
                    row: row.id().to_owned(),
                });
                let state = old.filter(|old| RowState::ended(old).is_none());
                let state = state.and_then(|old| old.state.as_deref()).unwrap_or(OPEN);
                line = mend(line, "state", state);
            }
            // An ended row's take is over: its word may open a new row, free again. Where the ended row still stands,
            // this is a new row, and the take it copies is nobody's.
            let ended = old.filter(|old| RowState::ended(old).is_some());
            let taken = match ended {
                Some(old) => {
                    row.take().is_some()
                        && (row.take() != old.take() || lines.contains(old.line.as_str()))
                }
                None => row.take() != old.and_then(Row::take),
            };
            if taken {
                let cell = match old.filter(|_| ended.is_none()) {
                    Some(old) => old.owner.as_str(),
                    None => row.take().map_or("", |(_, was)| was),
                };
                why.push(Untyped::Took);
                line = mend(line, "owner", cell);
            }
            if RowState::ended(row).is_none() {
                if row.cell().is_none() {
                    why.push(Untyped::Owner);
                    line = None;
                }
                // A table without `after` has no place for a wait, so its states stay as its lead writes them.
                if let Some(state) = row.state.as_deref().map(str::trim)
                    && table.is_some_and(Table::waits)
                    && !state.eq_ignore_ascii_case(OPEN)
                    && !HELD.is_match(state)
                    && old.and_then(|old| old.state.as_deref()).map(str::trim)
                        != Some(state)
                {
                    let held = format!("held ({state})");
                    let should = match WAITING.is_match(state)
                        || REVIEW.is_match(state)
                        || state.is_empty()
                    {
                        true => Some(OPEN),
                        false => {
                            (!Need::named(state).is_empty()).then_some(held.as_str())
                        }
                    };
                    why.push(Untyped::State(state.to_owned()));
                    line = should.and_then(|should| mend(line, "state", should));
                }
                let state =
                    |row: &Row| row.state.as_deref().map(str::trim).map(str::to_owned);
                if let Some(hold) = row.on_hold().filter(|state| HELD.is_match(state))
                    && table.is_some_and(Table::waits)
                    && row.held_for().is_empty()
                    && old.and_then(state) != state(row)
                {
                    let mut words = hold.split(|c: char| !c.is_alphanumeric());
                    let owner = |word: &str| {
                        [OWNER_WORD, &*OWNER_NAME_WORD]
                            .iter()
                            .any(|one| word.eq_ignore_ascii_case(one))
                    };
                    why.push(Untyped::Endless {
                        owner: words.any(owner),
                    });
                    line = None;
                }
                // One that only its table changed, by a column more, stays without its points until its lead gives them,
                // and so does one of a table from before `after`.
                let old = old.filter(|_| ended.is_none());
                let points = match self.cell(row, POINTS).filter(|cell| !cell.is_empty())
                {
                    None if !table.is_some_and(Table::waits)
                        || old.is_some_and(|old| old.says_as(row)) =>
                    {
                        None
                    }
                    None => Some(Untyped::Unpointed),
                    Some(cell)
                        if old.and_then(|old| before.cell(old, POINTS)).as_ref()
                            == Some(&cell) =>
                    {
                        None
                    }
                    Some(cell) => cell.parse::<Points>().err().map(Untyped::Points),
                };
                if let Some(points) = points {
                    why.push(points);
                    line = None;
                }
                if old.is_none() && has(WHAT) && row.plain.is_none() {
                    why.push(Untyped::Unplain);
                    line = None;
                }
                let mut left = Vec::new();
                for need in &row.needs {
                    let What::Row { task: other, id } = &need.what else {
                        left.push(need.text.as_str());
                        continue;
                    };
                    let named = other.as_ref().map_or(task, |other| other.as_str());
                    let plan = Plan::read(&mut read, named, &plans)?;
                    if plan.iter().any(|one| one.id() == id) {
                        left.push(need.text.as_str());
                        continue;
                    }
                    let owner = [OWNER_WORD, &*OWNER_NAME_WORD]
                        .iter()
                        .any(|word| id.eq_ignore_ascii_case(word));
                    why.push(match owner {
                        true => Untyped::Unasked,
                        false => Untyped::Unnamed(need.text.clone()),
                    });
                }
                if left.len() < row.needs.len() {
                    let cell = if left.is_empty() {
                        NOTHING.to_owned()
                    } else {
                        left.join(", ")
                    };
                    line = mend(line, NEEDS, &cell);
                }
                if let Some(circle) = Plan::circle(task, row, &mut read, &plans)? {
                    why.push(Untyped::Circle(circle));
                    line = None;
                }
                let open = |rows: &[Row]| {
                    rows.iter()
                        .filter(|one| {
                            one.id() == row.id() && RowState::ended(one).is_none()
                        })
                        .count()
                };
                // A pair that stood before is the lead's to part; the write that makes one is refused.
                let mut others = rows
                    .iter()
                    .filter(|one| one.id() == row.id() && !ptr::eq(*one, row));
                if open(&rows) > open(&was).max(1)
                    && let Some(other) = others.find(|one| RowState::ended(one).is_none())
                {
                    why.push(Untyped::Twice(Row::cut(&other.label)));
                    line = None;
                }
            }
            if !why.is_empty() {
                found.push(Typed {
                    id: row.id().to_owned(),
                    why,
                    line,
                });
            }
        }
        for old in &was {
            let gone = !olds.iter().flatten().any(|kept| ptr::eq(*kept, old));
            if gone && old.take().is_some() && RowState::ended(old).is_none() {
                found.push(Typed {
                    id: old.id().to_owned(),
                    why: vec![Untyped::Left],
                    line: before.mended(old, &old.line, "state", DROPPED),
                });
            }
        }
        for (id, why) in tables {
            found.push(Typed {
                id,
                why: vec![why],
                line: None,
            });
        }
        Ok(found)
    }

    /// Its unfinished rows, of tables with the column `after`, that go on from none of `before`: a row of another name and
    /// text is a new one, and so is one that opens again under the word of an ended row.
    pub fn new_rows(&self, before: &Plan) -> Vec<Row> {
        let (rows, was) = (self.rows(), before.rows());
        let olds = Plan::olds(&was, &rows);
        let new = rows.iter().zip(olds).filter(|(row, old)| {
            row.unfinished()
                && self.table_of(row).is_some_and(Table::waits)
                && old.is_none_or(|old| RowState::ended(old).is_some())
        });
        new.map(|(row, _)| row.clone()).collect()
    }

    /// For each of `rows` the one of `was` it goes on from, none for a new row: the same line, else the same first cell,
    /// else the same first word. No two go on from one row.
    fn olds<'r>(was: &'r [Row], rows: &[Row]) -> Vec<Option<&'r Row>> {
        let same: [fn(&Row, &Row) -> bool; 3] = [
            |old, row| old.line == row.line,
            |old, row| old.label == row.label,
            |old, row| old.id() == row.id(),
        ];
        let mut left: Vec<&Row> = was.iter().collect();
        let mut olds = vec![None; rows.len()];
        for same in same {
            for (row, old) in rows.iter().zip(&mut olds).filter(|(_, old)| old.is_none())
            {
                *old = left
                    .iter()
                    .position(|old| same(old, row))
                    .map(|at| left.remove(at));
            }
        }
        olds
    }

    /// The rows of the plan of `task`, as `read` holds them or `plans` reads them; a fault of the read ends the check.
    fn read<'r, E>(
        read: &'r mut BTreeMap<String, Vec<Row>>,
        task: &str,
        plans: &impl Fn(&str) -> Result<Arc<Plan>, E>,
    ) -> Result<&'r [Row], E> {
        Ok(match read.entry(task.to_owned()) {
            Entry::Occupied(rows) => rows.into_mut(),
            Entry::Vacant(rows) => rows.insert(plans(task)?.rows()),
        })
    }

    /// Its open rows in a table without the column `after`: they wait for nothing that `co` reads.
    pub fn unordered(&self) -> Vec<Row> {
        let mut rows = self.unfinished();
        rows.retain(|row| !self.table_of(row).is_some_and(Table::waits));
        rows
    }

    /// The cell of `row`, one of its rows, under `heading`; none where its table has no such column.
    fn cell(&self, row: &Row, heading: &str) -> Option<String> {
        let table = self.table_of(row)?;
        let column = table.header.iter().position(|name| name == heading)?;
        Some(
            super::cells(&row.line)
                .into_iter()
                .nth(column)
                .unwrap_or_default(),
        )
    }

    /// The rows through which the waits of `row`, of task `task`, come back to it, it first and last; none where they
    /// do not. `read` holds the rows of each plan read so far, and `plans` reads another.
    fn circle<E>(
        task: &str,
        row: &Row,
        read: &mut BTreeMap<String, Vec<Row>>,
        plans: &impl Fn(&str) -> Result<Arc<Plan>, E>,
    ) -> Result<Option<Vec<String>>, E> {
        let start = (task.to_owned(), row.id().to_owned());
        let named = |(of, id): &(String, String)| match of == task {
            true => id.clone(),
            false => format!("{of} {id}"),
        };
        let mut seen = BTreeSet::new();
        let mut walks = vec![(start.clone(), vec![named(&start)])];
        while let Some(((of, id), path)) = walks.pop() {
            let rows = Plan::read(read, &of, plans)?;
            let open = rows
                .iter()
                .find(|one| one.id() == id && RowState::ended(one).is_none());
            let Some(at) = open else {
                continue;
            };
            for (next, next_id) in at.needs.iter().filter_map(|need| need.row(&of)) {
                let next = (next.to_owned(), next_id.to_owned());
                let mut path = path.clone();
                path.push(named(&next));
                if next == start {
                    return Ok(Some(path));
                }
                if seen.insert(next.clone()) {
                    walks.push((next, path));
                }
            }
        }
        Ok(None)
    }

    /// `line`, the text of `row`, one of its rows, or a mend of it, with its cell under `heading` reading `cell`; none
    /// where the table of `row` has no such column.
    fn mended(&self, row: &Row, line: &str, heading: &str, cell: &str) -> Option<String> {
        let table = self.table_of(row)?;
        let column = table.header.iter().position(|name| name == heading)?;
        super::spliced(line, column, cell)
    }
}
