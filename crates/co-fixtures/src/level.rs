//! How a program stands among the others of this machine.

use std::process::Command;

use co_core::StartsAlone as _;

/// The words of a shell that print it of a program of the shell: its niceness, and on macOS its base priority, which its class
/// sets. `ps` tells the current priority alone, which the kernel lowers for a while where many programs want the processor.
/// So the system's Perl asks the kernel, by `proc_info` (336) of a pid (2): for the handles of its threads (6), then for what
/// the first one is (5), where `pth_priority` stands behind two times and five numbers.
pub const TELLS_LEVEL: &str = if cfg!(target_os = "macos") {
    r#"/usr/bin/perl -e 'my ($threads, $thread) = ("\0" x 8, "\0" x 112);
        syscall(336, 2, $$ + 0, 6, 0, $threads, 8) == 8 or die "no threads: $!";
        syscall(336, 2, $$ + 0, 5, unpack("Q", $threads), $thread, 112) == 112 or die "no thread: $!";
        print((unpack("QQi6", $thread))[7], " ", getpriority(0, 0), "\n")'"#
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
    // Two empty answers would be alike.
    assert!(told.status.success(), "no level is told: {told:?}");
    String::from_utf8_lossy(&told.stdout).trim().to_owned()
}
