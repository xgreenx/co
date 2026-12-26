//! What the session hook's routes carry on the wire: its inbox ask, and whom the daemon takes it for.

use co_fixtures::member_name;
use co_messages::envelope::{
    Asking,
    InboxAsk,
};

#[test]
fn an_inbox_ask_reads_its_fields_and_each_left_out_reads_as_the_default() {
    let after: InboxAsk = serde_json::from_str(r#"{"after": "M-200004"}"#)
        .unwrap_or_else(|e| panic!("{e}"));
    let want = InboxAsk {
        all: false,
        after: Some("M-200004".parse().unwrap_or_else(|e| panic!("{e}"))),
    };
    assert_eq!(after, want);
    let plain: InboxAsk = serde_json::from_str("{}").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(plain, InboxAsk::default());
}

#[test]
fn whoami_answers_the_member_s_name_roster_id_and_calling_session() {
    let asking: Asking = serde_json::from_str(
        r#"{"name": "dev-2", "member": "local_dev-2", "session": "local_joined"}"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let want = Asking {
        name: member_name("dev-2"),
        member: "local_dev-2".parse().unwrap_or_else(|e| panic!("{e}")),
        session: "local_joined".parse().unwrap_or_else(|e| panic!("{e}")),
    };
    assert_eq!(asking, want);
}
