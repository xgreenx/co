//! The connection: what comes through it, when Slack hears that it arrived, and how its end is noticed.

use std::{
    thread,
    time::Duration,
};

use co_slack::{
    Book,
    Connection,
    ConnectionError,
    Heard,
    Ignored,
    Pushed,
};
use tungstenite::Message;

use crate::made_up::{
    MadeUp,
    Reply,
    own,
};

const ADDRESS: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"url":"ws://127.0.0.1:PORT/link/?ticket=1"}"#,
);
const HELLO: &str =
    r#"{"type":"hello","connection_info":{"app_id":"A0EXAMPLE"},"num_connections":1}"#;
/// Longer than any test waits.
const LONG: Duration = Duration::from_secs(60);

fn open() -> MadeUp {
    MadeUp::with(&[("apps.connections.open", &[ADDRESS])])
}

/// The frame that brings `event` in the envelope `e-1`.
fn frame(event: &str) -> Message {
    let payload = format!(
        r#"{{"type":"event_callback","team_id":"T0EXAMPLE","event_id":"Ev1","event":{event}}}"#
    );
    Message::text(format!(
        r#"{{"envelope_id":"e-1","type":"events_api","accepts_response_payload":false,"payload":{payload}}}"#
    ))
}

/// What the application hears of `event`.
fn hears(event: &str) -> Result<Heard, Ignored> {
    let slack = open();
    let mut connection = slack.slack().connect(LONG).expect("a connection");
    slack.socket().send(frame(event)).expect("sent");
    match connection.pushed().expect("an event") {
        Pushed::Event(delivery) => delivery.heard(&own()),
        Pushed::Refresh => panic!("no event"),
    }
}

const MENTION: &str = r#"{"type":"app_mention","user":"U0ADA","text":"<@U0BOT> why is x &lt; y &amp;&amp; z?","ts":"1760000000.000100","channel":"C0SHOP"}"#;

#[test]
fn slack_hears_that_a_message_arrived_after_it_is_written_down() {
    let slack = open();
    let mut connection = slack.slack().connect(LONG).expect("a connection");
    assert_eq!(slack.heard().bearer, "Bearer xapp-made-up");
    let mut other = slack.socket();
    other.send(Message::text(HELLO)).expect("sent");
    other.send(frame(MENTION)).expect("sent");
    // The same event again: Slack sends one twice where it heard nothing.
    other.send(frame(MENTION)).expect("sent");

    let now = "2026-05-04T08:15:00+00:00".parse().expect("a moment");
    let mut book = Book::open(slack.folder(), now).expect("the record");
    for fresh in [true, false] {
        let Pushed::Event(delivery) = connection.pushed().expect("an event") else {
            panic!("no event")
        };
        let heard = delivery.heard(&own()).expect("a message");
        let noted = book.take(&heard, now).expect("written");
        assert_eq!(noted.is_fresh(), fresh);
        connection.acknowledge(&delivery, noted).expect("sent");
        assert_eq!(
            other.read().expect("a frame"),
            Message::text(r#"{"envelope_id":"e-1"}"#)
        );
    }
    assert_eq!(book.unfinished().count(), 1);
}

#[test]
fn a_mention_is_heard_as_its_writer_typed_it() {
    let heard = hears(MENTION).expect("a message");
    assert_eq!(heard.words, "why is x < y && z?");
    assert_eq!(heard.from.to_string(), "T0EXAMPLE/U0ADA");
    assert_eq!(heard.conversation.to_string(), "T0EXAMPLE/C0SHOP");
    assert_eq!(
        (heard.time, heard.thread, heard.files),
        (heard.thread, heard.time, false)
    );

    let below = MENTION.replace(
        "}",
        r#","thread_ts":"1759999999.000200","subtype":"file_share","files":[{"id":"F1"}]}"#,
    );
    let heard = hears(&below).expect("a message");
    assert_eq!(
        (heard.thread.to_string().as_str(), heard.files),
        ("1759999999.000200", true)
    );
}

#[test]
fn a_direct_message_needs_no_mention() {
    let direct = r#"{"type":"message","channel_type":"im","user":"U0ADA","text":"Task: close","ts":"1760000000.000100","channel":"D0ONE"}"#;
    assert_eq!(hears(direct).expect("a message").words, "Task: close");
}

#[test]
fn a_program_an_edit_and_talk_among_others_are_not_heard() {
    let with = |more: &str| MENTION.replace("}", &format!(",{more}}}"));
    for event in [
        with(r#""bot_id":"B0ELSE""#),
        with(r#""app_id":"A0ELSE""#),
        with(r#""bot_profile":{"id":"B0ELSE"}"#),
        with(r#""subtype":"bot_message""#),
        MENTION.replace("U0ADA", "U0BOT"),
    ] {
        assert!(matches!(hears(&event), Err(Ignored::Program)), "{event}");
    }
    for event in [
        with(r#""edited":{"user":"U0ADA","ts":"1760000001.000000"}"#),
        with(r#""subtype":"message_changed""#),
    ] {
        assert!(matches!(hears(&event), Err(Ignored::Edit)), "{event}");
    }
    for event in [
        // Said in a channel, to others.
        MENTION.replace("app_mention", "message"),
        with(r#""subtype":"channel_join""#),
        MENTION.replace(r#""user":"U0ADA","#, ""),
        r#"{"type":"app_home_opened"}"#.to_owned(),
    ] {
        assert!(matches!(hears(&event), Err(Ignored::Other)), "{event}");
    }
}

/// Why the connection ends after `frames`, and what came before.
fn ends(frames: &[&'static str]) -> (usize, ConnectionError) {
    let slack = open();
    let mut connection = slack.slack().connect(LONG).expect("a connection");
    let mut other = slack.socket();
    for frame in frames {
        other.send(Message::text(*frame)).expect("sent");
    }
    drop(other);
    let mut refreshes = 0;
    loop {
        match connection.pushed() {
            Ok(Pushed::Refresh) => refreshes += 1,
            Ok(Pushed::Event(delivery)) => panic!("{delivery:?}"),
            Err(error) => return (refreshes, error),
        }
    }
}

#[test]
fn an_end_is_told_before_it_comes_and_a_switched_off_application_is_told_apart() {
    let (refreshes, _) = ends(&[
        HELLO,
        r#"{"type":"disconnect","reason":"warning","debug_info":{"host":"wss-1"}}"#,
        "no JSON",
        r#"{"type":"disconnect","reason":"refresh_requested"}"#,
    ]);
    assert_eq!(refreshes, 2);
    let (_, error) = ends(&[r#"{"type":"disconnect","reason":"link_disabled"}"#]);
    assert!(matches!(error, ConnectionError::Off), "{error}");
}

#[test]
fn a_connection_that_answers_a_ping_lives_and_one_that_does_not_is_dead() {
    let slack = open();
    let quiet = Duration::from_millis(200);
    let mut connection: Connection = slack.slack().connect(quiet).expect("a connection");
    let mut other = slack.socket();
    let waits = thread::spawn(move || connection.pushed());
    // Reading answers the ping; after this one nobody reads, and nobody answers.
    assert!(matches!(other.read(), Ok(Message::Ping(_))));
    other.flush().expect("answered");
    assert!(matches!(other.read(), Ok(Message::Ping(_))));
    let end = waits.join().expect("no panic").expect_err("it ends");
    assert!(matches!(end, ConnectionError::Dead), "{end}");
}

#[test]
fn an_address_that_leads_elsewhere_is_not_opened() {
    for address in [
        r#"{"ok":true,"url":"ws://127.0.0.1:1/link/"}"#,
        r#"{"ok":true,"url":"ws://else.example/link/"}"#,
        r#"{"ok":true,"url":"ws://127.0.0.1@else.example:PORT/link/"}"#,
        r#"{"ok":true,"url":"http://127.0.0.1:PORT/link/"}"#,
        r#"{"ok":true,"url":""}"#,
    ] {
        let slack =
            MadeUp::with(&[("apps.connections.open", &[Reply(200, "", address)])]);
        let opened = slack.slack().connect(LONG).map(drop);
        assert!(matches!(opened, Err(ConnectionError::Address)), "{address}");
    }
}
