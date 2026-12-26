//! A woken claude's environment, an allowlist, and how a wake is known by it.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::{
        self,
        BufRead,
        BufReader,
        Write,
    },
    process::{
        Child,
        Command,
        Stdio,
    },
};

use co_core::{
    CLAUDE_CHILD,
    HOST_SESSION,
    Pid,
    SessionRecord,
    SessionRecords,
    Sessions,
};
use co_messages::envelope::COMPACT_WINDOW;
use co_staff::{
    wake::WakeEnv,
    wakes::{
        Kernel,
        Processes,
        Wakes,
    },
};
use co_sys::Entry;
use tempfile::TempDir;

#[test]
fn a_wake_keeps_where_it_runs_and_none_of_the_watchers_secrets() {
    let parent: Vec<(OsString, OsString)> = [
        ("HOME", "/Users/someone"),
        ("PATH", "/usr/bin:/bin"),
        ("GH_TOKEN", "ghs_secret"),
        ("ANTHROPIC_API_KEY", "sk-secret"),
        ("HTTPS_PROXY", "http://other:1"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "real-token"),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v.into()))
    .collect();
    let env = WakeEnv::of("local_dev2", parent);
    let mut command = Command::new("/usr/bin/env");
    env.apply(&mut command);
    let out = command.output().expect("env runs");
    let seen: BTreeMap<String, String> = String::from_utf8(out.stdout)
        .expect("text")
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let compact = COMPACT_WINDOW.to_string();
    let expected: BTreeMap<String, String> = [
        ("HOME", "/Users/someone"),
        ("PATH", "/usr/bin:/bin"),
        ("HTTPS_PROXY", "http://127.0.0.1:8080"),
        ("NODE_EXTRA_CA_CERTS", "/Users/someone/.proxy/ca.pem"),
        ("CLAUDE_CODE_HOST_SESSION_ID", "local_dev2"),
        ("CO_WATCHER_WAKE", "1"),
        ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", compact.as_str()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    assert_eq!(seen, expected);
}

#[test]
fn a_wake_is_known_by_the_environment_its_claude_started_with() {
    let mut command = Command::new("/usr/bin/env");
    WakeEnv::of("local_peer", []).apply(&mut command);
    let mine: BTreeMap<String, String> = command
        .get_envs()
        .filter_map(|(k, v)| Some((k.to_str()?.to_owned(), v?.to_str()?.to_owned())))
        .collect();
    let with = |key: &str, value: &str| {
        let mut env = mine.clone();
        env.insert(key.to_owned(), value.to_owned());
        env
    };
    let host_only = BTreeMap::from([(HOST_SESSION.to_owned(), "local_peer".to_owned())]);
    for (env, expected) in [
        (mine.clone(), Some("local_peer")),
        (with(HOST_SESSION, "local_other"), Some("local_other")),
        (host_only, None),
        (with(CLAUDE_CHILD, "1"), None),
    ] {
        assert_eq!(WakeEnv::woken(&env), expected, "{env:?}");
    }
}

/// Claude's folder of session records.
struct Records(TempDir);

impl Records {
    fn new() -> Records {
        Records(tempfile::tempdir().expect("a records folder"))
    }

    fn all(&self) -> Sessions {
        SessionRecords(self.0.path().to_owned())
            .all()
            .expect("the records")
    }

    /// Records process `pid`, started at `started`, as claude records a session.
    fn keep(&self, pid: u32, started: &str) {
        let record = SessionRecord {
            pid: Some(i32::try_from(pid).expect("a pid")),
            proc_start: Some(started.to_owned()),
            session_id: Some(format!("c-{pid}")),
            ..SessionRecord::default()
        };
        let record = serde_json::to_vec(&record).expect("a record");
        fs::write(self.0.path().join(format!("{pid}.json")), record).expect("its record");
    }

    /// A recorded session process: this test binary again, running `session_child`, its environment `env` or the
    /// test's own.
    fn session(&self, env: Option<WakeEnv>) -> Child {
        let mut command =
            Command::new(std::env::current_exe().expect("this test binary"));
        command
            .args([
                "--ignored",
                "--exact",
                "--nocapture",
                "--test-threads=1",
                "wake::session_child",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if let Some(env) = env {
            env.apply(&mut command);
        }
        let mut child = command.spawn().expect("the child starts");
        let mut out = BufReader::new(child.stdout.take().expect("its output"));
        let mut line = String::new();
        while !line.contains("ready:") {
            line.clear();
            assert_ne!(
                out.read_line(&mut line).expect("its output reads"),
                0,
                "the child ended first"
            );
        }
        let pid = Pid(i32::try_from(child.id()).expect("a pid"));
        self.keep(
            child.id(),
            &pid.read().expect("its process").start().started,
        );
        child
    }
}

/// The session process [`Records::session`] starts: it says it runs, then reads until its parent stops it or ends.
#[test]
#[ignore = "the child the runs case starts"]
fn session_child() {
    writeln!(io::stdout(), "ready:").expect("the parent reads");
    io::copy(&mut io::stdin(), &mut io::sink()).expect("the parent's pipe reads");
}

#[test]
fn a_wake_runs_while_a_live_session_process_started_with_its_environment() {
    let records = Records::new();
    let wakes = Wakes::default();
    let mut plain = records.session(None);
    assert!(
        !wakes.runs("local_peer", &records.all()),
        "a session with no wake's environment"
    );
    let mut woken = records.session(Some(WakeEnv::of("local_peer", [])));
    assert!(wakes.runs("local_peer", &records.all()));
    assert!(
        !wakes.runs("local_other", &records.all()),
        "another member's wake"
    );
    let pid = woken.id();
    records.keep(pid, "Thu Jan  1 00:00:00 1970");
    assert!(
        !wakes.runs("local_peer", &records.all()),
        "a record of an earlier process with its pid"
    );
    woken.kill().expect("a kill");
    woken.wait().expect("reaped");
    assert!(
        !wakes.runs("local_peer", &records.all()),
        "its process is gone"
    );
    plain.kill().expect("a kill");
    plain.wait().expect("reaped");
}

/// The kernel's processes, counting the environments read, each process named `name` once it is set (an exec keeps a
/// process's pid and start and gives it a new name), and the first `refused` environment reads failing.
#[derive(Default)]
struct Counted {
    reads: Cell<usize>,
    name: RefCell<Option<String>>,
    refused: Cell<usize>,
}

impl Processes for &Counted {
    fn entry(&self, pid: i32) -> Option<Entry> {
        let mut entry = Kernel.entry(pid)?;
        if let Some(name) = self.name.borrow().as_ref() {
            entry.name.clone_from(name);
        }
        Some(entry)
    }

    fn env(&self, pid: i32, since: i64) -> Option<BTreeMap<String, String>> {
        self.reads.set(self.reads.get() + 1);
        if self.refused.get() > 0 {
            self.refused.set(self.refused.get() - 1);
            return None;
        }
        Kernel.env(pid, since)
    }
}

/// Looks after the first read no process's environment again. Break: `Wakes::runs` keeping nothing between looks (six
/// reads after the third look).
#[test]
fn a_process_s_environment_is_read_once_across_looks() {
    let records = Records::new();
    let counted = Counted::default();
    let wakes = Wakes::reading(&counted);
    let mut plain = records.session(None);
    let mut woken = records.session(Some(WakeEnv::of("local_peer", [])));
    assert!(wakes.runs("local_peer", &records.all()));
    assert!(!wakes.runs("local_other", &records.all()));
    assert!(wakes.runs("local_peer", &records.all()));
    assert_eq!(
        counted.reads.get(),
        2,
        "one read for each of the two processes"
    );
    for child in [&mut woken, &mut plain] {
        child.kill().expect("a kill");
        child.wait().expect("reaped");
    }
}

/// A process at the same pid and start under a new name, as an exec leaves it, has its environment read again. Break:
/// key the kept environments on the pid and start alone.
#[test]
fn an_exec_has_its_environment_read_again() {
    let records = Records::new();
    let counted = Counted::default();
    let wakes = Wakes::reading(&counted);
    let mut woken = records.session(Some(WakeEnv::of("local_peer", [])));
    assert!(wakes.runs("local_peer", &records.all()));
    *counted.name.borrow_mut() = Some("exec-ed".to_owned());
    assert!(wakes.runs("local_peer", &records.all()));
    assert_eq!(
        counted.reads.get(),
        2,
        "the new image's environment is read"
    );
    woken.kill().expect("a kill");
    woken.wait().expect("reaped");
}

/// A wake whose environment did not read is read again at the next look, and found. Break: keep a failed read as no
/// wake, so the member's mail reaches its session for as long as the wake runs.
#[test]
fn an_environment_that_did_not_read_is_read_at_the_next_look() {
    let records = Records::new();
    let counted = Counted::default();
    counted.refused.set(1);
    let wakes = Wakes::reading(&counted);
    let mut woken = records.session(Some(WakeEnv::of("local_peer", [])));
    assert!(
        !wakes.runs("local_peer", &records.all()),
        "its environment did not read"
    );
    assert!(wakes.runs("local_peer", &records.all()));
    assert_eq!(counted.reads.get(), 2);
    woken.kill().expect("a kill");
    woken.wait().expect("reaped");
}
