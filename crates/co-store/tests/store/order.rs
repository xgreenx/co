//! The log of the orders: which lines count.

use co_store::order::Orders;

/// Breaks: refuse a line of a later version, and nobody is offered work; count it as one of this; or pass over a known
/// line that is broken.
#[test]
fn a_later_version_s_line_leaves_the_orders_before_it() {
    let line = |v: u32, kind: &str, keys: &str| {
        format!(
            r#"{{"v":{v},"kind":"{kind}","at":"2026-12-17T10:00:00+00:00","by":"local_manager","base":0,"keys":{keys}}}"#
        )
    };
    let read = |lines: &[String]| {
        let orders = lines.join("\n").parse::<Orders>();
        orders.map(|orders| orders.tasks.base.to_string())
    };
    let known = line(1, "tasks", r#"["T-0001"]"#);
    let later = [
        line(2, "tasks", r#"{"first":"T-0002"}"#),
        line(1, "ranks", "[3]"),
    ];
    assert_eq!(
        read(&[known.clone(), known.clone()]).expect("the orders"),
        "2"
    );
    for later in later {
        assert_eq!(read(&[known.clone(), later]).expect("the orders"), "1");
    }
    let broken = read(&[known, line(1, "tasks", "3")])
        .expect_err("a refusal")
        .to_string();
    assert!(broken.starts_with("order line 2: "), "{broken}");
}
