//! A command that sleeps while the turn waits for it.

use std::time::Duration;

use co_command::shim::{Limit, LimitError};
use co_usage::shell::Ran;
use serde::Deserialize;

use crate::cmd::hook::triggers::called::Call;

/// A length of time as `sleep` takes one: seconds, or a number with its unit.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub struct Length(pub(crate) Duration);

impl TryFrom<String> for Length {
    type Error = LimitError;

    fn try_from(text: String) -> Result<Length, LimitError> {
        Ok(Length(text.parse::<Limit>()?.duration().unwrap_or_default()))
    }
}

impl Call {
    /// The longest sleep the turn waited for.
    pub(crate) fn slept(&self) -> Option<Duration> {
        if self.tool.tool_input.run_in_background {
            return None;
        }
        let slept = |ran: Ran| {
            let times = ran
                .args
                .iter()
                .filter_map(|time| time.parse::<Limit>().ok()?.duration());
            (ran.program == "sleep").then(|| times.sum())
        };
        self.ran().into_iter().filter_map(slept).max()
    }
}
