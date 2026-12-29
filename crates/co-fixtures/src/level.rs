//! How a program stands among the others of this machine.

use std::process::Command;

use co_core::StartsAlone as _;

/// The words of a shell that print it of the shell itself: its niceness, and on macOS its priority, which its class sets.
pub const TELLS_LEVEL: &str = if cfg!(target_os = "macos") {
    "ps -o pri=,nice= -p $$"
} else {
    "nice"
};

/// What [`TELLS_LEVEL`] prints where the words `starts` start the shell.
pub fn level_behind(starts: &[&str]) -> String {
    let words = [starts, &["sh", "-c", TELLS_LEVEL]].concat();
    let told = Command::new(words[0])
        .args(&words[1..])
        .output_alone()
        .expect("a shell starts");
    String::from_utf8_lossy(&told.stdout).trim().to_owned()
}
