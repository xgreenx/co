//! The points of the owner and the answers to them, as a command takes them.

use co_core::AnsweredPoint;

/// Breaks: read an answer that says none of the three, or half of one.
#[test]
fn an_answered_point_reads_as_it_is_written_and_nothing_else_does() {
    for text in [
        "P-0001.1=as asked",
        "P-0001.12=changed: a count = a sum because a list is long",
        "P-0001.1=in Later: the page is there",
    ] {
        let point: AnsweredPoint = text.parse().expect(text);
        assert_eq!(point.to_string(), text);
    }
    for text in [
        "P-0001.1",
        "P-0001=as asked",
        "P-0001.0=as asked",
        "Q-0001.1=as asked",
        "P-0001.1=yes",
        "P-0001.1=changed: a count",
        "P-0001.1=changed: because a list is long",
        "P-0001.1=in Later",
        "P-0001.1=in : it is there",
    ] {
        assert!(text.parse::<AnsweredPoint>().is_err(), "{text}");
    }
}
