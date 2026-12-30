//! What a wait carries and how a request and a refusal read on the daemon's socket.

use co_core::{
    At,
    daemon::{
        Reply,
        Request,
        Route,
    },
};
use co_fixtures::member_name;
use co_messages::{
    envelope::{
        AnsweredBy,
        Arrived,
        Kind,
        MessageId,
        Outgoing,
        ReadRoute,
    },
    messages::record::{
        MeetingId,
        Wake,
    },
    queue::{
        Item,
        OpenRoute,
    },
};

use crate::messages::id;

#[test]
fn what_a_wait_receives_has_no_body() {
    let arrived = Arrived {
        ids: vec![id("M-0001")],
        senders: vec![member_name("lead-2")],
        unread: 1,
    };
    let written = serde_json::to_string(&arrived).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        written,
        r#"{"ids":["M-0001"],"senders":["lead-2"],"unread":1}"#
    );
}

#[test]
fn a_request_names_its_route_and_no_sender() {
    let request = Request {
        route: "msg.read".into(),
        ask: vec![id("M-0001")],
    };
    let written = serde_json::to_string(&request).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(written, r#"{"route":"msg.read","ask":["M-0001"]}"#);
    let refused: Reply<String> = serde_json::from_str(r#"{"refused": "no such route"}"#)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(refused, Reply::Refused("no such route".into()));
}

/// An older daemon answers a newer `co` while an update moves the services: its unread message holds a step, as it did
/// there. Break: take `#[serde(default)]` off `quiet`, and the queue does not read.
#[test]
fn an_unread_message_without_quiet_reads_and_holds_a_step() {
    let at = "2026-12-23T05:00:00+00:00";
    let answered = format!(
        r#"[{{"kind":"unread","id":"M-0001","from":"lead-2","at":"{at}","wake":"now","landed":null}}]"#
    );
    let open: <OpenRoute as Route>::Answer =
        serde_json::from_str(&answered).unwrap_or_else(|e| panic!("{e}"));
    let unread = Item::Unread {
        id: id("M-0001"),
        from: member_name("lead-2"),
        at: at.parse::<At>().unwrap_or_else(|e| panic!("{e}")),
        wake: Wake::Now,
        quiet: false,
        landed: None,
    };
    assert_eq!(open, [unread]);
    assert!(open.iter().all(Item::holds_a_step));
}

#[test]
fn a_send_names_what_it_asks_of_its_recipients() {
    let offer = Outgoing {
        address: "dev-3".into(),
        text: "T-0071 M2b is free".into(),
        kind: Kind::Offer,
        no_deadline: false,
        about: None,
        by_hand: false,
    };
    let written = serde_json::to_string(&offer).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        written,
        r#"{"address":"dev-3","text":"T-0071 M2b is free","kind":"offer","no_deadline":false}"#
    );
    for (kind, text) in [
        (Kind::Ask(AnsweredBy::Words), r#"{"ask":"words"}"#),
        (Kind::Notice, r#""notice""#),
        (Kind::Prompt, r#""prompt""#),
        (Kind::Offer, r#""offer""#),
    ] {
        assert_eq!(
            serde_json::to_string(&kind).unwrap_or_else(|e| panic!("{e}")),
            text
        );
    }
}

/// A `co` of an earlier build says `"ask"` alone or leaves the kind out: the daemon reads neither as a message.
///
/// Break: give `kind` a default, or let a bare `"ask"` read as one for words.
#[test]
fn a_new_message_that_does_not_say_what_answers_it_is_no_message() {
    let sent = |kind: &str| {
        serde_json::from_str::<Outgoing>(&format!(
            r#"{{"address":"dev-3","text":"Which one?"{kind},"no_deadline":false}}"#
        ))
    };
    assert!(sent(r#","kind":{"ask":"words"}"#).is_ok());
    for kind in ["", r#","kind":"ask""#, r#","kind":{"ask":null}"#] {
        assert!(sent(kind).is_err(), "{kind}");
    }
}

/// A message is kept with its `Sort`; its [`Kind`] goes over the socket alone. The two kinds that the version before
/// sent for an ask do not say what answers it, so a daemon refuses them.
///
/// Break: read one of them as an ask for words.
#[test]
fn an_ask_of_the_version_before_says_no_answer_and_is_refused() {
    let before = include_str!("../stored/co_messages.envelope.Kind.jsonl");
    for kind in before.lines() {
        assert!(serde_json::from_str::<Kind>(kind).is_err(), "{kind}");
    }
}

#[test]
fn message_ids_order_by_number_across_a_new_digit() {
    let mut ids = ["M-100000", "M-74312", "M-99999", "M-0007"].map(id);
    ids.sort();
    assert_eq!(
        ids.map(|i| i.to_string()),
        ["M-0007", "M-74312", "M-99999", "M-100000"]
    );
    assert_eq!(ids.iter().max(), Some(&id("M-100000")));
}

#[test]
fn a_message_id_has_one_spelling_on_the_wire() {
    for text in [
        "M-7", "M-+0007", "M-00007", "M-", "m-0007", "G-0007", "M-0007 ",
    ] {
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
        serde_json::from_str(r#"{"answer": ["M-0001", "M-0003"]}"#)
            .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reply, Reply::Answer(vec![id("M-0001"), id("M-0003")]));
}
