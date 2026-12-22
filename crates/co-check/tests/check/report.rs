//! A report's lines, and what an unread value's reason leaves out.

use co_check::{Report, Unread, Value};
use co_core::RunError;

fn value(name: &'static str, read: Result<&str, Unread>) -> Value {
    Value {
        name,
        expected: "x",
        read: read.map(str::to_owned),
    }
}

#[test]
fn a_report_of_equal_values_holds() {
    assert!(Report(vec![value("a", Ok("x")), value("b", Ok("x"))]).holds());
}

#[test]
fn a_difference_and_an_unread_value_each_fail_the_report_and_every_line_is_printed() {
    let unread = || Err(Unread::new("no answer"));
    for failing in [value("b", Ok("y")), value("b", unread())] {
        assert!(!Report(vec![value("a", Ok("x")), failing]).holds());
    }
    let report = Report(vec![value("a", Ok("y")), value("b", unread()), value("c", Ok("x"))]);
    let printed = "DIFF   a: expected x, read y\nUNREAD b: expected x, read no answer\nok     c: expected x, read x\n";
    assert_eq!(report.to_string(), printed);
}

#[test]
fn a_failed_program_names_no_endpoint_and_no_account() {
    let failed = RunError::Failed {
        program: "aws".into(),
        code: Some(254),
        stderr: "https://rpc/key refused arn:aws:iam::123456789012:role/x".into(),
    };
    assert_eq!(
        Unread::from(failed).to_string(),
        "aws exited Some(254): <removed> refused arn:aws:iam::<removed>:role/x"
    );
}
