//! The process in which the files of a change are parsed, as the daemon starts it.

use std::sync::Arc;

use co_lints::{Edited, Program, Reader};

/// A text that nests deep enough to end the process that parses it ends that one alone. Break: parse in the caller's.
#[test]
fn a_text_that_nests_too_deep_ends_no_caller() {
    let words = [env!("CARGO_BIN_EXE_co"), "free-functions"].map(str::to_owned);
    let reader = Reader(Arc::new(Program(words.to_vec())));
    let depth = 200_000;
    let deep = format!("fn a() {{ {}1{}; }}", "(".repeat(depth), ")".repeat(depth));
    let files = [("deep.rs", deep.as_str()), ("next.rs", "fn next(row: &Row) {}")];
    let files = files.map(|(path, after)| Edited {
        path,
        before: None,
        after: Some(after),
    });
    let told = reader.added(&files).expect("the change is read").to_string();
    assert!(told.contains("- next.rs:1: fn next belongs on Row: "), "{told}");
    assert!(told.contains("- deep.rs does not read, "), "{told}");
}
