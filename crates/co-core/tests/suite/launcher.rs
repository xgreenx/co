//! A harness member's launcher record: how it is read and which keys it keeps.

use std::fs;

use co_core::{
    LauncherRecord,
    Pid,
    Proc,
    ProcessStart,
};
use co_fixtures::logs::Warnings;
use tempfile::TempDir;

/// When the launcher started, in seconds since the epoch, as the kernel gives it.
const STARTED: i64 = 1_797_588_000;
/// The launcher's pid.
const LAUNCHER: i32 = 24209;

fn proc(pid: i32, ppid: i32, since: i64) -> Proc {
    Proc {
        pid: Pid(pid),
        ppid: Pid(ppid),
        exe: "/bin/sh".to_owned(),
        argv: vec!["sh".to_owned()],
        env: None,
        since,
    }
}

/// A record that names the launcher as started at `since`.
fn recorded(since: i64) -> LauncherRecord {
    LauncherRecord {
        launcher: Some(proc(LAUNCHER, 1, since).start()),
        ..LauncherRecord::default()
    }
}

/// A record cut short is an error for whoever acts on it, and one warning for whoever only looks; a file beside the
/// launchers' folders is no launcher and no warning. Break: take a record that does not parse for one that names no
/// process.
#[test]
fn a_record_that_does_not_parse_is_an_error_and_a_file_among_the_folders_holds_none() {
    let folder = TempDir::new().expect("a folder");
    fs::write(
        folder.path().join(LauncherRecord::FILE),
        r#"{"pid": 4242, "sta"#,
    )
    .expect("a record cut short");
    LauncherRecord::read(folder.path()).expect_err("no whole record");
    let (record, log) = Warnings::during(|| LauncherRecord::look(folder.path()));
    assert_eq!(record, LauncherRecord::default());
    assert!(log.contains("the record does not read"), "{log}");

    let file = folder.path().join("settings.pf");
    fs::write(&file, "").expect("a file");
    let (record, log) = Warnings::during(|| LauncherRecord::look(&file));
    assert_eq!((record, log), (LauncherRecord::default(), String::new()));
}

/// A record an earlier launcher wrote, its CLI's usage answer kept as text under `usage`, reads with no limits yet.
#[test]
fn a_record_holding_an_earlier_launchers_usage_text_reads_with_no_limits() {
    let folder = TempDir::new().expect("a folder");
    fs::write(
        folder.path().join(LauncherRecord::FILE),
        r#"{"launcher":24209,"launcher_started":"Thu Dec 18 10:00:00 2026","usage":"{\"command\":{}}","usage_at":"2026-12-14T11:05:51Z"}"#,
    )
    .expect("a record");

    let record = LauncherRecord::read(folder.path()).expect("the record");

    let launcher = ProcessStart {
        pid: Pid(LAUNCHER),
        started: "Thu Dec 18 10:00:00 2026".to_owned(),
    };
    assert_eq!(
        (
            record.launcher,
            record.harness,
            record.limits.len(),
            record.limits_at
        ),
        (Some(launcher), None, 0, None)
    );
}

/// The keys a launcher that runs an earlier build reads its processes by.
#[derive(Debug, PartialEq, serde::Deserialize)]
struct Keys {
    pid: i32,
    started: String,
    launcher: i32,
    launcher_started: String,
}

/// A record names each process by its two keys, a pid of 0 and no start for one that does not run. Break: write
/// `harness` as a key of its own, and an earlier build reads no process.
#[test]
fn a_record_keeps_the_keys_an_earlier_build_reads() {
    let folder = TempDir::new().expect("a folder");
    let record = recorded(STARTED);
    record.save(folder.path()).expect("it writes");

    let text = fs::read(folder.path().join(LauncherRecord::FILE)).expect("the record");

    let launcher = proc(LAUNCHER, 1, STARTED).start();
    assert_eq!(
        serde_json::from_slice::<Keys>(&text).expect("its keys"),
        Keys {
            pid: 0,
            started: String::new(),
            launcher: LAUNCHER,
            launcher_started: launcher.started,
        }
    );
    assert_eq!(
        LauncherRecord::read(folder.path()).expect("the record"),
        record
    );
}
