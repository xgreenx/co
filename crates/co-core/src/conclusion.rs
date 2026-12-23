//! How a run of GitHub Actions ended.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// How a completed run ended, as GitHub's `conclusion` names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Conclusion {
    /// `success`.
    Success,
    /// `failure`.
    Failure,
    /// `neutral`.
    Neutral,
    /// `cancelled`.
    Cancelled,
    /// `skipped`.
    Skipped,
    /// `timed_out`.
    TimedOut,
    /// `action_required`.
    ActionRequired,
    /// `stale`.
    Stale,
    /// `startup_failure`: GitHub did not start the run, as for a workflow file it refuses.
    StartupFailure,
    /// A conclusion this list does not name, as GitHub wrote it.
    Other(String),
}

impl Conclusion {
    /// Whether it fails nothing.
    pub fn passed(&self) -> bool {
        matches!(self, Self::Success | Self::Skipped | Self::Neutral)
    }

    /// Whether it turns a pull request's checks red.
    pub fn failed(&self) -> bool {
        matches!(
            self,
            Self::Failure | Self::TimedOut | Self::Cancelled | Self::ActionRequired | Self::StartupFailure
        )
    }
}

/// GitHub gave a run no conclusion: it has not completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a run with no conclusion")]
pub struct Unconcluded;

impl FromStr for Conclusion {
    type Err = Unconcluded;

    fn from_str(text: &str) -> Result<Conclusion, Unconcluded> {
        Ok(match text {
            "" => return Err(Unconcluded),
            "success" => Conclusion::Success,
            "failure" => Conclusion::Failure,
            "neutral" => Conclusion::Neutral,
            "cancelled" => Conclusion::Cancelled,
            "skipped" => Conclusion::Skipped,
            "timed_out" => Conclusion::TimedOut,
            "action_required" => Conclusion::ActionRequired,
            "stale" => Conclusion::Stale,
            "startup_failure" => Conclusion::StartupFailure,
            other => Conclusion::Other(other.to_owned()),
        })
    }
}

impl TryFrom<String> for Conclusion {
    type Error = Unconcluded;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Conclusion> for String {
    fn from(conclusion: Conclusion) -> String {
        conclusion.to_string()
    }
}

impl fmt::Display for Conclusion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Conclusion::Success => "success",
            Conclusion::Failure => "failure",
            Conclusion::Neutral => "neutral",
            Conclusion::Cancelled => "cancelled",
            Conclusion::Skipped => "skipped",
            Conclusion::TimedOut => "timed_out",
            Conclusion::ActionRequired => "action_required",
            Conclusion::Stale => "stale",
            Conclusion::StartupFailure => "startup_failure",
            Conclusion::Other(text) => text,
        })
    }
}
