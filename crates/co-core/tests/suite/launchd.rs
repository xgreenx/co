//! The process launchd runs for a job, read from `launchctl print`.

use std::cell::RefCell;

use co_core::{
    Command,
    CommandRunner,
    Done,
    LaunchdJob,
    Pid,
    RunError,
};
use nix::unistd::Uid;

const RUNNING: &str = include_str!("../fixtures/launchd/running.txt");
const STOPPED: &str = include_str!("../fixtures/launchd/stopped.txt");

/// A `launchctl` that answers every command with one exit code and output, and keeps the commands it was given.
struct Launchctl {
    code: i32,
    stdout: &'static str,
    asked: RefCell<Vec<Vec<String>>>,
}

impl Launchctl {
    fn answering(code: i32, stdout: &'static str) -> Launchctl {
        Launchctl {
            code,
            stdout,
            asked: RefCell::default(),
        }
    }
}

impl CommandRunner for Launchctl {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        self.asked.borrow_mut().push(command.argv().to_vec());
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(self.code),
            signal: None,
            stdout: self.stdout.as_bytes().to_vec(),
            stderr: Vec::new(),
        })
    }
}

const WATCHER: LaunchdJob<'static> = LaunchdJob {
    label: "com.acme.msg-watch",
};

/// A running job's pid is its own `pid = ` line, the first one, not an endpoint's nested below it; the job is asked
/// for in this user's GUI domain.
#[test]
fn a_running_job_names_its_own_pid() {
    let launchctl = Launchctl::answering(0, RUNNING);
    assert_eq!(WATCHER.pid(&launchctl).unwrap(), Some(Pid(24209)));
    let target = format!("gui/{}/com.acme.msg-watch", Uid::current());
    assert_eq!(
        *launchctl.asked.borrow(),
        [["/bin/launchctl", "print", target.as_str()]]
    );
}

#[test]
fn a_job_between_runs_names_none() {
    assert_eq!(
        WATCHER.pid(&Launchctl::answering(0, STOPPED)).unwrap(),
        None
    );
}

/// `launchctl print` of a label launchd does not know exits 113; its output is read for nothing.
#[test]
fn a_job_launchd_does_not_know_names_none() {
    assert_eq!(
        WATCHER.pid(&Launchctl::answering(113, RUNNING)).unwrap(),
        None
    );
}
