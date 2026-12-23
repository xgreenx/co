//! The warnings `Carry` logs where GitHub's answer shows no carry.

use co_core::{Decision, Verdict};
use co_fixtures::github::{FakeGitHub, opened};
use co_fixtures::logs::Warnings;
use co_fixtures::tasks::{HEAD, URL, verdict_of};
use co_github::{Carry, Known};
use tempfile::TempDir;

/// GitHub holding the PR and no compare.
fn held() -> FakeGitHub {
    let mut github = FakeGitHub::new();
    let pr = opened(URL.parse().expect("a PR"), HEAD);
    github.prs.insert(URL.to_owned(), pr);
    github
}

/// A merge GitHub answers it has no compare of carries nothing, and the log names the PR and the commit. Break: `chain`
/// carrying nothing with no warning.
#[test]
fn a_merge_github_has_no_compare_of_carries_nothing_and_warns() {
    let cache = TempDir::new().expect("a folder");
    let mut github = held();
    github
        .parents_of
        .insert(HEAD.into(), vec!["a".repeat(40), "b".repeat(40)]);
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let (heads, said) = Warnings::during(|| carry.heads(URL, HEAD));
    assert_eq!(heads.expect("an answer"), Vec::<String>::new());
    assert!(
        said.contains("co_github::Carry::chain") && said.contains(URL) && said.contains(HEAD),
        "{said}"
    );
}

/// A PR GitHub answers it has no compare of counts a verdict given at another commit for nothing, and says so naming the
/// PR, both commits and the error. Break: `kept` turning the failure into no with no warning.
#[test]
fn a_pr_github_has_no_compare_of_counts_the_verdict_for_nothing_and_warns() {
    let cache = TempDir::new().expect("a folder");
    let github = held();
    let given = "b".repeat(40);
    let verdict = Verdict {
        sha: Some(given.clone()),
        base_sha: Some("c".repeat(40)),
        ..verdict_of("reviewer", Decision::Approve)
    };
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let (kept, said) = Warnings::during(|| carry.kept(URL, HEAD, &verdict));
    assert!(!kept.expect("an answer"));
    assert!(
        said.contains("co_github::Carry::kept") && said.contains(URL) && said.contains(HEAD) && said.contains(&given),
        "{said}"
    );
}
