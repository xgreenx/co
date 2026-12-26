//! Whether a process is in macOS's background class.

use std::{
    io::{
        BufRead as _,
        BufReader,
    },
    process::{
        Command,
        Stdio,
    },
};

use co_sys::Process;

/// Break: read the class with `getpriority`, which tells it of the caller alone.
#[test]
fn a_process_and_what_it_starts_are_told_to_be_in_the_background_class() {
    // Each says its pid, then waits for its input to end.
    let script = "echo $$; read line";
    let nested = format!("sh -c '{script}'; true");
    let plain = ["/bin/sh", "-c", script];
    let slow = ["/usr/sbin/taskpolicy", "-b", "/bin/sh", "-c", &nested];
    for (words, background) in [(&plain[..], false), (&slow[..], true)] {
        let mut child = Command::new(words[0])
            .args(&words[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("it starts");
        let mut pid = String::new();
        let said = child.stdout.take().expect("its output");
        BufReader::new(said).read_line(&mut pid).expect("it is up");
        let pid: i32 = pid.trim().parse().expect("a pid");
        assert_eq!(Process(pid).background(), Some(background), "{words:?}");
        drop(child.stdin.take());
        child.wait().expect("it ends");
        assert_eq!(Process(pid).background(), None);
    }
}
