//! Where the tests that no sandbox may hold stand.

/// The module of a test program whose tests start a sandbox, or a program that refuses to run inside one. macOS starts no sandbox
/// inside another, so they pass in no session that has one.
pub const SANDBOX_TESTS: &str = "sandbox";
