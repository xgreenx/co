//! The end of a process group.

use std::{
    io::{
        BufRead as _,
        BufReader,
        Read as _,
    },
    os::unix::process::CommandExt as _,
    process::{
        Command,
        Stdio,
    },
    sync::mpsc,
    thread,
    time::Duration,
};

use co_core::{
    LeadsGroup as _,
    StartsAlone as _,
};

/// Longer than a killed group takes to end, and shorter than the `sleep` of one that lives on.
const SOON: Duration = Duration::from_secs(10);

/// How often a group is killed while its leader forks: macOS misses the child in about one of four such kills.
const KILLS: usize = 100;

/// Breaks: kill the group once on macOS. The `sleep` that was being forked then lives on and holds the pipe.
#[test]
fn a_child_that_is_forked_meanwhile_ends_with_its_group() {
    for nth in 0..KILLS {
        let mut leader = Command::new("/bin/sh")
            .args(["-c", "echo begun; sleep 60 & wait"])
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .start_alone()
            .expect("a leader");
        let mut said = BufReader::new(leader.stdout.take().expect("its output"));
        let mut line = String::new();
        said.read_line(&mut line).expect("its first line");
        assert_eq!(line, "begun\n");

        leader.kill_group();
        leader.wait().expect("its end");

        // The pipe ends once nobody of the group holds it.
        let (told, ended) = mpsc::channel();
        thread::spawn(move || told.send(said.read_to_end(&mut Vec::new()).is_ok()));
        assert_eq!(
            ended.recv_timeout(SOON),
            Ok(true),
            "the group of kill {nth} lives on"
        );
    }
}
