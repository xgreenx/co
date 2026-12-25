//! What names a message in a chat: its time, and where it stands.

use co_core::{SlackConversation, SlackPlace, SlackTime};
use jiff::Timestamp;

#[test]
fn a_message_s_time_orders_and_dates_it() {
    let time = |text: &str| text.parse::<SlackTime>();
    let (early, late) = (
        time("999999999.000100").expect("a time"),
        time("1760000000.000100").expect("a time"),
    );
    assert!(early < late);
    assert_eq!(late.to_string(), "1760000000.000100");
    assert_eq!(Timestamp::from(late).as_microsecond(), 1_760_000_000_000_100);
    for text in [
        "",
        "1760000000",
        "1760000000.1",
        "1760000000.0001000",
        "-1.000100",
        "01.000100",
        "now.000100",
    ] {
        assert!(time(text).is_err(), "{text:?}");
    }
}

#[test]
fn a_message_to_the_application_alone_stands_in_no_channel() {
    let place = |id: &str| id.parse::<SlackConversation>().expect("a conversation").place();
    assert_eq!(place("T0EXAMPLE/D0ADA"), SlackPlace::Direct);
    for id in ["T0EXAMPLE/C0SHOP", "T0EXAMPLE/G0THREE"] {
        assert_eq!(place(id), SlackPlace::Channel(id.parse().expect("a channel")), "{id}");
    }
}
