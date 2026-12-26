//! The rows of other repositories with which a row does one thing, as its `shares` cell names them.

use std::{
    fmt,
    str::FromStr,
};

use co_core::TaskId;
use thiserror::Error;

use super::{
    NOTHING,
    Row,
};
use crate::order::Subtask;

/// The column of the rows with which a row does one thing in another repository, and of what they share.
pub(crate) const SHARES: &str = "shares";
/// What stands between two of them.
const BETWEEN: char = ';';

/// Another row that does one thing with a row, and what the two share: `T-0002/Marks: the marks of the page`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    /// The task of another plan's row; none for a row of the same plan.
    task: Option<TaskId>,
    /// The other row's id.
    row: String,
    /// What both hold to.
    pub what: String,
}

/// A text that names no row and what is shared with it.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "`{0}` is no `<row>: <what both share>`, such as `T-0002/Marks: the marks of the page`"
)]
pub struct ShareError(String);

impl FromStr for Share {
    type Err = ShareError;

    fn from_str(text: &str) -> Result<Share, ShareError> {
        let refused = || ShareError(text.trim().to_owned());
        let (name, what) = text.split_once(':').ok_or_else(refused)?;
        let name = name.trim_matches([' ', '*', '_', '`']);
        let what = what.trim();
        if name.is_empty() || name.contains(char::is_whitespace) || what.is_empty() {
            return Err(refused());
        }
        let (task, row) = match name.contains('/') {
            true => {
                let Subtask { task, row } = name.parse().map_err(|_| refused())?;
                (Some(task), row)
            }
            false => (None, Row::id_of(name).to_owned()),
        };
        Ok(Share {
            task,
            row,
            what: what.to_owned(),
        })
    }
}

impl fmt::Display for Share {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(task) = &self.task {
            write!(f, "{task}/")?;
        }
        write!(f, "{}: {}", self.row, self.what)
    }
}

impl Share {
    /// Those that `cell` lists, with a semicolon between two.
    pub(crate) fn listed(cell: &str) -> Result<Vec<Share>, ShareError> {
        if NOTHING.contains(&cell.trim().to_lowercase().as_str()) {
            return Ok(Vec::new());
        }
        let named = cell.split(BETWEEN).filter(|one| !one.trim().is_empty());
        named.map(str::parse).collect()
    }

    /// The other row, where the row that names it is of `task`.
    pub fn with(&self, task: &TaskId) -> Subtask {
        Subtask {
            task: self.task.clone().unwrap_or_else(|| task.clone()),
            row: self.row.clone(),
        }
    }
}
