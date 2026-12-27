//! When the UTC day a duty's pass runs on ends.

use std::time::Duration;

use jiff::{
    Timestamp,
    tz::TimeZone,
};

/// The length of a UTC day.
pub(crate) const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// A time's next day in UTC.
pub(crate) trait NextDay {
    /// When the next day starts; none if the calendar cannot say.
    fn next_day(self) -> Option<Timestamp>;
}

impl NextDay for Timestamp {
    fn next_day(self) -> Option<Timestamp> {
        let next = self
            .to_zoned(TimeZone::UTC)
            .tomorrow()
            .and_then(|day| day.start_of_day());
        next.ok().map(|next| next.timestamp())
    }
}
