//! The logs beside the tasks' own: `<folder>/events.jsonl` outside every task, and a file of rows in a task's folder. Each
//! is a table of rows of one type.

use co_core::StoreJson;
use serde::Serialize;

use crate::{
    store::{
        CURRENT,
        StoreError,
    },
    task::{
        TaskFile,
        Tasks,
    },
};

/// A row of a log outside every task. The type names its log, so [`Write::add_rows`] takes no folder and a row can't go
/// into another log.
///
/// A text is no row:
///
/// ```compile_fail,E0277
/// # use co_store::store::{StoreError, Write};
/// fn add(write: &mut Write<'_>) -> Result<(), StoreError> {
///     write.add_rows(&["{}".to_owned()], "staff")
/// }
/// ```
///
/// [`Write::add_rows`]: crate::store::Write::add_rows
pub trait LogRow: Serialize {
    /// Its log's folder.
    const FOLDER: &'static str;

    /// Its line, without the line end: the letters as typed, unless its log escapes them.
    fn line(&self) -> Result<String, serde_json::Error> {
        StoreJson { ascii: false }.write(self)
    }

    /// The text of its log in `tasks`, a write included; empty when there is none yet.
    fn log_text(tasks: &(impl Tasks + ?Sized)) -> Result<String, StoreError> {
        tasks.text_at(&Self::path())
    }

    /// The path of its log in the store.
    fn path() -> String {
        format!("{}/{CURRENT}", Self::FOLDER)
    }
}

/// A row of a file in a task's folder. The type names its file, so [`Write::add_task_rows`] puts it in no other.
///
/// [`Write::add_task_rows`]: crate::store::Write::add_task_rows
pub trait TaskRow: Serialize {
    /// Its file.
    const FILE: TaskFile;

    /// The path of the file it goes into, in its task's folder: the type's own, unless the row names one of its own.
    fn file(&self) -> String {
        Self::FILE.name().to_owned()
    }
}
