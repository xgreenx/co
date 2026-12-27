//! The day an instant falls on.

use jiff::{
    Timestamp,
    civil::Date,
    tz::TimeZone,
};

/// An instant's UTC date: a usage document's days are keyed by it, and a decision's end is held against it.
pub trait UtcDay {
    /// Its UTC date.
    fn utc_day(self) -> Date;
}

impl UtcDay for Timestamp {
    fn utc_day(self) -> Date {
        TimeZone::UTC.to_datetime(self).date()
    }
}
