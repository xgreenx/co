//! Where the tests stand that no sandbox may hold, and those for macOS alone.

/// The module of a test program whose tests start a sandbox, or a program that refuses to run inside one. macOS starts no sandbox
/// inside another, so they pass in no session that has one.
pub const SANDBOX_TESTS: &str = "sandbox";
/// The modules of a test program whose tests the Mac of the daemon runs for each commit of `co`'s main, since no other system
/// does. The second holds those that start no sandbox.
pub const MAC_TESTS: [&str; 2] = [SANDBOX_TESTS, "macos"];
/// The words by which a file of `co` says how a sandbox starts, or what it allows.
pub const SANDBOX_WORDS: [&str; 2] = ["sandbox-exec", "(version 1)"];
