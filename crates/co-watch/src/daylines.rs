//! A log of JSON lines on the disk, a file for each day in UTC, of which the last days stay.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        Write as _,
    },
    path::PathBuf,
};

use co_core::IfThere as _;
use co_store::stamp::UtcDay as _;
use jiff::{
    SignedDuration,
    Span,
    Timestamp,
    civil::Date,
};
use serde::{
    Serialize,
    de::DeserializeOwned,
};

/// The log in one folder.
#[derive(Clone, Debug)]
pub(crate) struct DayLines {
    /// The folder.
    pub(crate) folder: PathBuf,
    /// How many days stay beside the present one.
    pub(crate) days: i32,
}

impl DayLines {
    fn file(&self, day: Date) -> PathBuf {
        self.folder.join(format!("{day}.jsonl"))
    }

    /// Writes `lines` at the end of the file of the day of `now`. Its first line deletes the files that are too old.
    pub(crate) fn add<T: Serialize>(
        &self,
        lines: &[T],
        now: Timestamp,
    ) -> io::Result<()> {
        let day = now.utc_day();
        let file = self.file(day);
        if !file.try_exists()? {
            fs::create_dir_all(&self.folder)?;
            for age in 1..=self.days {
                let old = day
                    .checked_sub(Span::new().days(self.days + age))
                    .map_err(io::Error::other)?;
                fs::remove_file(self.file(old)).if_there()?;
            }
        }
        let mut written = Vec::new();
        for line in lines {
            serde_json::to_writer(&mut written, line)?;
            written.push(b'\n');
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)?
            .write_all(&written)
    }

    /// The lines of each day that `span` before `now` touches, the oldest first. One that a death cut short is left out.
    pub(crate) fn last<T: DeserializeOwned>(
        &self,
        span: SignedDuration,
        now: Timestamp,
    ) -> io::Result<Vec<T>> {
        let today = now.utc_day();
        let mut day = (now - span).utc_day();
        let mut all = Vec::new();
        while day <= today {
            let text = fs::read_to_string(self.file(day)).if_there()?;
            let text = text.unwrap_or_default();
            let read = text.lines().map(serde_json::from_str::<T>);
            all.extend(read.filter_map(Result::ok));
            day = day.tomorrow().map_err(io::Error::other)?;
        }
        Ok(all)
    }
}
