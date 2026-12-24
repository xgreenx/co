//! The harness member a process runs for, named by the launcher launchd runs above it, when no Claude Code process
//! runs above it.

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use co_core::company::LAUNCHD_PREFIX;
use co_core::{
    Callers, Command, CommandRunner, Done, LauncherRecord, LauncherRoots, Pid, Proc, ProcessStart, RunError,
    SessionRecords,
};
use co_fixtures::logs::Warnings;
use tempfile::TempDir;

/// When the launcher started, in seconds since the epoch, as the kernel gives it.
const STARTED: i64 = 1_797_588_000;
/// The launcher's pid.
const LAUNCHER: i32 = 24209;

/// A launchd that runs one process for one job and knows no other, and keeps the jobs it was asked about.
struct Launchd {
    label: String,
    pid: i32,
    asked: Mutex<Vec<String>>,
}

impl CommandRunner for Launchd {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let target = command.argv()[2].clone();
        let known = target.ends_with(&format!("/{}", self.label));
        self.asked.lock().expect("no test thread panicked").push(target);
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(if known { 0 } else { 113 }),
            signal: None,
            stdout: if known {
                format!("{} = {{\n\tpid = {}\n}}\n", self.label, self.pid).into_bytes()
            } else {
                Vec::new()
            },
            stderr: Vec::new(),
        })
    }
}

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

/// A command under a vendor CLI under the launcher, as `Pid::ancestors` lists it: the caller first.
fn chain() -> Vec<Proc> {
    vec![
        proc(31000, 30000, STARTED + 300),
        proc(30000, LAUNCHER, STARTED + 1),
        proc(LAUNCHER, 1, STARTED),
    ]
}

/// A launchd that answers nothing: `launchctl` ran past its deadline.
struct Unanswering;

impl CommandRunner for Unanswering {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        Err(RunError::Timeout {
            program: command.argv()[0].clone(),
            deadline: Duration::from_secs(30),
        })
    }
}

/// launchd running `running` for ruby-1's job.
fn running(running: i32) -> Arc<Launchd> {
    Arc::new(Launchd {
        label: format!("{LAUNCHD_PREFIX}.harness.ruby-1"),
        pid: running,
        asked: Mutex::default(),
    })
}

/// `ruby-1`'s launcher folder holding `record`, a Claude Code records folder with no record, and `launchd`.
fn callers(record: &LauncherRecord, launchd: Arc<dyn CommandRunner + Send + Sync>) -> (TempDir, Callers) {
    let dir = TempDir::new().expect("a temp dir");
    let member = dir.path().join("co-harness").join("ruby-1");
    fs::create_dir_all(&member).expect("the launcher folder is made");
    let body = serde_json::to_vec(record).expect("the record serializes");
    fs::write(member.join(LauncherRecord::FILE), body).expect("the record is written");
    fs::create_dir_all(dir.path().join("sessions")).expect("the records folder is made");
    let callers = SessionRecords(dir.path().join("sessions")).with_launchers(LauncherRoots {
        folder: dir.path().join("co-harness"),
        launchd,
    });
    (dir, callers)
}

/// A record that names the launcher as started at `since`.
fn recorded(since: i64) -> LauncherRecord {
    LauncherRecord {
        launcher: Some(proc(LAUNCHER, 1, since).start()),
        ..LauncherRecord::default()
    }
}

/// A process whose ancestor is the launcher ruby-1's record names, by pid and start time, and launchd runs for
/// that job, runs as ruby-1's session, which runs no Claude conversation.
#[test]
fn a_process_under_a_recorded_launcher_is_its_members() {
    let launchd = running(LAUNCHER);
    let (_dir, callers) = callers(&recorded(STARTED), launchd.clone());
    assert_eq!(callers.session(&chain()), Some(("local_ruby-1".to_owned(), None)));
    let asked = launchd.asked.lock().expect("no test thread panicked");
    assert!(
        asked.len() == 1 && asked[0].ends_with(&format!("/{LAUNCHD_PREFIX}.harness.ruby-1")),
        "launchd is asked for ruby-1's job: {asked:?}"
    );
}

/// A record naming the launcher's pid with another start time names a process that has since ended: the pid now
/// runs another process, which names no member. Break: drop the start time from `launcher_in`, and it names ruby-1.
#[test]
fn a_launcher_pid_with_another_start_time_names_no_member() {
    let launchd = running(LAUNCHER);
    let (_dir, callers) = callers(&recorded(STARTED - 90_000), launchd.clone());
    assert_eq!(callers.session(&chain()), None);
    assert!(
        launchd.asked.lock().expect("no test thread panicked").is_empty(),
        "an ancestor no record names asks launchd nothing"
    );
}

/// A record is a file any process can write: one naming an ancestor launchd does not run for the member's job names
/// no member. Break: drop the launchd check, and a record written by hand names ruby-1.
#[test]
fn a_recorded_ancestor_launchd_does_not_run_names_no_member() {
    let (_dir, callers) = callers(&recorded(STARTED), running(LAUNCHER + 1));
    assert_eq!(callers.session(&chain()), None);
}

/// A launchd that does not answer names no member. Break: answer the record's member on launchd's error, and the
/// record alone names ruby-1.
#[test]
fn a_launchd_that_does_not_answer_names_no_member() {
    let (_dir, callers) = callers(&recorded(STARTED), Arc::new(Unanswering));
    assert_eq!(callers.session(&chain()), None);
}

/// A process with no launcher folder above it names no member, and a launcher folder with no record names none.
#[test]
fn a_process_under_no_recorded_launcher_names_no_member() {
    let (dir, callers) = callers(&LauncherRecord::default(), running(LAUNCHER));
    assert_eq!(callers.session(&chain()), None);
    fs::remove_file(dir.path().join("co-harness").join("ruby-1").join(LauncherRecord::FILE))
        .expect("the record is removed");
    assert_eq!(callers.session(&chain()), None);
    assert_eq!(
        LauncherRecord::read(&dir.path().join("co-harness").join("ruby-1")).expect("no record"),
        LauncherRecord::default()
    );
}

/// A record cut short is an error for whoever acts on it, and one warning for whoever only looks; a file beside the
/// launchers' folders is no launcher and no warning. Break: take a record that does not parse for one that names no
/// process.
#[test]
fn a_record_that_does_not_parse_is_an_error_and_a_file_among_the_folders_holds_none() {
    let folder = TempDir::new().expect("a folder");
    fs::write(folder.path().join(LauncherRecord::FILE), r#"{"pid": 4242, "sta"#).expect("a record cut short");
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
        (record.launcher, record.harness, record.limits.len(), record.limits_at),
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
    assert_eq!(LauncherRecord::read(folder.path()).expect("the record"), record);
}
