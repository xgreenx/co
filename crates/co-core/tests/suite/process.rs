//! A session stops only a process it started, recorded by pid and start time; a command given up
//! on is told to end before it is killed.
//!
//! A child these tests start is this test binary again, running one of the ignored entry points below by name.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{
        self,
        Write,
    },
    os::{
        fd::{
            AsFd,
            AsRawFd,
        },
        unix::process::ExitStatusExt,
    },
    path::Path,
    process::Command as Spawn,
    sync::mpsc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Exited,
    HoldError,
    Own,
    Pid,
    Proc,
    ProcessStart,
    RunError,
    Say,
    StartsAlone as _,
    System,
};
use co_fixtures::Helper;
use rustix::{
    fs::{
        FlockOperation,
        flock,
    },
    process::{
        Pid as RawPid,
        Signal,
        WaitId,
        WaitIdOptions,
        waitid,
    },
};

/// The child of the `Own` cases: records itself at the path it is given and runs until it is stopped or its parent is
/// gone.
#[test]
#[ignore = "the child the Own cases start"]
fn held_child() {
    let own = Own::new(Helper::argument());
    let held = own.hold().expect("the record is written");
    writeln!(io::stdout(), "ready:").expect("the parent reads");
    io::copy(&mut io::stdin(), &mut io::sink()).expect("its input reads");
    drop(held);
}

/// The child of the lock case: takes the lock on the file it is given, then runs a command holding it that writes to
/// one pipe beside it and runs until the other closes; it is killed while that command runs.
#[test]
#[ignore = "the child the lock case starts"]
fn locking_child() {
    let lock = File::open(Helper::argument()).expect("the lock file");
    flock(&lock, FlockOperation::LockExclusive).expect("the lock");
    let [started, end] =
        ["started", "end"].map(|pipe| format!("{}.{pipe}", Helper::argument()));
    let script = "{ echo started > \"$1\"; read line; } < \"$2\"";
    let argv = ["sh", "-c", script, "sh", &started, &end].map(String::from);
    let command = Command::new(argv, Duration::from_secs(30)).hold(lock.as_fd());
    writeln!(io::stdout(), "ready:").expect("the parent reads");
    System::default().run(&command).expect("it runs");
}

fn held(path: &Path) -> Helper {
    let mut child = Helper::start("process::held_child", path.display().to_string());
    child.ready();
    child
}

/// A command that ignores the signal to end is killed. Break: signalling once.
#[test]
fn a_command_that_does_not_end_when_told_is_killed() {
    let began = Instant::now();
    let system = System {
        grace: Duration::from_millis(200),
    };
    let argv = ["sh", "-c", "trap '' TERM; exec sleep 60"].map(String::from);
    let ran = system.run(&Command::new(argv, Duration::from_secs(1)));
    assert!(matches!(ran, Err(RunError::Timeout { .. })), "{ran:?}");
    assert!(began.elapsed() < Duration::from_secs(30));
}

/// A process the command leaves behind holding its output open does not keep `run` past the deadline. Break: reading
/// the pipes without the deadline, so `run` waits as long as the left-behind `sleep` holds them.
#[test]
fn output_held_open_past_the_exit_ends_at_the_deadline() {
    let began = Instant::now();
    let argv = ["sh", "-c", "sleep 30 & echo out"].map(String::from);
    let ran = System::default().run(&Command::new(argv, Duration::from_secs(1)));
    assert!(matches!(ran, Err(RunError::Timeout { .. })), "{ran:?}");
    assert!(
        began.elapsed() < Duration::from_secs(25),
        "{:?}",
        began.elapsed()
    );
}

/// What a guest left running ends with it. Break: end the program alone, and its `sleep` holds the output open until the
/// deadline.
#[test]
fn what_a_guest_started_ends_with_it() {
    let argv = ["sh", "-c", "sleep 300 & echo out"].map(String::from);
    let done = System::default()
        .run(&Command::new(argv, Duration::from_secs(60)).guest(1_000))
        .expect("it ends");
    assert_eq!(done.stdout, b"out\n");
}

/// A guest given up on ends with all it started. Break: tell the program alone to end, and its `sleep` keeps the
/// descriptor it holds.
#[test]
fn a_guest_given_up_on_ends_with_all_it_started() {
    let dir = tempfile::tempdir().expect("a folder");
    let lock = File::create(dir.path().join("lock")).expect("a file");
    lock.lock().expect("the lock");
    let argv = ["sh", "-c", "sleep 300 & wait"].map(String::from);
    let ran = System::default().run(
        &Command::new(argv, Duration::from_secs(1))
            .guest(1_000)
            .hold(lock.as_fd()),
    );
    assert!(matches!(ran, Err(RunError::Timeout { .. })), "{ran:?}");
    drop(lock);
    let again = File::open(dir.path().join("lock")).expect("the file");
    again.lock().expect("nobody holds it");
}

/// A guest that prints more than is kept still runs to its end. Break: keep all it prints, or close its output at the
/// limit, and its next line ends it.
#[test]
fn of_a_guests_output_the_first_part_is_kept() {
    let argv = [
        "sh",
        "-c",
        "i=0; while [ $i -lt 20000 ]; do echo a line; i=$((i+1)); done; echo end >&2",
    ];
    let done = System::default()
        .run(&Command::new(argv.map(String::from), Duration::from_secs(60)).guest(7))
        .expect("it ends");
    assert_eq!(
        (done.code, done.stdout.as_slice()),
        (Some(0), &b"a line\n"[..])
    );
    assert_eq!(done.stderr, b"end\n");
}

/// Breaks: hold all that a command tells and refuse nothing; or refuse what takes just as much as it may.
#[test]
fn a_command_that_tells_more_than_it_may_is_refused() {
    let told = |most: u64| {
        let argv = ["printf", "seven b"].map(String::from);
        let command =
            Command::new(argv, Duration::from_secs(60)).at_most("the words", most);
        System::default().run(&command)
    };
    assert_eq!(told(7).expect("it ends").stdout, b"seven b");
    let refused = told(6);
    assert!(
        matches!(refused, Err(RunError::TooMuch { most: 6, .. })),
        "{refused:?}"
    );
}

/// The command that lists what it has open.
const OPEN: [&str; 2] = ["/bin/ls", "/dev/fd"];

/// A program started by itself, as a server or a session is, holds no pipe of a command that starts beside it. Break: start
/// it by `spawn` on macOS.
#[test]
fn a_program_that_is_started_by_itself_holds_nothing_of_a_command() {
    let open = || {
        let mut list = Spawn::new(OPEN[0]);
        let done = list.arg(OPEN[1]).output_alone();
        String::from_utf8(done.expect("it lists them").stdout).expect("numbers")
    };
    let alone = open();

    let beside: Vec<_> = thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..40 {
                    let command =
                        Command::new(OPEN.map(str::to_owned), Duration::from_secs(20));
                    System::default()
                        .run(&command.input("a word"))
                        .expect("it runs");
                }
            });
        }
        let threads: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| (0..40).map(|_| open()).collect::<Vec<_>>()))
            .collect();
        let each = threads
            .into_iter()
            .map(|thread| thread.join().expect("no panic"));
        each.flatten().collect()
    });

    let more = beside.iter().filter(|open| **open != alone).count();
    assert_eq!(more, 0, "of {} with more than {alone:?}", beside.len());
}

/// A command holds no pipe of one that starts beside it, whose input would else stay open. Break: let commands start side by
/// side on macOS.
#[test]
fn commands_that_start_side_by_side_hold_nothing_of_each_other() {
    let open = || {
        let list = OPEN.map(str::to_owned);
        let list = Command::new(list, Duration::from_secs(20)).input("a word");
        let done = System::default().run(&list).expect("it lists them");
        String::from_utf8(done.stdout).expect("numbers")
    };
    let alone = open();

    let beside: Vec<_> = thread::scope(|scope| {
        let threads: Vec<_> = (0..16)
            .map(|_| scope.spawn(|| (0..40).map(|_| open()).collect::<Vec<_>>()))
            .collect();
        let each = threads
            .into_iter()
            .map(|thread| thread.join().expect("no panic"));
        each.flatten().collect()
    });

    let more = beside.iter().filter(|open| **open != alone).count();
    assert_eq!(more, 0, "of {} with more than {alone:?}", beside.len());
}

/// A command that ends within its deadline gives its output and exit code.
#[test]
fn a_command_that_ends_gives_its_output() {
    let argv = ["sh", "-c", "cat; echo err >&2; exit 3"].map(String::from);
    let done = System::default()
        .run(&Command::new(argv, Duration::from_secs(10)).input("in"))
        .expect("it runs");
    assert_eq!(
        (done.code, done.stdout.as_slice(), done.stderr.as_slice()),
        (Some(3), &b"in"[..], &b"err\n"[..])
    );
    assert!(done.checked().is_err());
}

/// Stopping by a record ends its process and no other. Break: ending each child of the caller.
#[test]
fn stop_ends_the_recorded_process_and_no_other() {
    let dir = tempfile::tempdir().expect("a folder");
    let (mine, theirs) = (dir.path().join("mine.json"), dir.path().join("theirs.json"));
    let (mut held, mut other) = (held(&mine), held(&theirs));
    assert_eq!(Own::new(&mine).stop().expect("it stops"), Some(held.pid()));
    assert_eq!(
        held.ended().and_then(|status| status.signal()),
        Some(Signal::TERM.as_raw()),
        "ended by SIGTERM"
    );
    assert!(other.runs(), "another session's wait runs on");
    assert!(!mine.exists());
    assert_eq!(
        Own::new(&mine).stop().expect("nothing to stop"),
        None,
        "nothing recorded"
    );
}

/// A record whose pid now names a later process signals nobody and goes. Break: comparing the pid alone.
#[test]
fn a_pid_the_kernel_gave_to_a_later_process_is_never_signalled() {
    let dir = tempfile::tempdir().expect("a folder");
    let mut later = held(&dir.path().join("later.json"));
    let stale = dir.path().join("stale.json");
    let record = ProcessStart {
        pid: later.pid(),
        started: "Thu Jan  1 00:00:00 1970".to_owned(),
    };
    std::fs::write(&stale, serde_json::to_vec(&record).expect("a record"))
        .expect("the record is written");
    assert_eq!(Own::new(&stale).stop().expect("it reads"), None);
    assert!(later.runs(), "the later process runs on");
    assert!(!stale.exists(), "the stale record goes");
}

/// A record that does not read stays, and neither a stop nor a second hold takes it for none: the process it named runs
/// on. Break: read a damaged record as none.
#[test]
fn a_damaged_record_is_an_error_and_stays() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("w.json");
    let mut first = held(&path);
    std::fs::write(&path, "{\"pid\":").expect("the record is damaged");
    let refused = Own::new(&path)
        .stop()
        .expect_err("it names nobody")
        .to_string();
    assert!(refused.contains(&path.display().to_string()), "{refused}");
    assert!(matches!(Own::new(&path).hold(), Err(HoldError::Io(_))));
    assert!(first.runs(), "nobody ended it");
    assert!(path.exists(), "the record stays");
}

/// A held record's file goes when the hold is dropped. Break: no `Drop`.
#[test]
fn hold_removes_its_record_when_the_block_ends() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("w.json");
    let held = Own::new(&path).hold().expect("the record is written");
    let record: ProcessStart =
        serde_json::from_slice(&std::fs::read(&path).expect("the record"))
            .expect("a record");
    assert_eq!(record.pid, Pid::own());
    drop(held);
    assert!(!path.exists());
}

/// A second wait in a session whose first still runs is refused, so the one `--stop` ends is the only one. Break:
/// `Own::hold` writes over the record of a running process.
#[test]
fn a_second_hold_is_refused_while_the_first_runs_and_stop_ends_the_first() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("w.json");
    let mut first = held(&path);
    match Own::new(&path).hold() {
        Err(HoldError::Held(pid)) => assert_eq!(pid, first.pid()),
        other => panic!("the second hold should be refused, got {other:?}"),
    }
    assert_eq!(Own::new(&path).stop().expect("it stops"), Some(first.pid()));
    assert_eq!(
        first.ended().and_then(|status| status.signal()),
        Some(Signal::TERM.as_raw()),
        "the first wait ended"
    );
    let again = Own::new(&path)
        .hold()
        .expect("a wait starts once none runs");
    drop(again);
}

/// A process that holds the record already holds it again, as a wait the rebuilt binary runs by exec under the same
/// pid. Break: the refusal compares records instead of pids.
#[test]
fn the_recorded_process_holds_again() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("w.json");
    let first = Own::new(&path).hold().expect("the record is written");
    let again = Own::new(&path)
        .hold()
        .expect("the same process holds again");
    drop(again);
    drop(first);
}

/// A process that exited is gone before its parent waits on it. Break: counting a zombie as running.
#[test]
fn a_process_that_exited_is_gone_before_its_parent_waits_on_it() {
    let mut child = Spawn::new("/bin/sh")
        .args(["-c", "exit 0"])
        .spawn()
        .expect("it starts");
    let pid = RawPid::from_child(&child);
    waitid(
        WaitId::Pid(pid),
        WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
    )
    .expect("it ended, not reaped");
    assert_eq!(Pid(pid.as_raw_nonzero().get()).read(), None);
    assert!(Pid::own().read().is_some());
    child.wait().expect("reaped");
}

/// A command run holding the store lock keeps it locked after the process that took it is
/// killed, until the command ends, and no other command inherits it. Break: drop `.hold(&lock)` in `locking_child`,
/// and the lock is free the moment the parent dies.
#[test]
fn a_held_lock_outlives_its_killed_taker_until_the_command_ends() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("lock");
    std::fs::write(&path, "").expect("the lock file");
    let started = dir.path().join("lock.started");
    let end = dir.path().join("lock.end");
    let made = Spawn::new("mkfifo")
        .args([&started, &end])
        .status()
        .expect("mkfifo runs");
    assert!(made.success(), "the pipes are made");
    // Open for both, it waits for no reader; the command ends once it is closed, by a test that failed too.
    let end = File::options()
        .read(true)
        .write(true)
        .open(end)
        .expect("the end's pipe");
    let mut taker = Helper::start("process::locking_child", path.display().to_string());
    taker.ready();
    let heard = within(Duration::from_secs(10), move || {
        std::fs::read_to_string(started).expect("the pipe reads")
    });
    assert_eq!(
        heard.as_deref(),
        Some("started\n"),
        "the command never started"
    );
    taker.child.kill().expect("the taker is ours");
    taker.child.wait().expect("reaped");
    let other = File::open(&path).expect("the lock file");
    assert!(
        flock(&other, FlockOperation::NonBlockingLockExclusive).is_err(),
        "the lock went with its taker"
    );
    drop(end);
    let freed = within(Duration::from_secs(10), move || {
        flock(&other, FlockOperation::LockExclusive).is_ok()
    });
    assert_eq!(freed, Some(true), "the lock outlived the command");
}

/// What `work` answers within `time`, run on its own thread; none past it.
fn within<T: Send + 'static>(
    time: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (send, answer) = mpsc::channel();
    thread::spawn(move || {
        // A receiver gone at its deadline wants no answer.
        send.send(work()).ok();
    });
    answer.recv_timeout(time).ok()
}

/// The store lock reaches only the command run holding it: another command started while it runs does not inherit
/// the descriptor. Break: clear `FD_CLOEXEC` on the lock in the parent, and the second command sees
/// it open.
#[test]
fn a_command_run_beside_the_held_one_does_not_inherit_the_lock() {
    let dir = tempfile::tempdir().expect("a folder");
    let lock = File::create(dir.path().join("lock")).expect("the lock file");
    flock(&lock, FlockOperation::LockExclusive).expect("the lock");
    let fd = lock.as_raw_fd().to_string();
    let probe = |command: Command| -> String {
        let done = System::default().run(&command).expect("it runs");
        String::from_utf8_lossy(&done.stdout).trim().to_owned()
    };
    let check = [
        "sh",
        "-c",
        "if [ -e /dev/fd/$1 ]; then echo open; else echo closed; fi; sleep 1",
        "sh",
        &fd,
    ]
    .map(String::from);
    let held = thread::scope(|scope| {
        let held = scope.spawn(|| {
            probe(Command::new(check.clone(), Duration::from_secs(10)).hold(lock.as_fd()))
        });
        let beside = probe(Command::new(check.clone(), Duration::from_secs(10)));
        assert_eq!(
            beside, "closed",
            "a command run beside the held one inherited the lock"
        );
        held.join().expect("the held command ran")
    });
    assert_eq!(held, "open", "the held command has the lock");
}

#[test]
fn an_exit_watch_waits_for_the_childs_exit_and_leaves_it_for_its_parent_to_reap() {
    let mut child = Spawn::new("sleep").arg("30").spawn().expect("sleep starts");
    let Err(exited) = Exited::watch(&child).within(Duration::from_millis(200)) else {
        panic!("the child runs, so the watch comes back");
    };
    let Err(exited) = exited.within(Duration::from_millis(200)) else {
        panic!("the watch that came back sees the child still run");
    };
    child.kill().expect("the child is killed");
    let Ok(ended) = exited.within(Duration::from_secs(10)) else {
        panic!("the watch sees the exit");
    };
    ended.expect("the wait read its exit");
    let status = child
        .try_wait()
        .expect("the parent waits")
        .expect("its exit, unreaped until now");
    assert_eq!(status.signal(), Some(9));
}

/// A process `pid` under `ppid`, started at `since`.
fn started(pid: i32, ppid: i32, since: i64) -> Proc {
    Proc {
        pid: Pid(pid),
        ppid: Pid(ppid),
        exe: String::new(),
        argv: Vec::new(),
        env: None,
        since,
    }
}

/// Break: follow a parent whatever its start.
#[test]
fn an_ancestor_chain_ends_below_a_parent_started_after_its_child() {
    let table: BTreeMap<Pid, Proc> = [
        started(30, 20, 300),
        started(20, 10, 200),
        started(10, 5, 400),
        started(5, 1, 100),
    ]
    .into_iter()
    .map(|proc| (proc.pid, proc))
    .collect();
    let chain = Pid(30).ancestors_by(|pid| table.get(&pid).cloned());
    let pids: Vec<Pid> = chain.iter().map(|proc| proc.pid).collect();
    assert_eq!(pids, [Pid(30), Pid(20)]);
}

/// Break: derive the input's debug text, and it lists the credential's bytes.
#[test]
fn a_command_s_debug_text_shows_nothing_of_its_input() {
    let command =
        Command::new(["true".to_owned()], Duration::from_secs(1)).input("key-0");
    let shown = format!("{command:?}");
    assert!(shown.contains("Input(5 bytes)"), "{shown}");
    for hidden in ["key-0", "107, 101"] {
        assert!(!shown.contains(hidden), "{shown}");
    }
}

/// Each part is said once the command answered the one before. Break: say all at once, and the second is told nothing of
/// the first answer; or take the standard input for a command that has no input, and the talk says nothing.
#[test]
fn a_talk_says_each_part_by_what_the_command_answered() {
    let echoed = Command::new(["cat".to_owned()], Duration::from_secs(20)).talk(
        |heard| match heard {
            b"" => Say::Ask(b"one\ntwo\n".to_vec(), 2),
            heard => Say::Last([b"heard ", heard].concat()),
        },
    );
    let done = System::default().run(&echoed).expect("cat runs");
    assert_eq!(done.stdout, b"one\ntwo\nheard one\ntwo\n");
    assert!(done.succeeded());
}

/// Break: wait for the answer of a command that is gone, and it ends at its deadline alone.
#[test]
fn a_command_that_leaves_a_talk_early_ends_it() {
    let leaves = Command::new(
        ["sh", "-c", "read line; echo $line; exit 3"].map(str::to_owned),
        Duration::from_secs(20),
    );
    let done = System::default().run(&leaves.talk(|_| Say::Ask(b"one\n".to_vec(), 1)));
    let done = done.expect("it ends by itself");
    assert_eq!(
        (done.code, done.stdout.as_slice()),
        (Some(3), &b"one\n"[..])
    );
}
