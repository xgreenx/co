//! A child that is the test program again, running one of its ignored entry points by name.

use std::{
    env,
    ffi::OsStr,
    io::{
        BufRead,
        BufReader,
    },
    process::{
        Child,
        ChildStdout,
        Command,
        ExitStatus,
        Stdio,
    },
    time::Duration,
};

use co_core::Pid;
use rustix::process::{
    Pid as RawPid,
    Signal,
    kill_process,
};

use crate::ExitsWithin as _;

/// The environment variable that tells a child's entry point what to do.
const ARGUMENT: &str = "CO_TEST_ARGUMENT";

/// A child running the ignored test `entry` with `argument`, its standard output read up to `ready:`. Dropped, it is
/// killed and reaped.
pub struct Helper {
    /// The child.
    pub child: Child,
    out: BufReader<ChildStdout>,
}

impl Helper {
    /// Starts it at `entry`.
    pub fn start(entry: &str, argument: impl AsRef<OsStr>) -> Helper {
        let mut child = Command::new(env::current_exe().expect("this test program"))
            .args([
                "--ignored",
                "--exact",
                "--nocapture",
                "--test-threads=1",
                entry,
            ])
            .env(ARGUMENT, argument)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the child starts");
        let out = BufReader::new(child.stdout.take().expect("its output"));
        Helper { child, out }
    }

    /// What the child was started with.
    pub fn argument() -> String {
        env::var(ARGUMENT).expect("started by a test of this program")
    }

    /// What follows `ready:` in the child's output; the test harness writes the test's name before it on its line.
    pub fn ready(&mut self) -> String {
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(
                self.out.read_line(&mut line).expect("its output reads"),
                0,
                "the child ended first"
            );
            if let Some((_, rest)) = line.split_once("ready:") {
                return rest.trim().to_owned();
            }
        }
    }

    /// Its process.
    pub fn pid(&self) -> Pid {
        Pid(self.child.id() as i32)
    }

    /// Sends it `signal`.
    pub fn signal(&self, signal: Signal) {
        kill_process(RawPid::from_child(&self.child), signal).expect("the child is ours");
    }

    /// How it ended, waiting at most ten seconds; none when it ran on.
    pub fn ended(&mut self) -> Option<ExitStatus> {
        self.child.exits_within(Duration::from_secs(10))
    }

    /// Whether it has not ended yet.
    pub fn runs(&mut self) -> bool {
        self.child.try_wait().expect("the child is ours").is_none()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if self.runs() {
            drop(self.child.kill());
        }
        drop(self.child.wait());
    }
}
