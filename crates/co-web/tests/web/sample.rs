//! A page's copy of the samples, compared with the program's own.

use std::fs;

use co_web::sample::{
    compared,
    samples,
};
use tempfile::TempDir;

/// A page whose copy holds `text` as the sample of `route`.
fn built_for(route: &str, text: &str) -> TempDir {
    let page = tempfile::tempdir().expect("a folder");
    let copy = page.path().join("answers");
    fs::create_dir(&copy).expect("the copy's folder");
    fs::write(copy.join(format!("{route}.json")), text).expect("the sample");
    page
}

/// Break: compare the names of the files alone.
#[test]
fn a_page_built_for_a_field_that_is_gone_does_not_fit() {
    let refused = |route: &str, value: &str| {
        let page = built_for(route, value);
        compared(page.path()).expect_err(value).to_string()
    };
    for (value, field) in [
        (
            r#"{"gone": 1}"#,
            "`gone` of page.members, which this co doesn't answer",
        ),
        (
            r#"{"members": [{}, {"name": "ada", "gone": null}]}"#,
            "`members[].gone` of page.members, which this co doesn't answer",
        ),
        (
            r#"{"members": [{"name": 1}]}"#,
            "`members[].name` of page.members, which this co answers with another kind",
        ),
        (
            r#"{"members": {}}"#,
            "`members` of page.members, which this co answers",
        ),
        ("{", "answers/page.members.json is no sample"),
    ] {
        let why = refused("page.members", value);
        assert!(why.contains(field), "{why:?} says {field:?}");
    }
    assert!(
        refused("page.none", "{}").contains("page.none, of which this co has no sample")
    );
}

/// Break: take the task ids of the day's titles for fields.
#[test]
fn a_table_keyed_by_task_takes_any_key_and_one_kind_of_value() {
    let read = |titles: &str| {
        compared(built_for("page.day", &format!(r#"{{"titles": {titles}}}"#)).path())
    };
    assert_eq!(read(r#"{"T-0007": "Another"}"#).expect("another task"), 1);
    let why = read(r#"{"T-0007": 1}"#).expect_err("a number").to_string();
    assert!(
        why.contains("`titles[]` of page.day, which this co answers with another kind"),
        "{why}"
    );
}

/// Break: ask that both sides hold the same fields.
#[test]
fn a_page_built_for_fewer_fields_or_for_the_same_fits() {
    for (route, sample) in samples() {
        let page = built_for(route, sample);
        assert_eq!(compared(page.path()).expect(route), 1);
    }
    let older = built_for("page.members", r#"{"members": [{}]}"#);
    assert_eq!(compared(older.path()).expect("it fits"), 1);
    let without = tempfile::tempdir().expect("a folder");
    assert_eq!(compared(without.path()).expect("nothing to compare"), 0);
}
