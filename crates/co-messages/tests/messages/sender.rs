//! How a message's sender reads on the wire and in the log.

use co_core::company::PANEL;
use co_messages::envelope::Sender;

#[test]
fn a_sender_reads_as_the_log_writes_it() {
    for (text, sender) in [
        ("co-watch", Sender::Watcher),
        (&*PANEL, Sender::Panel),
        (
            "local_dev-2",
            Sender::Member("local_dev-2".parse().unwrap_or_else(|e| panic!("{e}"))),
        ),
    ] {
        let read: Sender =
            serde_json::from_str(&format!("{text:?}")).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(read, sender);
        assert_eq!(read.to_string(), text);
    }
    let refused = "dev-2".parse::<Sender>().unwrap_err().to_string();
    for form in ["local_", "co-watch", &*PANEL] {
        assert!(
            refused.contains(form),
            "the refusal names {form}: {refused}"
        );
    }
}
