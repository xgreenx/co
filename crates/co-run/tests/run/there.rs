//! Runs that `co` itself sends to another machine: each is a real process of the queue, whose call is a script.

use std::fs;
use std::io::Read as _;

use co_core::{Clock as _, SystemClock};
use co_fixtures::Program as _;
use co_run::{End, GRACE, Lane, Out, State, What};
use nix::sys::stat::Mode;
use nix::unistd::mkfifo;

use super::away::{Bench, Outcome, TEST};
use super::{Machine as Queue, THERE};

const STARTED: &str = "echo 'started 7 0123456789abcdef0123456789abcdef'";
const PASSED: &str = "echo 'test result: ok. 3 passed; 0 failed; 0 ignored'";

/// The line and the exit code by which a job ends with `code`.
fn ends(code: i32) -> String {
    format!("echo 'ended 0123456789abcdef0123456789abcdef {code} 9'\nexit {code}")
}

/// Adds `what` to `queue`, sent by a call that is this shell script.
fn sent(queue: &Queue, bench: &Bench, what: What, call: &str) -> Outcome<u64> {
    bench.folder().join("call").script(&format!("#!/bin/sh\n{call}\n"))?;
    Ok(queue.add_with(what, &[(THERE, bench.folder())]))
}

/// Break: read the clone's folder at the turn.
#[test]
fn the_files_go_as_they_were_when_the_run_was_added() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let what = bench.of(bench.edited("kept.txt", "as it was added\n")?)?;
    bench.edited("kept.txt", "of a later edit\n")?;
    let files = bench.folder().join("sent");
    let call = format!("cat > '{}'\n{STARTED}\n{PASSED}\n{}", files.display(), ends(0));
    let id = sent(&queue, &bench, what, &call)?;
    assert_eq!(queue.ended(id), State::Ended(End::Passed), "{}", queue.output(id));
    let sent = String::from_utf8_lossy(&fs::read(files)?).into_owned();
    assert!(sent.contains("as it was added") && !sent.contains("of a later edit"));
    assert!(
        queue.output(id).contains("3 tests ran, on Linux"),
        "{}",
        queue.output(id)
    );
    Ok(())
}

/// Break: take a job's own exit code for the queue's word that nothing ran.
#[test]
fn a_red_job_is_a_failed_run_whatever_its_code() -> Outcome {
    let bench = Bench::open()?;
    for code in [101, 75, 77] {
        let queue = Queue::new();
        let call = format!("cat > /dev/null\n{STARTED}\n{PASSED}\n{}", ends(code));
        let id = sent(&queue, &bench, bench.run(&TEST)?, &call)?;
        assert_eq!(queue.ended(id), State::Ended(End::Failed(Some(code))));
    }
    Ok(())
}

/// Break: end a run that ran nowhere.
#[test]
fn a_run_that_a_closed_machine_did_not_take_goes_here() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let id = sent(&queue, &bench, bench.run(&TEST)?, "exit 255")?;
    // No cargo workspace lies there.
    assert_eq!(queue.ended(id), State::Ended(End::Failed(Some(101))));
    assert_ne!(queue.runs.one(id)?.entry.what.lane, Lane::Away);
    let log = queue.output(id);
    assert!(
        log.contains("away: here, since the other machine is closed or silent"),
        "{log}"
    );
    Ok(())
}

/// Break: send a run whose command the settings keep here; or take that for a machine that may answer later.
#[test]
fn a_run_for_the_other_machine_alone_that_may_not_go_ends() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let what = What {
        server: Some("an outsider's code".to_owned()),
        ..bench.run(&["cargo", "test", "$HOME"])?
    };
    let id = sent(&queue, &bench, what, "exit 255")?;
    let State::Ended(End::Unstarted(_)) = queue.ended(id) else {
        return Err(queue.output(id).into());
    };
    let log = queue.output(id);
    assert!(
        log.contains("away: not run, since the other machine takes plain words alone"),
        "{log}"
    );
    Ok(())
}

/// Breaks: start the call in a group of its own; or queue a run anew that somebody took out.
#[test]
fn whoever_takes_a_run_out_ends_its_call() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let line = bench.folder().join("line");
    mkfifo(&line, Mode::S_IRWXU)?;
    // What the call starts holds the line too, so it ends once the last of them is gone.
    let call = format!("exec 3> '{}'\necho up >&3\n{STARTED}\nexec sleep 600", line.display());
    let id = sent(&queue, &bench, bench.run(&TEST)?, &call)?;
    let mut line = fs::File::open(line)?;
    line.read_exact(&mut [0; 3])?;
    let out = Out {
        by: "Ada".to_owned(),
        why: "no longer needed".to_owned(),
        at: SystemClock.now().into(),
    };
    assert!(queue.runs.take_out(id, &out, GRACE)?);
    assert_eq!(line.read_to_end(&mut Vec::new())?, 0);
    assert_eq!(queue.ended(id), State::Out { out, building: false });
    Ok(())
}
