use std::fs;

use co_core::{
    At,
    CompanySession,
    Home,
};
use co_messages::envelope::MessageId;
use co_session::session::SessionId;
use co_watch::{
    ring::{
        RingState,
        Rung,
        Step,
        Waking,
    },
    state::{
        StateError,
        StateFile,
    },
};

pub(crate) fn conversation(id: &str) -> SessionId {
    id.parse().unwrap()
}

pub(crate) fn member(session: &str) -> CompanySession {
    session.parse().unwrap()
}

fn ids(ids: &[&str]) -> Vec<MessageId> {
    ids.iter().map(|id| id.parse().unwrap()).collect()
}

/// [`ringing`]'s wake once its claude started, as the ringer saves it.
const LAUNCHED: &str = r#"{"unread":["M-200002"],"claude":"0d6b2f1e-9c4a-4e1b-8f3a-2b7c9d1e5a60","cwd":"/work/peer","held":false,"pid":4242,"procStart":"Thu Dec 17 20:31:07 2026","at":"2026-12-17T20:31:07+00:00","stopped":false}"#;

/// That wake as claimed, before its claude started.
const CLAIMED: &str = r#"{"unread":["M-200002"],"claude":"0d6b2f1e-9c4a-4e1b-8f3a-2b7c9d1e5a60","cwd":"/work/peer","held":false,"stopped":false}"#;

/// A ringer mid-wake: the member it woke for two messages, the wake with its process, and the messages a launcher
/// was last rung for.
fn ringing() -> RingState {
    let mut state = RingState::default();
    state
        .woken
        .insert(member("local_peer"), ids(&["M-200001", "M-200002"]));
    state.wakes.insert(
        member("local_peer"),
        Waking {
            unread: ids(&["M-200002"]),
            claude: conversation("0d6b2f1e-9c4a-4e1b-8f3a-2b7c9d1e5a60"),
            empty: false,
            cwd: "/work/peer".into(),
            held: false,
            held_at: None,
            pid: Some(4242),
            proc_start: Some("Thu Dec 17 20:31:07 2026".into()),
            at: Some("2026-12-17T20:31:07+00:00".parse::<At>().unwrap()),
            stopped: false,
        },
    );
    state.rung.insert(
        member("local_kimi"),
        Rung {
            ids: ids(&["M-200003"]),
            at: Some("2026-12-17T20:10:00+00:00".parse::<At>().unwrap()),
            step: Step::Again,
            missed: true,
            told: ids(&["M-200002"]),
        },
    );
    state
}

/// `test_a_wake_cut_by_a_restart_wakes_its_member_again_at_once`, its saved half: what one ringer saved, the next
/// reads back whole.
#[test]
fn a_ringer_reads_back_the_wakes_and_rings_it_saved() {
    let home = tempfile::tempdir().unwrap();
    let home = Home::at(home.path());
    fs::create_dir_all(home.watcher()).unwrap();
    let path = RingState::file(&home);
    let mut file: StateFile<RingState> = StateFile::open(path.clone()).unwrap();
    assert!(file.save(&ringing()).unwrap());
    let again: StateFile<RingState> = StateFile::open(path).unwrap();
    assert_eq!(again.state(), &ringing());
}

/// The wake's process is spelled as Python's watcher spells it, `pid` and `procStart`, and a wake that has not
/// launched yet writes neither.
#[test]
fn a_wake_s_process_is_saved_as_python_spells_it_and_a_claimed_one_saves_none() {
    let launched = &ringing().wakes[&member("local_peer")];
    assert_eq!(serde_json::to_string(launched).unwrap(), LAUNCHED);
    let claimed = Waking {
        pid: None,
        proc_start: None,
        at: None,
        ..launched.clone()
    };
    assert_eq!(serde_json::to_string(&claimed).unwrap(), CLAIMED);
}

/// A ringer that never ran holds nothing: no wake, no ring.
#[test]
fn a_ringer_that_never_ran_holds_nothing() {
    let home = tempfile::tempdir().unwrap();
    let file: StateFile<RingState> =
        StateFile::open(home.path().join("ring.json")).unwrap();
    assert_eq!(file.state(), &RingState::default());
}

/// A `ring.json` of another shape is refused by its path, and the ringer starts no wake over it.
#[test]
fn a_ring_state_of_another_shape_is_refused_by_its_path() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("ring.json");
    fs::write(
        &path,
        r#"{"wakes": {"local_peer": {"unread": "M-200001"}}}"#,
    )
    .unwrap();
    let refused = StateFile::<RingState>::open(path.clone()).unwrap_err();
    assert!(
        matches!(&refused, StateError::Shape { path: refused_path, .. } if *refused_path == path)
    );
}

/// The last conversations a ringer saved before an update read as saved, or a member that is down would lose its own.
#[test]
fn a_saved_ring_state_keeps_each_member_s_last_conversation() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("ring.json");
    let last = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2";
    fs::write(
        &path,
        format!(r#"{{"resumed": {{"local_peer": "{last}"}}}}"#),
    )
    .unwrap();
    let file: StateFile<RingState> = StateFile::open(path).unwrap();
    assert_eq!(
        file.state().resumed[&member("local_peer")],
        conversation(last)
    );
}

/// A ring state saved before any launcher was rung, or any wake ran, reads with none of them.
#[test]
fn a_ring_state_missing_a_record_reads_with_none_of_it() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("ring.json");
    fs::write(&path, r#"{"woken": {"local_peer": ["M-200001"]}}"#).unwrap();
    let file: StateFile<RingState> = StateFile::open(path).unwrap();
    let mut woken = RingState::default();
    woken.woken.insert(member("local_peer"), ids(&["M-200001"]));
    assert_eq!(file.state(), &woken);
}

/// A key that is no company session is refused with the file, so no wake's result file is named after it.
#[test]
fn a_ring_state_keyed_by_no_session_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("ring.json");
    fs::write(&path, r#"{"woken": {"../../etc/x": ["M-200001"]}}"#).unwrap();
    let refused = StateFile::<RingState>::open(path.clone()).unwrap_err();
    assert!(
        matches!(&refused, StateError::Shape { path: refused_path, .. } if *refused_path == path)
    );
}
