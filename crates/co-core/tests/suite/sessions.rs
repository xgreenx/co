//! The session records' reads: a member's conversations, its presence, its last wake, and the staff list built on
//! them.

use std::{
    fs::{
        self,
        File,
    },
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    Attendance,
    CLAUDE_CHILD,
    Pid,
    Presence,
    Proc,
    SessionRecord,
    SessionRecords,
    Sessions,
    StaffList,
    StaffRow,
    StoreJson,
    Wakes,
};

fn record(host: &str, session: &str, status: &str, updated: i64) -> SessionRecord {
    SessionRecord {
        host_session_id: Some(host.to_owned()),
        session_id: Some(session.to_owned()),
        status: Some(status.to_owned()),
        updated_at: Some(updated),
        ..SessionRecord::default()
    }
}

fn row(session: &str, state: Presence) -> StaffRow {
    StaffRow {
        session: session.to_owned(),
        name: session.trim_start_matches("local_").to_owned(),
        role: "developer".to_owned(),
        hired: "2026-12-01".to_owned(),
        state,
        since: None,
        unread: 0,
        woke: None,
        limits: Vec::new(),
        older_settings: false,
    }
}

/// A member with a live busy record works, one with only idle live records idles, and one whose records all ended
/// is down, or headless when the watcher woke it.
#[test]
fn a_member_works_idles_or_is_down_by_its_live_records() {
    let sessions = Sessions(vec![
        record("local_rev-1", "c-rev", "busy", 1),
        record("local_arch-1", "c-arch", "idle", 1),
        record("local_lead-1", "c-lead", "busy", 1),
        SessionRecord {
            session_id: Some("c-terminal".to_owned()),
            ..SessionRecord::default()
        },
    ]);
    let alive = |r: &SessionRecord| r.session_id.as_deref() != Some("c-lead");
    assert_eq!(
        sessions.presence("local_rev-1", alive, false),
        Presence::Working
    );
    assert_eq!(
        sessions.presence("local_arch-1", alive, false),
        Presence::Idle
    );
    assert_eq!(
        sessions.presence("local_lead-1", alive, false),
        Presence::Down
    );
    assert_eq!(
        sessions.presence("local_lead-1", alive, true),
        Presence::Headless
    );
    assert_eq!(
        sessions.presence("local_arch-1", alive, true),
        Presence::Idle,
        "an app session wins"
    );
    assert_eq!(
        sessions.presence("c-terminal", alive, false),
        Presence::Idle,
        "a session of a terminal has its conversation's id alone"
    );
}

/// A record with the end of its longer former one behind it, as a running claude leaves it for an instant, is read by
/// its pid and among all, so its member is not down. Break: read the file as one value.
#[test]
fn a_record_written_over_a_longer_one_still_counts() {
    let dir = tempfile::tempdir().expect("a folder");
    let written = record("local_dev-1", "c-dev", "idle", 1);
    let whole = serde_json::to_string(&written).expect("a record");
    fs::write(
        dir.path().join("7.json"),
        format!(r#"{whole}ingFor": "a permission"}}"#),
    )
    .expect("a record");
    let records = SessionRecords(dir.path().to_owned());
    assert_eq!(records.record(Pid(7)), Some(written));
    let sessions = records.all().expect("the records");
    assert_eq!(
        sessions.presence("local_dev-1", |_| true, false),
        Presence::Idle
    );
}

/// A member works since the first of its busy sessions began to, and idles since the last of its sessions stopped, by
/// the moment claude records for the status and not by the record's last write. A dead session's moment counts nowhere,
/// and a member with no live session has none.
/// Break: read `updatedAt`; every moment is off.
#[test]
fn a_member_s_state_stands_since_its_sessions_records_say() {
    let since = |host: &str, status: &str, changed: i64| -> SessionRecord {
        let record = format!(
            r#"{{"hostSessionId": "{host}", "status": "{status}", "statusUpdatedAt": {changed}, "updatedAt": 99000}}"#
        );
        serde_json::from_str(&record).expect("a record")
    };
    let sessions = Sessions(vec![
        since("local_dev-1", "idle", 1_000),
        since("local_dev-1", "busy", 7_000),
        since("local_dev-1", "busy", 5_000),
        since("local_rev-1", "idle", 3_000),
        since("local_rev-1", "idle", 4_999),
        record("local_arch-1", "c-arch", "idle", 1),
        since("local_lead-1", "busy", 2_000),
    ]);
    let alive = |r: &SessionRecord| r.host_session_id.as_deref() != Some("local_lead-1");
    let attendance = |member: &str| sessions.attendance(member, alive, false);
    let at = |state: Presence, since: &str| Attendance {
        state,
        since: Some(since.parse().expect("a moment")),
    };

    assert_eq!(
        attendance("local_dev-1"),
        at(Presence::Working, "1970-01-01T00:00:05+00:00")
    );
    assert_eq!(
        attendance("local_rev-1"),
        at(Presence::Idle, "1970-01-01T00:00:04+00:00")
    );
    let untimed = |state: Presence| Attendance { state, since: None };
    assert_eq!(attendance("local_arch-1"), untimed(Presence::Idle));
    assert_eq!(attendance("local_lead-1"), untimed(Presence::Down));
}

/// A session at a question in its window is stuck since the question came, whatever its other sessions wait for, but
/// not while another of them runs a turn. Break: read every status but `busy` as idle.
#[test]
fn a_session_at_a_question_in_its_window_is_stuck_since_it_came() {
    let at_question = r#"{"hostSessionId": "local_dev-1", "status": "waiting", "waitingFor": "permission prompt",
        "statusUpdatedAt": 3000}"#;
    let mut sessions = Sessions(vec![
        serde_json::from_str(at_question).expect("a record"),
        record("local_dev-1", "c-2", "idle", 9),
    ]);
    let attendance =
        |sessions: &Sessions| sessions.attendance("local_dev-1", |_| true, false);
    assert_eq!(
        attendance(&sessions),
        Attendance {
            state: Presence::Stuck,
            since: Some("1970-01-01T00:00:03+00:00".parse().expect("a moment")),
        }
    );
    sessions.0.push(record("local_dev-1", "c-3", "busy", 10));
    assert_eq!(attendance(&sessions).state, Presence::Working);
}

/// A record whose status changed at a moment co can't read still says its status, with no moment.
/// Break: drop `deserialize_with` on `status_updated_at`; the record does not parse.
#[test]
fn a_moment_of_another_shape_hides_no_session() {
    for changed in [r#""soon""#, "1000.5", "null", "{}"] {
        let record = format!(
            r#"{{"hostSessionId": "local_dev-1", "status": "busy", "statusUpdatedAt": {changed}}}"#
        );
        let sessions = Sessions(vec![serde_json::from_str(&record).expect(changed)]);
        assert_eq!(
            sessions.attendance("local_dev-1", |_| true, false),
            Attendance {
                state: Presence::Working,
                since: None
            },
            "{changed}"
        );
    }
}

/// The conversation a wake continues is the resumed one, else the newest record's, else the one the member joined
/// with; a record of the resumed conversation is the member's whoever started it.
#[test]
fn a_wake_continues_the_resumed_then_the_newest_then_the_joined_conversation() {
    let sessions = Sessions(vec![
        record("local_dev-1", "c-new", "idle", 20),
        record("local_dev-1", "c-old", "idle", 10),
        record("local_other", "c-resumed", "idle", 5),
    ]);
    let (mine, claude) = sessions.of("local_dev-1", None, Some("c-joined"));
    let ids: Vec<_> = mine.iter().map(|r| r.session_id.as_deref()).collect();
    assert_eq!(
        (ids, claude.as_deref()),
        (vec![Some("c-old"), Some("c-new")], Some("c-new"))
    );
    let (mine, claude) = sessions.of("local_dev-1", Some("c-resumed"), Some("c-joined"));
    assert_eq!((mine.len(), claude.as_deref()), (3, Some("c-resumed")));
    assert_eq!(
        sessions.of("local_dev-1", Some(""), None).1.as_deref(),
        Some("c-new"),
        "an empty resume is none"
    );
    assert_eq!(
        sessions
            .of("local_dev-2", None, Some("c-joined"))
            .1
            .as_deref(),
        Some("c-joined")
    );
}

/// A record names a live process only with that process's start time.
#[test]
fn a_record_is_alive_only_with_its_process_s_start_time() {
    let pid = Pid(i32::try_from(std::process::id()).expect("a pid"));
    let started = pid.read().expect("this process").start().started;
    let mut own = SessionRecord {
        pid: Some(pid.0),
        proc_start: Some(started.clone()),
        ..SessionRecord::default()
    };
    assert!(own.alive());
    own.proc_start = Some(format!("{started} "));
    assert!(!own.alive(), "a reused pid is another process");
    assert!(!SessionRecord::default().alive());
}

/// A record as claude writes it names its process, when that started, and the conversation it runs, then those its former
/// names were given in; a `/clear` alone leaves no trace of the conversation before it. One whose former names have
/// another shape still names the one it runs.
#[test]
fn a_record_names_the_conversation_it_runs_then_those_of_its_former_names() {
    let cleared: SessionRecord =
        serde_json::from_str(
            r#"{"pid": 7, "procStart": "Thu Dec 17 20:31:07 2026", "sessionId": "c-new", "name": "dev-1", "nameSource": "user"}"#,
        )
        .expect("a record");
    assert_eq!(cleared.pid, Some(7));
    assert_eq!(
        cleared.proc_start.as_deref(),
        Some("Thu Dec 17 20:31:07 2026")
    );
    assert_eq!(cleared.conversations().collect::<Vec<_>>(), ["c-new"]);
    let with_former = |names: &str| -> SessionRecord {
        serde_json::from_str(&format!(
            r#"{{"pid": 7, "sessionId": "c-new", "formerNames": {names}}}"#
        ))
        .expect("a record")
    };
    let renamed = with_former(
        r#"[{"name": "dev-1", "until": 1797044405000, "sessionId": "c-old"}, {"name": "dev-1", "sessionId": ""}]"#,
    );
    assert_eq!(
        renamed.conversations().collect::<Vec<_>>(),
        ["c-new", "c-old"]
    );
    for other in ["null", "{}", r#"["c-old"]"#] {
        let read = with_former(other);
        assert_eq!(
            read.conversations().collect::<Vec<_>>(),
            ["c-new"],
            "{other}"
        );
    }
}

/// A member's conversations are those its own processes run and ran, never another member's; a list of former ones in
/// another shape hides none of the others. Break: read the conversation each record runs alone.
#[test]
fn a_member_s_conversations_are_every_one_its_processes_ran() {
    let dir = tempfile::tempdir().expect("a folder");
    let records = SessionRecords(dir.path().to_owned());
    for (pid, record) in [
        (
            1,
            r#"{"hostSessionId": "local_dev-1", "sessionId": "c-now", "formerNames": [{"sessionId": "c-first"}, {"sessionId": "c-now"}]}"#,
        ),
        (
            2,
            r#"{"hostSessionId": "local_dev-1", "sessionId": "c-other", "formerNames": {"sessionId": "c-hidden"}}"#,
        ),
        (
            3,
            r#"{"hostSessionId": "local_dev-2", "sessionId": "c-theirs", "formerNames": [{"sessionId": "c-theirs-first"}]}"#,
        ),
        (4, r#"{"sessionId": "headless", "formerNames": null}"#),
    ] {
        fs::write(dir.path().join(format!("{pid}.json")), record).expect("a record");
    }

    let of =
        |member| Vec::from_iter(records.conversations_of(member).expect("the records"));

    assert_eq!(of("local_dev-1"), ["c-first", "c-now", "c-other"]);
    assert_eq!(of("headless"), ["headless"]);
    assert_eq!(of("local_dev-3"), Vec::<String>::new());
}

/// A folder of records that is gone holds none, and one that does not list is an error naming it. Break: answer no
/// record for both, and every session counts as ended.
#[test]
fn records_that_do_not_list_are_an_error_and_a_folder_that_is_gone_holds_none() {
    let dir = tempfile::tempdir().expect("a folder");
    let records = SessionRecords(dir.path().join("sessions"));
    assert_eq!(records.all().expect("no folder"), Sessions::default());
    fs::write(&records.0, "").expect("a file in the folder's place");
    let error = records.all().expect_err("no folder to list").to_string();
    let told = format!(
        "the session records in {} do not read: ",
        records.0.display()
    );
    assert!(error.starts_with(&told), "{error}");
}

/// A wake's result file gives when it ended; a failed wake answered nothing and reads as none, as one whose
/// result does not parse does, and an empty result is a wake still running. Break: take a result that does not parse
/// for a wake that answered.
#[test]
fn the_last_wake_ended_at_its_result_s_time_unless_it_failed() {
    let dir = tempfile::tempdir().expect("a folder");
    let ended = SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_044_405);
    fs::write(
        dir.path().join("local_rev-1.json"),
        r#"{"session_id": "c-rev"}"#,
    )
    .expect("written");
    File::options()
        .write(true)
        .open(dir.path().join("local_rev-1.json"))
        .and_then(|f| f.set_modified(ended))
        .expect("its time");
    fs::write(
        dir.path().join("local_lead-1.json"),
        r#"{"is_error": true, "result": "usage limit"}"#,
    )
    .expect("written");
    fs::write(dir.path().join("local_dev-1.json"), "").expect("written");
    fs::write(dir.path().join("local_dev-2.json"), r#"{"is_error": tr"#)
        .expect("written");
    let wakes = Wakes(dir.path().to_owned());
    assert_eq!(
        wakes
            .woken_at("local_rev-1")
            .map(|at| at.to_string())
            .as_deref(),
        Some("2026-12-12T03:00:05+00:00")
    );
    assert_eq!(wakes.woken_at("local_lead-1"), None);
    assert!(wakes.woken_at("local_dev-1").is_some());
    assert_eq!(wakes.woken_at("local_dev-2"), None);
    assert_eq!(wakes.woken_at("local_never"), None);
}

/// `co staff list --json` prints one line: the rows and what follows them, a letter past ASCII as itself.
#[test]
fn the_list_prints_as_one_line_of_json() {
    let mut down = row("local_b", Presence::Down);
    down.name = "ü-1".to_owned();
    down.hired = "2026-12-02".to_owned();
    let mut idle = row("local_a", Presence::Idle);
    idle.name = "dev-1".to_owned();
    idle.unread = 2;
    idle.woke = Some("2026-12-12T03:00:05+00:00".to_owned());
    let list = StaffList {
        v: 1,
        staff: vec![idle, down],
    };
    assert_eq!(
        StoreJson { ascii: false }.write(&list).expect("it writes"),
        concat!(
            r#"{"v": 1, "staff": [{"session": "local_a", "name": "dev-1", "role": "developer", "hired": "2026-12-01", "#,
            r#""state": "idle", "unread": 2, "woke": "2026-12-12T03:00:05+00:00"}, {"session": "#,
            r#""local_b", "name": "ü-1", "role": "developer", "hired": "2026-12-02", "state": "down", "#,
            r#""unread": 0, "woke": null}]}"#
        )
    );
}

/// A claude's record as Claude Code writes it.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Written<'a> {
    pid: i32,
    proc_start: String,
    session_id: &'a str,
}

/// A claude process with `argv` and its record naming `recorded`, in a folder of records.
fn claude(
    argv: &[&str],
    recorded: &str,
) -> (tempfile::TempDir, SessionRecords, Vec<Proc>) {
    let dir = tempfile::tempdir().expect("a folder");
    let proc = Proc {
        pid: Pid(4242),
        ppid: Pid(1),
        exe: "/Users/x/.local/share/claude/versions/2.1.0".to_owned(),
        argv: argv.iter().map(|a| (*a).to_owned()).collect(),
        env: None,
        since: 0,
    };
    let written = Written {
        pid: 4242,
        proc_start: proc.start().started,
        session_id: recorded,
    };
    let body = serde_json::to_vec(&written).expect("it serializes");
    fs::write(dir.path().join("4242.json"), body).expect("the record is written");
    let records = SessionRecords(dir.path().to_owned());
    (dir, records, vec![proc])
}

/// A claude that another one's shell left behind has no claude above it: its own environment tells. Breaks: count every
/// process of the chain, and a claude's own shell makes it a nested one; judge by the chain alone, and the one left
/// behind is none.
#[test]
fn a_claude_inside_another_one_is_nested() {
    let (_dir, _records, own) = claude(&["claude"], "X");
    let shell = Proc {
        exe: "/bin/zsh".to_owned(),
        ..own[0].clone()
    };
    let chain =
        |inner: &[&Proc]| inner.iter().map(|proc| (*proc).clone()).collect::<Vec<_>>();
    let started = |env: Option<&[&str]>| Proc {
        env: env.map(|names| {
            names
                .iter()
                .map(|name| ((*name).to_owned(), "1".to_owned()))
                .collect()
        }),
        ..own[0].clone()
    };
    let (member, left, unread) = (
        started(Some(&["PATH"])),
        started(Some(&[CLAUDE_CHILD])),
        started(None),
    );
    assert_eq!(Proc::nested(&chain(&[&shell, &member])), Some(false));
    assert_eq!(
        Proc::nested(&chain(&[&shell, &member, &shell, &member])),
        Some(true)
    );
    assert_eq!(Proc::nested(&chain(&[&shell, &left])), Some(true));
    assert_eq!(Proc::nested(&chain(&[&shell, &unread])), None);
    assert_eq!(Proc::nested(&[]), Some(false));
}

/// A session the desktop app resumed runs with `--resume` alone: its conversation is the one that flag names, which the
/// app's own id says nothing of.
#[test]
fn a_resumed_session_names_its_conversation() {
    let (dir, records, mut chain) = claude(&["claude", "--resume", "X"], "X");
    let host = (
        "CLAUDE_CODE_HOST_SESSION_ID".to_owned(),
        "local_s".to_owned(),
    );
    chain[0].env = Some([host].into());
    assert_eq!(
        records.claude_session(&chain),
        Some(("local_s".to_owned(), None))
    );
    assert_eq!(records.conversation(&chain, None), Some("X".to_owned()));
    drop(dir);
}

/// An empty `--session-id` falls back to the record, and an empty `--resume` to `--session-id`. Break: drop the empty
/// filters before `or`, and the first reads none and the second the record's id.
#[test]
fn an_empty_flag_falls_through_to_the_next_id() {
    let (dir, records, chain) = claude(&["claude", "--session-id", ""], "Y");
    assert_eq!(
        records.claude_session(&chain),
        Some(("Y".to_owned(), Some("Y".to_owned())))
    );
    drop(dir);
    let (dir, records, chain) =
        claude(&["claude", "--resume", "", "--session-id", "X"], "Y");
    assert_eq!(
        records.conversation(&chain, None),
        None,
        "X and the record's Y are two conversations"
    );
    drop(dir);
}
