//! A command that sleeps while the turn waits for it.

use std::{
    sync::LazyLock,
    time::Duration,
};

use co_command::shim::{
    Limit,
    LimitError,
};
use co_core::pattern;
use regex::Regex;
use serde::Deserialize;

use crate::cmd::hook::triggers::called::Call;

/// A sleep where a command stands: at the start of a line, after an operator, or in a loop's or a branch's body.
static SLEPT: LazyLock<Regex> = pattern!(
    r"(?m)(?:^|[;&|(]|\b(?:do|then|else)\b)\s*(?:\S*/)?sleep\s+(\d*\.?\d+[smhd]?)\b"
);

/// A length of time as `sleep` takes one: seconds, or a number with its unit.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub struct Length(pub(crate) Duration);

impl TryFrom<String> for Length {
    type Error = LimitError;

    fn try_from(text: String) -> Result<Length, LimitError> {
        Ok(Length(
            text.parse::<Limit>()?.duration().unwrap_or_default(),
        ))
    }
}

impl Call {
    /// The longest sleep the turn waited for.
    pub(crate) fn slept(&self) -> Option<Duration> {
        if self.tool.tool_input.run_in_background {
            return None;
        }
        let times = SLEPT.captures_iter(self.line());
        times
            .filter_map(|time| time[1].parse::<Limit>().ok()?.duration())
            .max()
    }
}
