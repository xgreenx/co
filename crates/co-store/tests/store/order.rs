//! The log of the orders: what it refuses to read.

use co_store::order::Orders;

/// Breaks: read a line of another version as one of this; or pass a line that is none.
#[test]
fn a_log_with_a_line_of_another_version_is_refused_whole() {
    let line = |v: u32, kind: &str| {
        format!(
            r#"{{"v":{v},"kind":"{kind}","at":"2026-12-17T10:00:00+00:00","by":"local_manager","base":0,"keys":["T-0001"]}}"#
        )
    };
    let read = |log: String| log.parse::<Orders>().map(|orders| orders.tasks.base.to_string());
    let refused = |log: String| read(log).expect_err("a refusal").to_string();
    assert_eq!(
        read([line(1, "tasks"), line(1, "tasks")].join("\n")).expect("the orders"),
        "2"
    );
    let newer = refused([line(1, "tasks"), line(2, "tasks")].join("\n"));
    assert_eq!(newer, "order line 2 is version 2; this co reads 1");
    let unknown = refused(line(1, "ranks"));
    assert!(
        unknown.starts_with("order line 1: unknown variant `ranks`"),
        "{unknown}"
    );
}
