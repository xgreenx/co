//! What `msg.due` answers the ringer.

use co_core::daemon::{
    Reply,
    Route,
};
use co_fixtures::member_name;
use co_messages::envelope::{
    Due,
    DueAsk,
    DueRoute,
    DueSet,
    Prompting,
    Seq,
};
use jiff::Timestamp;

use crate::messages::id;

#[test]
fn a_due_ring_names_each_member_its_session_and_its_prompting_ids_alone() {
    let reply: Reply<<DueRoute as Route>::Answer> = serde_json::from_str(
        r#"{"answer": {"seq": 7, "due": [{"name": "dev-2", "session": "local_dev-2", "ids": [{"id": "M-200001", "summons": true}, {"id": "M-200004", "summons": false}]}]}}"#,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let due = Due {
        name: member_name("dev-2"),
        session: "local_dev-2".parse().unwrap_or_else(|e| panic!("{e}")),
        ids: vec![
            Prompting {
                id: id("M-200001"),
                summons: true,
            },
            Prompting {
                id: id("M-200004"),
                summons: false,
            },
        ],
    };
    let set = DueSet {
        seq: Seq(7),
        served: 0,
        due: vec![due],
        overdue: Vec::new(),
        opens: None,
    };
    assert_eq!(reply, Reply::Answer(set));
}

#[test]
fn a_due_ask_carries_the_append_it_saw_and_its_time() {
    let ask: <DueRoute as Route>::Ask =
        serde_json::from_str(r#"{"after": 41, "until": "2025-12-17T23:25:00Z"}"#)
            .unwrap_or_else(|e| panic!("{e}"));
    let typed = DueAsk {
        after: Seq(41),
        served: 0,
        until: Timestamp::constant(1_766_013_900, 0),
    };
    assert_eq!(ask, typed);
    let again: DueAsk = serde_json::from_str(
        &serde_json::to_string(&typed).unwrap_or_else(|e| panic!("{e}")),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(again, typed, "written as read");
}
