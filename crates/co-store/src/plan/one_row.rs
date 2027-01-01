//! One row of a plan written anew, or a new one below another; every other line stays as written.

use std::{
    collections::HashSet,
    str::FromStr,
};

use co_core::Cell as _;
use thiserror::Error;

use super::{
    FILES,
    NEEDS,
    Need,
    Plan,
    Row,
    Table,
    cells,
    state_cell::OPEN,
};

/// What a writer puts into one cell of a row, by the heading of its column: `points=3`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCell {
    /// The heading, in lower case.
    pub heading: String,
    /// The cell's text.
    pub text: String,
}

/// A text that names no column.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no `<column>=<text>`, such as `points=3`")]
pub struct NewCellError(String);

impl FromStr for NewCell {
    type Err = NewCellError;

    fn from_str(given: &str) -> Result<NewCell, NewCellError> {
        match given.split_once('=') {
            Some((heading, text)) if !heading.trim().is_empty() => Ok(NewCell {
                heading: heading.trim().to_lowercase(),
                text: text.trim().to_owned(),
            }),
            _ => Err(NewCellError(given.to_owned())),
        }
    }
}

/// A row that a plan can't take as it was given.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum RowError {
    /// No row, or more than one, has the name.
    #[error("the plan has {found} rows `{row}`: name one")]
    Named {
        /// The name.
        row: String,
        /// How many rows have it.
        found: usize,
    },
    /// The row's table lacks a column.
    #[error("the table of `{row}` has no column `{heading}`: its columns are {}", columns.join(", "))]
    Column {
        /// The row whose table it is.
        row: String,
        /// The column that was named.
        heading: String,
        /// Those it has.
        columns: Vec<String>,
    },
}

impl Table {
    /// The place of the column under `heading`; a files column goes by either of its names.
    fn column(&self, heading: &str) -> Option<usize> {
        let same = |held: &String| {
            held == heading || [held, heading].iter().all(|name| FILES.contains(name))
        };
        self.header.iter().position(same)
    }

    /// `line`, the cells of a row, with each of `new` in its column.
    fn filled(
        &self,
        row: &str,
        mut line: Vec<String>,
        new: &[NewCell],
    ) -> Result<Vec<String>, RowError> {
        for cell in new {
            let place = self.column(&cell.heading).and_then(|at| line.get_mut(at));
            let place = place.ok_or_else(|| RowError::Column {
                row: row.to_owned(),
                heading: cell.heading.clone(),
                columns: self.header.clone(),
            })?;
            *place = cell.text.cell();
        }
        Ok(line)
    }
}

impl Plan {
    /// The one row named `id`: an open one before those that are over.
    pub fn one_row(&self, id: &str) -> Result<Row, RowError> {
        let mut named: Vec<Row> = self
            .rows()
            .into_iter()
            .filter(|row| row.id() == id)
            .collect();
        if named.iter().any(Row::open) {
            named.retain(Row::open);
        }
        match (named.pop(), named.len()) {
            (Some(row), 0) => Ok(row),
            (last, rest) => Err(RowError::Named {
                row: id.to_owned(),
                found: rest + usize::from(last.is_some()),
            }),
        }
    }

    /// Those of `names` that no row of it has.
    pub fn free_ids(
        &self,
        names: impl Iterator<Item = String>,
    ) -> impl Iterator<Item = String> {
        let rows = self.rows();
        names.filter(move |name| rows.iter().all(|row| row.id() != name))
    }

    /// The text with an empty column `heading` more in the table of the row `id`; as it is where the table has one.
    pub fn with_column(&self, id: &str, heading: &str) -> Result<String, RowError> {
        let row = self.one_row(id)?;
        let table = self.table_of(&row);
        let Some(table) = table.filter(|table| table.column(heading).is_none()) else {
            return Ok(self.text.clone());
        };
        let width = table.header.len();
        let wider = |line: &str, more: &str| {
            let mut line = cells(line);
            line.resize(line.len().max(width), String::new());
            line.insert(width, more.to_owned());
            format!("| {} |", line.join(" | "))
        };
        let body: HashSet<usize> = table.body.iter().map(|(at, _)| *at).collect();
        let mut text = String::new();
        for (at, held) in self.text.split_inclusive('\n').enumerate() {
            let line = held.trim_end_matches(['\r', '\n']);
            match at {
                at if at + 1 == table.rule => text += &wider(line, heading),
                at if at == table.rule => {
                    text += line.trim_end().trim_end_matches('|');
                    text += "|---|";
                }
                at if body.contains(&at) => text += &wider(line, ""),
                _ => text += line,
            }
            text += &held[line.len()..];
        }
        Ok(text)
    }

    /// The text with `new` in the cells of the row `id`, and `more` behind the text of its first one.
    pub fn with_cells_of(
        &self,
        id: &str,
        new: &[NewCell],
        more: Option<&str>,
    ) -> Result<String, RowError> {
        let row = self.one_row(id)?;
        let Some(table) = self.table_of(&row) else {
            return Ok(self.text.clone());
        };
        let mut line = table.filled(id, cells(&row.line), new)?;
        if let (Some(first), Some(more)) = (line.first_mut(), more) {
            *first = format!("{first} {}", more.cell());
        }
        Ok(self.with_line(&row.line, &format!("| {} |", line.join(" | "))))
    }

    /// The text of this plan, of the task `own`, in which each open row that waits for the row `ended` waits for
    /// `parts` in its place.
    pub fn with_waits_on(
        &self,
        own: &str,
        ended: &str,
        parts: &[String],
    ) -> Result<String, RowError> {
        let names = |need: &Need| need.row(own) == Some((own, ended));
        let mut plan = self.clone();
        for row in self.open_rows() {
            if !row.needs.iter().any(names) {
                continue;
            }
            let mut needs: Vec<&str> = Vec::new();
            for need in &row.needs {
                match names(need) {
                    true => needs.extend(parts.iter().map(String::as_str)),
                    false => needs.push(&need.text),
                }
            }
            let cell = NewCell {
                heading: NEEDS.to_owned(),
                text: needs.join(", "),
            };
            let text = plan.with_cells_of(row.id(), &[cell], None)?;
            plan = Plan::from(text.as_str());
        }
        Ok(plan.text)
    }

    /// The text with a new row right below the row `below`: `label` in its first cell, `new` in the others and `open` for
    /// its state where `new` says none.
    pub fn with_row_below(
        &self,
        below: &str,
        label: &str,
        new: &[NewCell],
    ) -> Result<String, RowError> {
        let above = self.one_row(below)?;
        let Some(table) = self.table_of(&above) else {
            return Ok(self.text.clone());
        };
        let mut empty = vec![String::new(); table.header.len()];
        if let Some(state) = table.column("state").and_then(|at| empty.get_mut(at)) {
            OPEN.clone_into(state);
        }
        if let Some(first) = empty.first_mut() {
            *first = label.cell();
        }
        let line = table.filled(below, empty, new)?;
        Ok(self.with_line(
            &above.line,
            &format!("{}\n| {} |", above.line, line.join(" | ")),
        ))
    }
}
