//! The lints over the texts of a request from outside the company, which a fence holds.

use co_callers::{
    Alone,
    Bounds,
    FenceError,
};
use co_core::{
    Done,
    RunError,
    System,
};
use co_lints::{
    Answers,
    Reader,
};
use std::{
    path::Path,
    sync::Arc,
    time::Duration,
};

/// How long all texts of one request may take: each that ends its reader has another one started.
pub const READ: Duration = Duration::from_secs(120);

/// The program that reads them.
#[derive(Debug)]
pub struct GuestTexts(Alone);

impl GuestTexts {
    /// The reader of one request's texts by `program` with its words, for `time` from now on. The fence's own folder is
    /// `folder`, one reader's at a time.
    pub fn reader(
        folder: &Path,
        program: (&Path, Vec<String>),
        time: Duration,
    ) -> Result<Reader, FenceError> {
        let bounds = Bounds {
            time,
            ..Bounds::default()
        };
        let alone = Alone::of(folder, program, bounds, &System::default())?;
        Ok(Reader(Arc::new(GuestTexts(alone))))
    }
}

impl Answers for GuestTexts {
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError> {
        self.0.run(files, &System::default())
    }
}
