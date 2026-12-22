//! The UTC day a duty's pass runs on.

use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

/// How long until the next day if the calendar cannot say when it starts.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// A time's day in UTC.
pub(crate) trait UtcDay {
    /// The day.
    fn day(self) -> Date;
    /// How long until the next one starts.
    fn until_next_day(self) -> Duration;
}

impl UtcDay for Timestamp {
    fn day(self) -> Date {
        self.to_zoned(TimeZone::UTC).date()
    }

    fn until_next_day(self) -> Duration {
        let now = self.to_zoned(TimeZone::UTC);
        let next = now.tomorrow().and_then(|day| day.start_of_day());
        next.ok()
            .and_then(|next| Duration::try_from(now.duration_until(&next)).ok())
            .unwrap_or(DAY)
    }
}
