//! A task id and a company session parse only in the store's spelling, from text and from a socket line.

use co_core::{CompanySession, TaskId};

#[test]
fn a_task_id_is_t_and_four_digits_or_more() {
    assert_eq!(
        "T-0071".parse::<TaskId>().map(|id| id.to_string()),
        Ok("T-0071".to_owned())
    );
    for text in ["t-0071", "../T-1", "T-007", "T-0071/x", ""] {
        assert!(text.parse::<TaskId>().is_err(), "{text:?} parsed");
        let line = serde_json::to_string(text).expect("a line");
        assert!(serde_json::from_str::<TaskId>(&line).is_err(), "{line} deserialized");
    }
}

#[test]
fn a_company_session_is_local_or_a_uuid() {
    for text in [
        "local_22222222-3333-4444-8555-666666666666",
        "22222222-3333-4444-8555-666666666666",
    ] {
        assert!(text.parse::<CompanySession>().is_ok(), "{text:?} refused");
    }
    for text in ["LOCAL_x", "local_../x", "local_", ""] {
        let line = serde_json::to_string(text).expect("a line");
        assert!(
            serde_json::from_str::<CompanySession>(&line).is_err(),
            "{line} deserialized"
        );
    }
}
