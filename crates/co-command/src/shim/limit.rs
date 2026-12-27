//! A length of time as `timeout` and `sleep` take it.

use std::{
    num::ParseFloatError,
    str::FromStr,
    time::{
        Duration,
        Instant,
        TryFromFloatSecsError,
    },
};

use thiserror::Error;

/// The units a limit takes after its number, in seconds.
const UNITS: [(char, f64); 4] =
    [('s', 1.0), ('m', 60.0), ('h', 3_600.0), ('d', 86_400.0)];

/// How long a command may run: a number of seconds, or of the unit in [`UNITS`] after it; 0 is no limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit(Option<Duration>);

impl Limit {
    /// How long it is; none without a limit.
    pub fn duration(self) -> Option<Duration> {
        self.0
    }

    /// When it ends for a command started now; none without a limit.
    pub(crate) fn ends(self) -> Option<Instant> {
        self.0.and_then(|limit| Instant::now().checked_add(limit))
    }
}

/// Why a text is no [`Limit`].
#[derive(Debug, Error)]
pub enum LimitError {
    /// It has no number before its unit.
    #[error("a time is a number of seconds, or a number with s, m, h or d after it: {0}")]
    Number(#[from] ParseFloatError),
    /// The number is negative or too large.
    #[error("no such time: {0}")]
    Range(#[from] TryFromFloatSecsError),
}

impl FromStr for Limit {
    type Err = LimitError;

    fn from_str(text: &str) -> Result<Limit, LimitError> {
        let (number, unit) = UNITS
            .iter()
            .find_map(|&(letter, unit)| Some((text.strip_suffix(letter)?, unit)))
            .unwrap_or((text, 1.0));
        let limit = Duration::try_from_secs_f64(number.parse::<f64>()? * unit)?;
        Ok(Limit((!limit.is_zero()).then_some(limit)))
    }
}
