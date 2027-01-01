//! Who is reminded that a change of co's own code has no note.

use co_core::LacksNote;

/// Breaks: remind whoever wrote a note; remind of a change of tests or texts alone; or stay silent of code that runs.
#[test]
fn code_that_runs_without_a_note_is_told_to_its_author() {
    let lacks = |files: &[&str]| {
        let files: Vec<String> = files.iter().map(|&file| file.to_owned()).collect();
        LacksNote::of(&files).map(|lacks| lacks.to_string())
    };
    let code = "crates/co-cli/src/cmd/code.rs";
    let told = lacks(&[code, "README.md"]).expect("a reminder");
    assert!(told.contains("changes/faster-plan.changed.md"), "{told}");
    assert_eq!(lacks(&[code, "changes/a-branch-is-read.changed.md"]), None);
    assert_eq!(
        lacks(&["crates/co-cli/tests/cli/code.rs", "README.md"]),
        None
    );
}
