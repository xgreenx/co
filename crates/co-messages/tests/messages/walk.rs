//! The walk from a daemon's caller to its member over real processes: a copy of this test binary named `claude`,
//! recorded as Claude Code records its session's process, is the caller.

use std::{
    env,
    ffi::OsString,
    fs,
    io::{
        self,
        BufRead,
        BufReader,
        Read as _,
        Write as _,
    },
    process::{
        self,
        Command,
        Stdio,
    },
    sync::Arc,
};

use co_core::{
    Home,
    LauncherRoots,
    Pid,
    Refusal,
    SessionRecord,
    SessionRecords,
    System,
    daemon::Caller,
};
use co_fixtures::member_name;
use co_messages::{
    answer::Identify,
    members::{
        Reach,
        Staff,
        Walk,
    },
};
use co_store::roster::{
    Callers,
    Directory,
    StartedPrograms,
};
use co_sys::Process;

const ME: &str = "local_me";
/// Set in the claude child: the home whose session records name it.
const CHILD_HOME: &str = "CO_WALK_TEST_CHILD_HOME";
/// The line the claude child prints once its record is written.
const RECORDED: &str = "co-walk-test: recorded";
/// The test the claude child runs, in its child part.
const TEST: &str =
    "walk::a_caller_whose_pid_version_changed_since_its_connect_is_refused";

/// The staff: one member, `me`, in its own session.
struct Me;

impl Staff for Me {
    fn reach(&self) -> Result<Reach, Refusal> {
        Ok(Reach {
            directory: Arc::new(Directory {
                names: [(ME.to_owned(), "me".to_owned())].into(),
                roles: Default::default(),
                aliases: Default::default(),
                former: Default::default(),
                staff: [(ME.to_owned(), "developer".to_owned())].into(),
                ..Directory::default()
            }),
        })
    }
}

/// The claude child: records itself under `home` as Claude Code records its session's process, says so, and lives
/// until its standard input closes.
fn recorded(home: OsString) {
    let pid = Pid(i32::try_from(process::id()).expect("a pid"));
    let started = pid.read().expect("the child's own process").start().started;
    let records = Home::at(home).claude_sessions();
    fs::create_dir_all(&records).expect("the records' folder");
    let record = SessionRecord {
        pid: Some(pid.0),
        proc_start: Some(started),
        ..SessionRecord::default()
    };
    let line = serde_json::to_vec(&record).expect("a record");
    fs::write(records.join(format!("{}.json", pid.0)), line).expect("the record");
    println!("{RECORDED}");
    io::stdout().flush().expect("the line out");
    io::stdin()
        .read_to_end(&mut Vec::new())
        .expect("the parent's end");
}

/// A caller is named while its pid holds the version it had at its connect, and refused once the version differs, as
/// a pid that another process took since the connect does. Break: `Walk::asking` with no version check.
#[test]
fn a_caller_whose_pid_version_changed_since_its_connect_is_refused() {
    if let Some(home) = env::var_os(CHILD_HOME) {
        return recorded(home);
    }
    let home = tempfile::tempdir().expect("a home");
    let claude = home.path().join("claude");
    fs::copy(env::current_exe().expect("this test binary"), &claude).expect("a claude");
    let mut child = Command::new(&claude)
        .args(["--exact", TEST, "--nocapture"])
        .env(CHILD_HOME, home.path())
        .env("CLAUDE_CODE_HOST_SESSION_ID", ME)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the claude child");
    let mut out = BufReader::new(child.stdout.take().expect("its output")).lines();
    let said = out
        .by_ref()
        .map_while(Result::ok)
        .any(|line| line == RECORDED);
    assert!(said, "the claude child recorded no session");

    let pid = i32::try_from(child.id()).expect("a pid");
    let version = Process(pid).version().expect("the child's pid version");
    let records = SessionRecords(Home::at(home.path()).claude_sessions());
    let launchers = LauncherRoots {
        folder: home.path().join("launchers"),
        launchd: Arc::new(System::default()),
    };
    let walk = Walk::of(
        Callers {
            records,
            launchers,
            started: Some(StartedPrograms::of(home.path())),
        },
        Arc::new(Me),
    );
    let ask = |pid_version| walk.asking(&Caller { pid, pid_version });
    assert_eq!(
        ask(version).expect("the child's member").name,
        member_name("me")
    );
    let refused = ask(version.wrapping_add(1))
        .expect_err("a caller whose pid another process took");
    assert!(
        refused.reason().contains("ended before"),
        "{}",
        refused.reason()
    );

    drop(child.stdin.take());
    let rest: Vec<String> = out.map_while(Result::ok).collect();
    assert!(child.wait().expect("the child's end").success(), "{rest:?}");
}
