//! What a process and a thread have used, against what they did.

use std::{
    hint,
    process::{
        self,
        Command,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_sys::{
    Process,
    ThisThread,
};
use rustix::process::{
    Pid,
    WaitId,
    WaitIdOptions,
    waitid,
};

/// Counts to 200,000, then has a shell of its own do the same.
const BUSY: &str = "i=0; while [ $i -lt 200000 ]; do i=$((i+1)); done";

/// An exited child tells its own time and that of its child, each in real time, until it is waited for. Breaks: take the
/// kernel's units for nanoseconds; leave the children out.
#[test]
fn an_exited_process_tells_its_time_and_its_childrens() {
    let script = format!("{BUSY}; /bin/sh -c '{BUSY}'; true");
    let began = Instant::now();
    let mut child = Command::new("/bin/sh")
        .args(["-c", &script])
        .spawn()
        .expect("a shell");
    waitid(
        WaitId::Pid(Pid::from_child(&child)),
        WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
    )
    .expect("it exits");
    let lasted = began.elapsed();
    let process = Process(child.id().cast_signed());
    let spent = process.spent().expect("it is not waited for");
    let least = Duration::from_millis(20);
    assert!(spent.own >= least && spent.children >= least, "{spent:?}");
    assert!(
        spent.own + spent.children <= lasted + least,
        "{spent:?} in {lasted:?}"
    );
    child.wait().expect("it is waited for");
    assert_eq!(process.spent(), None);
}

/// Break: read the clock of the whole process.
#[test]
fn a_thread_tells_its_own_time_alone() {
    let busy = |until: Duration| {
        while ThisThread::used() < until {
            hint::spin_loop();
        }
    };
    let worked = Duration::from_millis(200);
    thread::spawn(move || busy(worked))
        .join()
        .expect("the thread ends");
    let idle = thread::spawn(ThisThread::used)
        .join()
        .expect("the thread ends");
    assert!(idle < worked / 2, "{idle:?}");
    let all = Process(process::id().cast_signed())
        .spent()
        .expect("this process");
    // Linux counts a process in ticks of 10 ms, each part of its time rounded down.
    assert!(all.own >= worked * 3 / 4, "{all:?}");
}
