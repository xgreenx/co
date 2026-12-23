//! Who writes a line of a log, and when.

use co_core::At;

/// Who writes a line, and when.
#[derive(Clone, Copy, Debug)]
pub struct Signature<'a> {
    /// The member, or the part of `co` that writes it.
    pub by: &'a str,
    /// The moment.
    pub at: At,
}
