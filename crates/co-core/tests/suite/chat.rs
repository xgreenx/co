//! What names a message in a chat: its time.

use co_core::SlackTime;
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
    assert_eq!(
        Timestamp::from(late).as_microsecond(),
        1_760_000_000_000_100
    );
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
