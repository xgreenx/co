//! Times as instants: the logs write stamps of different precision, which misorder as text (`…:30Z` after
//! `…:30.549Z`).

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

/// An instant's UTC date, which the document's days are keyed by.
pub trait UtcDay {
    /// Its UTC date.
    fn utc_day(self) -> Date;
}

impl UtcDay for Timestamp {
    fn utc_day(self) -> Date {
        TimeZone::UTC.to_datetime(self).date()
    }
}
