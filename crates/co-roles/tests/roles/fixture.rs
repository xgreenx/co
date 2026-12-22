//! What the roles tests share.

use std::error::Error;

/// A test's result: its first failure, or none.
pub(crate) type Outcome<T = ()> = Result<T, Box<dyn Error>>;
