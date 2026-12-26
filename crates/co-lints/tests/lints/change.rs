//! What a change adds, told by its two sides.

use co_lints::{
    Edited,
    Found,
};

use crate::apart::{
    Scripted,
    functions,
};

/// The functions that the change of `files` adds, each as `file: name on Type`; each file is its path and its two texts.
fn added(files: &[(&str, Option<&str>, Option<&str>)]) -> Vec<String> {
    let files: Vec<Edited<'_>> = files
        .iter()
        .map(|&(path, before, after)| Edited {
            path,
            before,
            after,
        })
        .collect();
    let added = Scripted::reader()
        .added(&files, functions())
        .expect("they are read");
    let new = added.new.iter();
    new.map(|(path, free)| format!("{path}: {} on {}", free.name, free.on))
        .collect()
}

/// Break: take what stood before for new.
#[test]
fn a_function_that_stood_is_not_new_and_one_beside_it_is() {
    let before = "fn old(row: &Row) {}";
    let after = "fn old(row: &Row) { row.open(); }\nfn next(row: &Row) {}";
    assert_eq!(
        added(&[("a.rs", Some(before), Some(after))]),
        ["a.rs: next on Row"]
    );
}

/// Break: match by the name and the type alone.
#[test]
fn a_function_whose_type_got_another_name_is_not_new() {
    let change = [(
        "a.rs",
        Some("fn old(row: &Row) {}"),
        Some("fn old(line: &Line) {}"),
    )];
    assert_eq!(added(&change), [""; 0]);
}

/// Break: match within a file alone, or by the name alone across files.
#[test]
fn a_moved_function_is_not_new_and_one_of_its_name_on_another_type_is() {
    let moved = [
        ("a.rs", Some("fn old(row: &Row) {}"), None),
        ("b.rs", None, Some("fn old(row: &Row) {}")),
    ];
    assert_eq!(added(&moved), [""; 0]);
    let other = [
        ("a.rs", Some("fn old(row: &Row) {}"), None),
        ("b.rs", None, Some("fn old(page: &Page) {}")),
    ];
    assert_eq!(added(&other), ["b.rs: old on Page"]);
}

/// Break: let one function that stood stand for two.
#[test]
fn a_second_copy_of_a_function_is_new() {
    let change = [
        (
            "a.rs",
            Some("fn old(row: &Row) {}"),
            Some("fn old(row: &Row) {}"),
        ),
        ("b.rs", None, Some("fn old(row: &Row) {}")),
    ];
    assert_eq!(added(&change), ["b.rs: old on Row"]);
}

/// Break: call the functions of a file new whose text before did not read, or say nothing of one that does not read now.
#[test]
fn a_file_that_does_not_read_is_told_and_adds_nothing() {
    assert_eq!(
        added(&[("a.rs", Some("fn ("), Some("fn old(row: &Row) {}"))]),
        [""; 0]
    );
    let broken = Scripted::reader()
        .added(
            &[Edited {
                path: "a.rs",
                before: None,
                after: Some("fn ("),
            }],
            functions(),
        )
        .expect("it is read");
    assert!(broken.new.is_empty());
    let unread = broken.linted().unread().unwrap_or_default();
    assert!(
        unread.starts_with("- a.rs does not read, so a lint says nothing of it: line 1"),
        "{unread}"
    );
}

/// Break: name a way to leave the function as it is.
#[test]
fn what_is_told_names_the_place_the_type_and_what_to_do() {
    let added = Scripted::reader()
        .added(
            &[Edited {
                path: "src/a.rs",
                before: None,
                after: Some("\nfn next(row: &Row) {}"),
            }],
            functions(),
        )
        .expect("it is read");
    let finds: Vec<String> = added.linted().finds.iter().map(Found::to_string).collect();
    assert_eq!(
        finds,
        [
            "src/a.rs:2: fn next belongs on Row: make it a method, or a trait's where the type is another crate's"
        ]
    );
}
