//! When a line that does not parse was written, dated at its read as co's Python dates it.

use crate::asked::{
    Asked,
    Fields,
    Shape,
};

/// A line that may be a prompt, cut short before any time of its own.
const BROKEN: &str = r#"{"type":"user","message":{"content":"cut"#;

/// An entry of another kind written at `at`.
fn entry(at: &str) -> String {
    String::from(&Fields {
        kind: Shape::text("assistant"),
        timestamp: Shape::text(at),
        ..Fields::default()
    })
}

#[test]
fn a_line_without_its_own_time_takes_that_of_the_nearest_entry_before_it() {
    let asked = Asked::new();
    let dated = entry("2026-12-01T00:00:00Z");
    let undated = [
        r#"not json "timestamp""#,
        r#"["timestamp"]"#,
        r#"{"timestamp":5}"#,
        r#"{"timestamp":"yesterday"}"#,
        r#"{"timestamp":"2026-12-05T00:00:00Z","cut":"#,
    ];
    let mut lines = vec![entry("2026-12-03T00:00:00Z"), dated];
    lines.extend(undated.map(str::to_owned));
    lines.extend([BROKEN.to_owned(), entry("2026-12-09T00:00:00Z")]);
    asked.write(&lines.iter().map(String::as_str).collect::<Vec<_>>(), "");
    assert_eq!(asked.dates(None), ["2026-12-01T00:00:00Z"]);
}

#[test]
fn a_line_is_never_dated_before_co_read_cuts() {
    let asked = Asked::new();
    asked.write(&[&entry("2026-01-01T00:00:00Z"), BROKEN], "");
    assert_eq!(asked.dates(None), ["2026-11-25T14:00:00Z"]);
    let first = Asked::new();
    first.write(&[BROKEN], "");
    assert_eq!(first.dates(None), ["2026-11-25T14:00:00Z"]);
}

#[test]
fn a_line_with_its_own_time_keeps_it() {
    let asked = Asked::new();
    let own = r#"{"uuid":"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee","timestamp":"2026-11-27T00:00:00Z","type":"user","cut"#;
    asked.write(&[&entry("2026-12-01T00:00:00Z"), own], "");
    assert_eq!(asked.dates(None), ["2026-11-27T00:00:00Z"]);
}

#[test]
fn a_line_read_from_a_place_is_dated_by_an_entry_before_the_place() {
    let asked = Asked::new();
    asked.write(&[&entry("2026-12-01T00:00:00Z")], "");
    let place = asked.read(None).place.expect("a place");
    asked.append(&[BROKEN]);
    assert_eq!(asked.dates(Some(&place)), ["2026-12-01T00:00:00Z"]);
}
