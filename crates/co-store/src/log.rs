//! The logs outside every task as typed tables: a log is read as what its rows add up to, and a row goes only into the
//! log it belongs to.

use std::str::FromStr;

use co_core::StoreJson;
use serde::Serialize;

use crate::store::StoreError;

/// A row of a log outside every task.
pub trait LogRow: Serialize {
    /// The log's folder in the store.
    const FOLDER: &'static str;

    /// The row as its line, without the line end: every character as it was typed.
    fn line(&self) -> Result<String, serde_json::Error> {
        StoreJson { ascii: false }.write(self)
    }
}

/// A log outside every task, as its rows add up.
pub trait Log: FromStr<Err: From<StoreError>> {
    /// A row of it.
    type Row: LogRow;
}
