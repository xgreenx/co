//! The harness member a process runs for, named by the launcher launchd runs above it, when no Claude Code process
//! runs above it.

use std::{
    fs,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    LauncherRecord,
    LauncherRoots,
    Pid,
    Proc,
    RunError,
    SessionRecords,
    company::LAUNCHD_PREFIX,
    daemon::StoreId,
};
use co_fixtures::logs::Warnings;
use co_store::roster::{
    Callers,
    StartedPrograms,
};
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
        self.asked
            .lock()
            .expect("no test thread panicked")
            .push(target);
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

/// A record that a launcher left.
trait Launched {
    /// `ruby-1`'s launcher folder holding it, a Claude Code records folder with no record, and `launchd`.
    fn callers(
        &self,
        launchd: Arc<dyn CommandRunner + Send + Sync>,
    ) -> (TempDir, Callers);
}

impl Launched for LauncherRecord {
    fn callers(
        &self,
        launchd: Arc<dyn CommandRunner + Send + Sync>,
    ) -> (TempDir, Callers) {
        let dir = TempDir::new().expect("a temp dir");
        let member = dir.path().join("co-harness").join("ruby-1");
        fs::create_dir_all(&member).expect("the launcher folder is made");
        let body = serde_json::to_vec(self).expect("the record serializes");
        fs::write(member.join(LauncherRecord::FILE), body)
            .expect("the record is written");
        fs::create_dir_all(dir.path().join("sessions"))
            .expect("the records folder is made");
        let callers = Callers {
            records: SessionRecords(dir.path().join("sessions")),
            launchers: LauncherRoots {
                folder: dir.path().join("co-harness"),
                launchd,
            },
            started: Some(StartedPrograms::of(dir.path())),
        };
        (dir, callers)
    }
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
    let (_dir, callers) = recorded(STARTED).callers(launchd.clone());
    assert_eq!(
        callers.session(&chain()),
        Some(("local_ruby-1".to_owned(), None))
    );
    let asked = launchd.asked.lock().expect("no test thread panicked");
    assert!(
        asked.len() == 1
            && asked[0].ends_with(&format!("/{LAUNCHD_PREFIX}.harness.ruby-1")),
        "launchd is asked for ruby-1's job: {asked:?}"
    );
}

/// A record naming the launcher's pid with another start time names a process that has since ended: the pid now
/// runs another process, which names no member. Break: drop the start time from `launcher_in`, and it names ruby-1.
#[test]
fn a_launcher_pid_with_another_start_time_names_no_member() {
    let launchd = running(LAUNCHER);
    let (_dir, callers) = recorded(STARTED - 90_000).callers(launchd.clone());
    assert_eq!(callers.session(&chain()), None);
    assert!(
        launchd
            .asked
            .lock()
            .expect("no test thread panicked")
            .is_empty(),
        "an ancestor no record names asks launchd nothing"
    );
}

/// A record is a file any process can write: one naming an ancestor launchd does not run for the member's job names
/// no member. Break: drop the launchd check, and a record written by hand names ruby-1.
#[test]
fn a_recorded_ancestor_launchd_does_not_run_names_no_member() {
    let (_dir, callers) = recorded(STARTED).callers(running(LAUNCHER + 1));
    assert_eq!(callers.session(&chain()), None);
}

/// A launchd that does not answer names no member. Break: answer the record's member on launchd's error, and the
/// record alone names ruby-1.
#[test]
fn a_launchd_that_does_not_answer_names_no_member() {
    let (_dir, callers) = recorded(STARTED).callers(Arc::new(Unanswering));
    assert_eq!(callers.session(&chain()), None);
}

/// A process with no launcher folder above it names no member, and a launcher folder with no record names none.
#[test]
fn a_process_under_no_recorded_launcher_names_no_member() {
    let (dir, callers) = LauncherRecord::default().callers(running(LAUNCHER));
    assert_eq!(callers.session(&chain()), None);
    fs::remove_file(
        dir.path()
            .join("co-harness")
            .join("ruby-1")
            .join(LauncherRecord::FILE),
    )
    .expect("the record is removed");
    assert_eq!(callers.session(&chain()), None);
    assert_eq!(
        LauncherRecord::read(&dir.path().join("co-harness").join("ruby-1"))
            .expect("no record"),
        LauncherRecord::default()
    );
}

/// A command below a started program is its member's, also where a claude runs between the two, and one below another
/// process with the same pid is nobody's. Breaks: go by the pid alone; or name the claude in a started program for itself.
#[test]
fn a_process_under_a_started_program_is_its_members() {
    let (dir, callers) = LauncherRecord::default().callers(running(LAUNCHER));
    let program = proc(LAUNCHER, 1, STARTED);
    let cook = "cook-1".parse().expect("a name");
    StartedPrograms::of(dir.path())
        .keep(&cook, &program.start())
        .expect("the record is kept");
    let claude = proc(30000, LAUNCHER, STARTED + 1);
    let record = format!(
        r#"{{"pid": 30000, "procStart": "{}", "sessionId": "c-1"}}"#,
        claude.start().started
    );
    fs::write(callers.records.0.join("30000.json"), record)
        .expect("the record is written");
    assert_eq!(
        callers.session(&chain()).map(|(id, _)| id),
        Some("local_cook-1".to_owned())
    );
    let later = [
        proc(31000, LAUNCHER, STARTED + 300),
        proc(LAUNCHER, 1, STARTED + 60),
    ];
    assert_eq!(callers.session(&later), None);
}

/// Breaks: ask one store alone; or go by the pid.
#[test]
fn a_program_started_in_any_store_is_found_among_them_all() {
    let state = TempDir::new().expect("a temp dir");
    let any = |chain: &[Proc]| StartedPrograms::any(state.path(), None, chain);
    assert!(!any(&chain()).expect("no store stands"));
    fs::write(state.path().join("a-file"), "").expect("a file beside the stores");
    fs::create_dir(state.path().join("one")).expect("a store without a record");
    let other = state.path().join("other");
    let cook = "cook-1".parse().expect("a name");
    StartedPrograms::of(&other)
        .keep(&cook, &proc(LAUNCHER, 1, STARTED).start())
        .expect("the record is kept");

    assert!(any(&chain()).expect("the records read"));
    assert!(!any(&[proc(LAUNCHER, 1, STARTED + 60)]).expect("the records read"));
}

/// Breaks: refuse for a record of another store that does not read, or pass over it without a word, or over those beside it;
/// or take one of the own store for none, or read the own store after one that names a member.
#[test]
fn a_damaged_record_refuses_in_its_own_store_alone() {
    let state = TempDir::new().expect("a temp dir");
    let tasks = TempDir::new().expect("the own store");
    let own = StoreId::of(tasks.path()).expect("its id");
    let other = "2".repeat(StoreId::LEN);
    let any =
        |chain: &[Proc]| StartedPrograms::any(state.path(), Some(tasks.path()), chain);
    let programs = StartedPrograms::of(&state.path().join(&other));
    let cook = "cook-1".parse().expect("a name");
    let program = proc(LAUNCHER, 1, STARTED).start();
    programs.keep(&cook, &program).expect("the record is kept");
    let damaged = state.path().join(&other).join("started/baker-1");
    fs::write(&damaged, "{").expect("a damaged record");

    let (found, log) = Warnings::during(|| any(&chain()));
    assert!(found.expect("the whole record beside it"));
    assert!(log.contains(&damaged.display().to_string()), "{log}");
    assert!(!any(&[proc(LAUNCHER, 1, STARTED + 60)]).expect("no member's"));

    let folder = state.path().join(own.as_str()).join("started");
    fs::create_dir_all(&folder).expect("the own store's folder");
    let damaged = folder.join("cook-1");
    fs::write(&damaged, "{").expect("a damaged record");
    // The system lists the stores in an order of its own: of so many, one that names the member comes before the own.
    for digit in 0..=0xf {
        let other = format!("{digit:x}").repeat(StoreId::LEN);
        let programs = StartedPrograms::of(&state.path().join(other));
        programs.keep(&cook, &program).expect("the record is kept");
    }
    let why = any(&chain()).expect_err("nobody can tell").to_string();
    assert!(why.contains(&damaged.display().to_string()), "{why}");
}
