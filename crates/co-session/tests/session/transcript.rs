use co_session::session::SessionId;
use co_session::transcript::Transcript;

use crate::fixture::{Line, Transcripts};

#[test]
fn a_session_is_found_in_any_project_folder_and_a_missing_root_holds_none() {
    let written = Transcripts::new();
    let id: SessionId = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2".parse().unwrap();
    assert!(Transcript::of_session(written.projects(), &id).unwrap().is_none());
    written.session("other-project", &id, &[Line::answer("a-1")]);
    let found = Transcript::of_session(written.projects(), &id).unwrap().unwrap();
    assert_eq!(
        found.path(),
        written.projects().join("other-project").join(id.file_name())
    );
    assert!(
        Transcript::of_session(&written.projects().join("absent"), &id)
            .unwrap()
            .is_none()
    );
}

/// Breaks: leave out the tokens of the cache, read the first call, or read a subagent's.
#[test]
fn a_conversation_holds_what_its_last_call_read() {
    let written = Transcripts::new();
    let id: SessionId = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc3".parse().unwrap();
    written.session("project", &id, &[Line::answer("a-1")]);
    let context = || {
        Transcript::of_session(written.projects(), &id)
            .unwrap()
            .unwrap()
            .context()
    };
    assert_eq!(context().unwrap(), None, "no call says what it read");
    let calls = [
        Line::read("a-1", [1, 2, 3], false),
        Line::read("a-2", [10, 200, 3000], false),
        Line::read("a-3", [7, 7, 7], true),
        Line::answer("a-4"),
    ];
    written.session("project", &id, &calls);
    assert_eq!(context().unwrap(), Some(3210));
}
