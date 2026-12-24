//! `Unwound`: a SIGTERM or SIGHUP while a block holds them wakes the block's waiter and lets
//! its teardown run before it exits `128 + signum`; once the block ends, the signals act as their defaults.
//!
//! A child these tests start is this test binary again, running one of the ignored entry points below by name.

use std::fs;
use std::io::{self, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::sync::mpsc;
use std::time::Duration;

use co_core::Unwound;
use co_fixtures::ExitsWithin as _;
use rustix::process::{Pid as RawPid, Signal, kill_process};

use crate::process::{Helper, argument};

impl Helper {
    fn signal(&self, signal: Signal) {
        kill_process(RawPid::from_child(&self.child), signal).expect("the child is ours");
    }

    /// How it ended, waiting at most ten seconds; none when it ran on.
    fn ended(&mut self) -> Option<ExitStatus> {
        self.child.exits_within(Duration::from_secs(10))
    }
}

/// The child of the unwinding case: holds the signals, waits to be told of one, records its teardown and exits as the
/// signal's exit would.
#[test]
#[ignore = "the child the unwinding case starts"]
fn unwinding_child() {
    let mark = argument();
    let unwound = Unwound::hold().expect("the signals are held");
    let (send, heard) = mpsc::channel();
    let waiting = unwound.notify(move |signal| send.send(signal).expect("the block waits"));
    writeln!(std::io::stdout(), "ready:").expect("the parent reads");
    let signal = heard.recv_timeout(Duration::from_secs(30)).expect("a signal");
    drop(waiting);
    fs::write(&mark, signal.to_string()).expect("the teardown is recorded");
    std::process::exit(unwound.exit_code().expect("a signal was heard"));
}

/// The child of the released case: holds the signals, lets them go, and runs until its parent is gone.
#[test]
#[ignore = "the child the released case starts"]
fn released_child() {
    drop(Unwound::hold().expect("the signals are held"));
    writeln!(std::io::stdout(), "ready:").expect("the parent reads");
    io::copy(&mut io::stdin(), &mut io::sink()).expect("its input reads");
}

/// A SIGHUP while the block lives wakes its waiter, lets the block's teardown run, and exits 129. Break: leave the
/// waiters out of `Heard::record`, and the child waits out its 30 s.
#[test]
fn a_sighup_wakes_the_waiter_and_the_block_exits_through_its_teardown() {
    let dir = tempfile::tempdir().expect("a folder");
    let mark = dir.path().join("teardown");
    let mut child = Helper::start("unwound::unwinding_child", &mark);
    child.ready();
    child.signal(Signal::HUP);
    let status = child.ended().expect("the child exits");
    assert_eq!(status.code(), Some(128 + 1));
    assert_eq!(fs::read_to_string(&mark).expect("the teardown ran"), "1");
}

/// Once the block ends, a SIGTERM ends the process as its default does. Break: leave out the conditional default
/// hooks, and the handler signal-hook left installed swallows it.
#[test]
fn a_released_block_leaves_sigterm_to_its_default() {
    let dir = tempfile::tempdir().expect("a folder");
    let mut child = Helper::start("unwound::released_child", &dir.path().join("unused"));
    child.ready();
    child.signal(Signal::TERM);
    let status = child.ended().expect("the child exits");
    assert_eq!(status.signal(), Some(15));
}

/// A waiter given up is not woken, and the block lists none. Break: leave out `Waiting`'s drop, and it lists one.
#[test]
fn a_waiter_given_up_leaves_its_block() {
    let unwound = Unwound::hold().expect("the signals are held");
    drop(unwound.notify(|_| ()));
    let shown = format!("{unwound:?}");
    assert!(shown.contains("waiting: 0"), "{shown}");
    drop(unwound);
}
