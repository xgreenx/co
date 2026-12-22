//! `Refusal`: the one line co prints when it will not run a command.

use co_core::Refusal;

#[test]
fn a_refusal_reads_its_line() {
    assert_eq!(
        Refusal::new("push from your worktree").to_string(),
        "push from your worktree"
    );
}
