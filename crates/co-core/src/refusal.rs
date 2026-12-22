//! A command the company refuses, with the reason it tells the member.

/// A refused command: its reason is what the member reads.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refusal(String);

impl Refusal {
    /// A refusal for `reason`.
    pub fn new(reason: impl Into<String>) -> Refusal {
        Refusal(reason.into())
    }

    /// What the member reads.
    pub fn reason(&self) -> &str {
        &self.0
    }
}
