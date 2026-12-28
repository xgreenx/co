//! Where the tests that start a sandbox stand.

/// The module of a test program whose tests start a sandbox. macOS starts none inside another one, so they run in no session
/// that has one.
pub const SANDBOX_TESTS: &str = "sandbox";
