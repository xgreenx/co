//! Where the tests stand that no sandbox may hold, and those for macOS alone.

/// The module of a test program whose tests start a sandbox, or a program that refuses to run inside one. macOS starts no sandbox
/// inside another, so they pass in no session that has one.
pub const SANDBOX_TESTS: &str = "sandbox";
/// The modules of a test program whose tests the Mac of the daemon runs for each commit of `co`'s main, since no other system
/// does. The second holds those that start no sandbox.
pub const MAC_TESTS: [&str; 2] = [SANDBOX_TESTS, "macos"];
/// The code of `co` that the [`MAC_TESTS`] answer for, each a file or a folder of the repository. A file that no line names
/// counts where it holds one of the [`SANDBOX_WORDS`].
pub const MAC_TESTED: [&str; 29] = [
    "crates/co-callers/src/apart/alone.rs",
    "crates/co-callers/src/checkout.rs",
    "crates/co-callers/src/compiled.rs",
    "crates/co-callers/src/contracts.rs",
    "crates/co-callers/src/copy.rs",
    "crates/co-callers/src/fence.rs",
    "crates/co-callers/src/fenced.rs",
    "crates/co-callers/src/libraries.rs",
    "crates/co-callers/src/apart/making.rs",
    "crates/co-callers/src/opened.rs",
    "crates/co-callers/src/submodules.rs",
    "crates/co-callers/src/apart/suites.rs",
    "crates/co-callers/src/toolchain.rs",
    "crates/co-callers/src/typescript.rs",
    "crates/co-cli/src/cmd/daemon/compiler.rs",
    "crates/co-command/src/laid",
    "crates/co-command/src/laid.rs",
    "crates/co-command/src/lock",
    "crates/co-command/src/lock.rs",
    "crates/co-core/src/daemon/socket.rs",
    "crates/co-core/src/process/darwin.rs",
    "crates/co-core/src/process/others.rs",
    "crates/co-core/src/stand.rs",
    "crates/co-disk/src/users.rs",
    "crates/co-messages/src/server.rs",
    "crates/co-staff/src/harness/guard.rs",
    "crates/co-sys/src",
    "crates/co-watch/src/guests.rs",
    "crates/co-watch/src/kernel",
];
/// The words by which a file of `co` says how a sandbox starts, or what it allows.
pub const SANDBOX_WORDS: [&str; 2] = ["sandbox-exec", "(version 1)"];
