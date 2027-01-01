//! A command the company refuses, with the reason it tells the member.

use std::{
    error::Error,
    fmt,
};

/// A refused command: its reason is what the member reads.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refusal(String);

impl Refusal {
    /// A refusal for `reason`.
    pub fn new(reason: impl Into<String>) -> Refusal {
        Refusal(reason.into())
    }

    /// A refusal in the words of `reason`: a value that is no error, or one error of several that have words of their own.
    pub fn of(reason: impl fmt::Display) -> Refusal {
        Refusal(reason.to_string())
    }

    /// It and `also`, a second reason for the same refusal, on a line of its own.
    pub fn and(self, also: Refusal) -> Refusal {
        Refusal::new(format!("{self}\n{also}"))
    }

    /// What the member reads.
    pub fn reason(&self) -> &str {
        &self.0
    }
}

/// An error whose own words tell the member enough: `?` makes it a [`Refusal`] with them. An error that doesn't name
/// what failed, such as [`std::io::Error`], is told with that beside it: `Refusal::new(format!("{file}: {error}"))`.
pub trait Refuses: Error {}

impl<E: Refuses> From<E> for Refusal {
    fn from(error: E) -> Refusal {
        Refusal::of(error)
    }
}
