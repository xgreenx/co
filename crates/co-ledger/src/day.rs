//! A calendar day as the ledger writes one.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use thiserror::Error;

/// A calendar day as the ledger writes one, `2026-11-05`; only that form reads, so a day writes back as it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Day(Date);

/// A text that is no day in the ledger's form.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no day: YYYY-MM-DD")]
pub struct DayError(String);

impl Day {
    /// The calendar day it names.
    pub fn date(self) -> Date {
        self.0
    }
}

impl From<Date> for Day {
    fn from(date: Date) -> Self {
        Day(date)
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for Day {
    type Err = DayError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        // jiff also reads a basic `20261105` and a date-time; only the form the ledger writes is a day.
        match text.parse::<Date>() {
            Ok(date) if date.to_string() == text => Ok(Day(date)),
            _ => Err(DayError(text.to_owned())),
        }
    }
}

impl TryFrom<String> for Day {
    type Error = DayError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Day> for String {
    fn from(day: Day) -> Self {
        day.to_string()
    }
}
