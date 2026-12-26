//! A task id, a member's name and a company session parse only in the store's spelling, from text and from a socket line.

use co_core::{
    CompanySession,
    DecisionId,
    MemberName,
    TaskId,
};

#[test]
fn a_task_id_is_t_and_four_digits_or_more() {
    assert_eq!(
        "T-0071".parse::<TaskId>().map(|id| id.to_string()),
        Ok("T-0071".to_owned())
    );
    for text in ["t-0071", "../T-1", "T-007", "T-0071/x", ""] {
        assert!(text.parse::<TaskId>().is_err(), "{text:?} parsed");
        let line = serde_json::to_string(text).expect("a line");
        assert!(
            serde_json::from_str::<TaskId>(&line).is_err(),
            "{line} deserialized"
        );
    }
}

/// Break: cut the text at a dash too; no id is found in any.
#[test]
fn a_decision_is_named_by_a_whole_word_in_its_written_form() {
    let named = |text: &str| -> Vec<String> {
        DecisionId::named_in(text)
            .map(|id| id.to_string())
            .collect()
    };
    assert_eq!(named("(P-0007, then `P-12345`.)"), ["P-0007", "P-12345"]);
    for text in ["P-7", "P-", "XP-0007", "P-0007-b", "P-0007x", "T-0007", ""] {
        assert_eq!(named(text), [""; 0], "{text:?}");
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

/// A name builds a folder and a launchd job. Break: let a name begin with a dot, and `..` is one.
#[test]
fn a_member_s_name_is_one_part_of_a_path() {
    let session: CompanySession = "local_ab-1".parse().expect("a session");
    for text in ["dev-1", "manager", "R2_d2.x", session.as_str()] {
        assert_eq!(
            text.parse::<MemberName>().map(|name| name.to_string()),
            Ok(text.to_owned())
        );
    }
    for text in [
        "", "..", ".hidden", "../dev-1", "a/b", "-rf", "a b", "a\nb", "ü-1",
    ] {
        assert!(text.parse::<MemberName>().is_err(), "{text:?} parsed");
        let line = serde_json::to_string(text).expect("a line");
        assert!(
            serde_json::from_str::<MemberName>(&line).is_err(),
            "{line} deserialized"
        );
    }
}
