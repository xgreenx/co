//! How a received message reads on the wire: its meeting and its recipients' names.

use co_core::CompanySession;
use co_fixtures::member_name;
use co_messages::envelope::{Envelope, Kind, Message, MessageId, Received, Sender};
use co_messages::messages::record::MeetingId;

#[test]
fn a_received_message_carries_its_meeting_and_its_recipients_names() {
    let session = |text: &str| -> CompanySession { text.parse().unwrap_or_else(|e| panic!("{e}")) };
    let meeting: MeetingId = "G-0012".parse().unwrap_or_else(|e| panic!("{e}"));
    let received = Received {
        at: "2026-12-17T16:00:00+00:00".parse().unwrap_or_else(|e| panic!("{e}")),
        message: Message {
            envelope: Envelope {
                id: id("M-0001"),
                sender: Sender::Member(session("local_lead")),
                name: member_name("lead-2"),
                to: vec![session("local_dev"), session("local_gone")],
                address: "developer".into(),
                kind: Kind::Ask,
                no_deadline: false,
                re: None,
                answer: false,
                meeting: Some(meeting),
            },
            text: "the agenda".into(),
        },
        labels: vec!["dev-2".into(), "local_gone".into()],
    };
    let line = serde_json::to_string(&received).unwrap_or_else(|e| panic!("{e}"));
    assert!(line.contains(r#""meeting":"G-0012""#), "{line}");
    let read: Received = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read, received);
}

fn id(text: &str) -> MessageId {
    text.parse().unwrap_or_else(|e| panic!("{e}"))
}
