//! The warnings `Carry` logs where a failed GitHub read becomes no carry.

use co_core::{Decision, Verdict};
use co_fixtures::github::FakeGitHub;
use co_fixtures::logs::Warnings;
use co_fixtures::tasks::{HEAD, URL, verdict_of};
use co_github::{Carry, Known};
use tempfile::TempDir;

/// A failed parents read carries nothing, and says so naming the PR, the commit and the error. Break: `chain` turning
/// the failure into no carry with no warning.
#[test]
fn a_failed_read_carries_nothing_and_warns() {
    let cache = TempDir::new().expect("a folder");
    let mut github = FakeGitHub::new();
    github.parents_fail = true;
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let (heads, said) = Warnings::during(|| carry.heads(URL, HEAD));
    assert_eq!(heads, Vec::<String>::new());
    assert!(
        said.contains("co_github::Carry::chain") && said.contains(URL) && said.contains(HEAD),
        "{said}"
    );
}

/// A failed read of the PR's base counts a verdict given at another commit for nothing, and says so naming the PR, both
/// commits and the error. Break: `kept` turning the failure into no with no warning.
#[test]
fn a_failed_read_counts_the_verdict_for_nothing_and_warns() {
    let cache = TempDir::new().expect("a folder");
    let github = FakeGitHub::new();
    let given = "b".repeat(40);
    let verdict = Verdict {
        sha: Some(given.clone()),
        base_sha: Some("c".repeat(40)),
        ..verdict_of("reviewer", Decision::Approve)
    };
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let (kept, said) = Warnings::during(|| carry.kept(URL, HEAD, &verdict));
    assert!(!kept);
    assert!(
        said.contains("co_github::Carry::kept") && said.contains(URL) && said.contains(HEAD) && said.contains(&given),
        "{said}"
    );
}
