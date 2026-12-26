//! A process's pid version, the file it runs and its process table entry, read by its pid.

use std::{
    env,
    fs,
    io::{
        self,
        Read,
    },
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
        Stdio,
    },
    time::{
        SystemTime,
        UNIX_EPOCH,
    },
};

use co_sys::Process;
use tempfile::TempDir;

/// A copy of this test program in a folder of its own, run as `waits_for_its_input`. macOS ends a copy of a system
/// program such as `cat` at its start.
struct Waiter {
    folder: TempDir,
    path: PathBuf,
}

impl Waiter {
    /// The copy `name`. `cp` writes it: a child the other test forks would hold a file this process writes, and Linux
    /// runs no file open for writing.
    fn named(name: &str) -> Waiter {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join(name);
        let own = env::current_exe().expect("this program's path");
        let copied = Command::new("cp")
            .arg(own)
            .arg(&path)
            .status()
            .expect("cp runs");
        assert!(copied.success(), "the program is copied");
        Waiter { folder, path }
    }
}

/// Starts the waiter at `path`, and returns once it has written a byte: on Linux a child just started may still name
/// the program that started it.
fn started(path: &Path) -> Child {
    let mut child = Command::new(path)
        .args([
            "--ignored",
            "--exact",
            "--nocapture",
            "process_entry::waits_for_its_input",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the waiter runs");
    let output = child.stdout.as_mut().expect("its output");
    output.read_exact(&mut [0]).expect("a byte");
    child
}

/// The waiter: it runs until its input ends.
#[test]
#[ignore = "the program the other tests start"]
fn waits_for_its_input() {
    io::copy(&mut io::stdin(), &mut io::sink()).expect("its input");
}

#[cfg(target_os = "macos")]
#[test]
fn a_running_process_has_a_version_and_a_reaped_one_none() {
    let own = i32::try_from(std::process::id()).expect("a pid fits an i32");
    assert!(Process(own).version().is_some());
    let mut child = Command::new("/usr/bin/true").spawn().expect("true runs");
    let pid = i32::try_from(child.id()).expect("a pid fits an i32");
    child.wait().expect("true ends");
    assert_eq!(Process(pid).version(), None);
}

/// A process started through a link runs the file the link named, and keeps naming it once the link turns. Break: read
/// the path it was started with (`sysinfo`'s `exe`); it names the link.
#[test]
fn a_process_started_through_a_link_runs_the_file_it_named_after_the_link_turns() {
    let waiter = Waiter::named("first");
    let link = waiter.folder.path().join("current");
    symlink(&waiter.path, &link).expect("the link is made");
    let mut child = started(&link);
    let pid = i32::try_from(child.id()).expect("a pid fits an i32");
    fs::remove_file(&link).expect("the link goes");
    symlink("/usr/bin/true", &link).expect("the link turns");
    let file = Process(pid).file();
    child.kill().expect("the waiter stops");
    child.wait().expect("the waiter ends");
    let first = waiter.path.canonicalize().expect("the copy's path");
    assert_eq!(
        file.map(|file| file.canonicalize().unwrap_or(file)),
        Some(first)
    );
    assert_eq!(Process(pid).file(), None);
}

/// A running process's entry names its program and the second it started, and a reaped one has none. Break: read the
/// start's microseconds for its seconds, or the name past its end.
#[test]
fn a_process_entry_names_its_program_and_its_start() {
    let waiter = Waiter::named("waiter");
    let second = || {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("after the epoch");
        i64::try_from(now.as_secs()).expect("seconds fit an i64")
    };
    // Linux tells when it booted in whole seconds, so a start counted from there may read a second early.
    let before = second() - i64::from(cfg!(target_os = "linux"));
    let mut child = started(&waiter.path);
    let after = second();
    let pid = i32::try_from(child.id()).expect("a pid fits an i32");
    let entry = Process(pid).entry().expect("its entry");
    child.kill().expect("the waiter stops");
    child.wait().expect("the waiter ends");
    assert_eq!(entry.name, "waiter");
    assert!(!entry.exited);
    assert!(
        (before..=after).contains(&entry.since),
        "{} not in {before}..={after}",
        entry.since
    );
    assert_eq!(Process(pid).entry(), None);
}

/// Memory a process fills adds to what it holds, and a reaped one holds none. Break: read what is shared.
#[test]
fn a_process_s_memory_grows_by_what_it_fills() {
    const FILLED: usize = 64 * 1024 * 1024;
    let own = Process(i32::try_from(std::process::id()).expect("a pid fits an i32"));
    let before = own.memory().expect("this process's memory");
    let filled = std::hint::black_box(vec![1_u8; FILLED]);
    let after = own.memory().expect("this process's memory");
    let grown = after.saturating_sub(before);
    // The other tests of this program take and free some at the same time.
    let half = FILLED as u64 / 2;
    assert!((half..half * 4).contains(&grown), "{before} to {after}");
    drop(filled);

    let mut child = Command::new("/usr/bin/true").spawn().expect("true runs");
    let pid = i32::try_from(child.id()).expect("a pid fits an i32");
    child.wait().expect("true ends");
    assert_eq!(Process(pid).memory(), None);
}
