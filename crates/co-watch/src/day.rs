//! When the UTC day a duty's pass runs on ends.

use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// How long until the next day if the calendar cannot say when it starts.
pub(crate) const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// A time's distance to the next day in UTC.
pub(crate) trait NextDay {
    /// How long until the next day starts.
    fn until_next_day(self) -> Duration;
}

impl NextDay for Timestamp {
    fn until_next_day(self) -> Duration {
        let now = self.to_zoned(TimeZone::UTC);
        let next = now.tomorrow().and_then(|day| day.start_of_day());
        next.ok()
            .and_then(|next| Duration::try_from(now.duration_until(&next)).ok())
            .unwrap_or(DAY)
    }
}
