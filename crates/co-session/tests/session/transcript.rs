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
