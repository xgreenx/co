//! What `Carry` answers and logs where GitHub shows no carry, and where it does not answer.

use std::time::Duration;

use co_core::{Decision, Verdict};
use co_fixtures::github::{Answer, FakeGitHub, ScriptedGh, opened};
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

/// An answer goes to the log once for a head and the commit a verdict was given at, and again for another of either.
/// Breaks: `first` answering yes each time; `kept` leaving `given` out of what it asks `first`.
#[test]
fn an_answer_that_shows_no_lines_is_told_once_for_each_head_and_verdict() {
    let cache = TempDir::new().expect("a folder");
    let github = held();
    let verdict = |given: &str| Verdict {
        sha: Some(given.repeat(40)),
        base_sha: Some("c".repeat(40)),
        ..verdict_of("reviewer", Decision::Approve)
    };
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let next = "d".repeat(40);
    let (_, said) = Warnings::during(|| {
        for (head, given) in [(HEAD, "a"), (HEAD, "b"), (HEAD, "a"), (next.as_str(), "a")] {
            assert!(!carry.kept(URL, head, &verdict(given)).expect("an answer"));
        }
    });
    let told: Vec<&str> = said.lines().filter(|line| line.contains("Carry::kept")).collect();
    let of = |head: &str, given: &str| format!("sha=\"{head}\" given=\"{}\"", given.repeat(40));
    let expected = [of(HEAD, "a"), of(HEAD, "b"), of(&next, "a")];
    assert_eq!(told.len(), expected.len(), "{said}");
    assert!(told.iter().zip(&expected).all(|(line, of)| line.contains(of)), "{said}");
}

/// A `gh` that hangs told nothing of the PR, so whether the verdict counts is an error, not a no. Break: `answered`
/// taking a call that ran out of time for GitHub's answer.
#[test]
fn a_gh_that_hangs_does_not_tell_whether_a_verdict_counts() {
    let cache = TempDir::new().expect("a folder");
    let script = ScriptedGh::new(&[Answer::hung(30)]);
    let github = script.gh().with_deadline(Duration::from_millis(300));
    let verdict = Verdict {
        sha: Some("b".repeat(40)),
        base_sha: Some("c".repeat(40)),
        ..verdict_of("reviewer", Decision::Approve)
    };
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    carry.kept(URL, HEAD, &verdict).expect_err("gh did not answer");
}
