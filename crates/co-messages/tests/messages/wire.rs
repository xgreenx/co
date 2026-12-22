//! What a wait carries and how a request and a refusal read on the daemon's socket.

use co_core::MemberName;
use co_core::daemon::{Reply, Request, Route};
use co_messages::envelope::{Arrived, Kind, MessageId, Outgoing, ReadRoute};
use co_messages::messages::record::MeetingId;
use serde_json::{Value, json};

#[test]
fn what_a_wait_receives_has_no_body() {
    let arrived = Arrived {
        ids: vec![id("M-0001")],
        senders: vec![MemberName("lead-2".into())],
        unread: 1,
    };
    let written = serde_json::to_value(&arrived).unwrap_or_else(|e| panic!("{e}"));
    let fields: Vec<&String> = written.as_object().map(|o| o.keys().collect()).unwrap_or_default();
    assert_eq!(fields, ["ids", "senders", "unread"]);
}

#[test]
fn a_request_names_its_route_and_no_sender() {
    let request = Request {
        route: "msg.read".into(),
        ask: vec![id("M-0001")],
    };
    let written = serde_json::to_value(&request).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(written, json!({"route": "msg.read", "ask": ["M-0001"]}));
    let refused: Reply<Value> =
        serde_json::from_value(json!({"refused": "no such route"})).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(refused, Reply::Refused("no such route".into()));
}

#[test]
fn a_send_names_what_it_asks_of_its_recipients() {
    let offer = Outgoing {
        address: "dev-3".into(),
        text: "T-0071 M2b is free".into(),
        kind: Kind::Offer,
        no_deadline: false,
        merge: None,
    };
    let written = serde_json::to_value(&offer).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        written,
        json!({"address": "dev-3", "text": "T-0071 M2b is free", "kind": "offer", "no_deadline": false})
    );
    for (kind, text) in [
        (Kind::Ask, "ask"),
        (Kind::Notice, "notice"),
        (Kind::Prompt, "prompt"),
        (Kind::Offer, "offer"),
    ] {
        assert_eq!(
            serde_json::to_value(kind).unwrap_or_else(|e| panic!("{e}")),
            json!(text)
        );
    }
}

fn id(text: &str) -> MessageId {
    text.parse().unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn message_ids_order_by_number_across_a_new_digit() {
    let mut ids = ["M-100000", "M-74312", "M-99999", "M-0007"].map(id);
    ids.sort();
    assert_eq!(ids.map(|i| i.to_string()), ["M-0007", "M-74312", "M-99999", "M-100000"]);
    assert_eq!(ids.iter().max(), Some(&id("M-100000")));
}

#[test]
fn a_message_id_has_one_spelling_on_the_wire() {
    for text in ["M-7", "M-+0007", "M-00007", "M-", "m-0007", "G-0007", "M-0007 "] {
        assert!(text.parse::<MessageId>().is_err(), "{text:?} parsed");
    }
    assert_eq!(
        serde_json::to_string(&id("M-74312")).unwrap_or_else(|e| panic!("{e}")),
        "\"M-74312\""
    );
    assert_eq!(
        serde_json::from_str::<MessageId>("\"M-0007\"").unwrap_or_else(|e| panic!("{e}")),
        id("M-0007")
    );
    assert!(serde_json::from_str::<MessageId>("\"M-7\"").is_err());
}

#[test]
fn a_meeting_id_reads_back_as_written() {
    let meeting: MeetingId = "G-0013".parse().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(meeting.to_string(), "G-0013");
}

#[test]
fn a_read_answers_the_ids_it_marked() {
    let reply: Reply<<ReadRoute as Route>::Answer> =
        serde_json::from_str(r#"{"answer": ["M-0001", "M-0003"]}"#).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reply, Reply::Answer(vec![id("M-0001"), id("M-0003")]));
}
