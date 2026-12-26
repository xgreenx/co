//! What `Carry` answers and logs where GitHub shows no carry, and where it does not answer.

use std::time::Duration;

use co_core::{
    Decision,
    Verdict,
};
use co_fixtures::{
    github::{
        Answer,
        FakeGitHub,
        ScriptedGh,
        opened,
    },
    logs::Warnings,
    tasks::{
        HEAD,
        URL,
        commit_id,
        pull,
        verdict_of,
    },
};
use co_github::{
    Carry,
    Known,
};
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
    let (heads, said) = Warnings::during(|| carry.heads(&pull(URL), &commit_id(HEAD)));
    assert_eq!(heads.expect("an answer"), Vec::<co_core::Sha>::new());
    assert!(
        said.contains("co_github::Carry::chain")
            && said.contains(URL)
            && said.contains(HEAD),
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
        sha: Some(commit_id(&given)),
        base_sha: Some(commit_id(&"c".repeat(40))),
        ..verdict_of("reviewer", Decision::Approve)
    };
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let (kept, said) =
        Warnings::during(|| carry.kept(&pull(URL), &commit_id(HEAD), &verdict));
    assert!(!kept.expect("an answer"));
    assert!(
        said.contains("co_github::Carry::kept")
            && said.contains(URL)
            && said.contains(HEAD)
            && said.contains(&given),
        "{said}"
    );
}

/// An answer goes to the log once for a head, the commit a verdict was given at and its base, and again for another of
/// them. Breaks: `first` answering yes each time; `kept` leaving `given` or `base_sha` out of what it asks `first`.
#[test]
fn an_answer_that_shows_no_lines_is_told_once_for_each_head_and_verdict() {
    let cache = TempDir::new().expect("a folder");
    let github = held();
    let verdict = |given: &str, base: &str| Verdict {
        sha: Some(commit_id(&given.repeat(40))),
        base_sha: Some(commit_id(&base.repeat(40))),
        ..verdict_of("reviewer", Decision::Approve)
    };
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let next = "d".repeat(40);
    let (_, said) = Warnings::during(|| {
        for (head, given, base) in [
            (HEAD, "a", "c"),
            (HEAD, "b", "c"),
            (HEAD, "a", "c"),
            (HEAD, "a", "e"),
            (next.as_str(), "a", "c"),
        ] {
            let kept = carry.kept(&pull(URL), &commit_id(head), &verdict(given, base));
            assert!(!kept.expect("an answer"));
        }
    });
    let told: Vec<&str> = said
        .lines()
        .filter(|line| line.contains("Carry::kept"))
        .collect();
    let of = |head: &str, given: &str| format!("sha={head} given={} ", given.repeat(40));
    let expected = [of(HEAD, "a"), of(HEAD, "b"), of(HEAD, "a"), of(&next, "a")];
    assert_eq!(told.len(), expected.len(), "{said}");
    assert!(
        told.iter()
            .zip(&expected)
            .all(|(line, of)| line.contains(of)),
        "{said}"
    );
}

/// Verdicts given at one commit on two bases are two looks, and each is told of once. Break: `shown` leaving `bases` out
/// of what it asks `first`.
#[test]
fn a_base_github_does_not_show_is_told_once_for_each_base() {
    let cache = TempDir::new().expect("a folder");
    let github = held();
    let verdict = |base: &str| Verdict {
        sha: Some(commit_id(&"b".repeat(40))),
        base_sha: Some(commit_id(&base.repeat(40))),
        ..verdict_of("reviewer", Decision::Approve)
    };
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    let (_, said) = Warnings::during(|| {
        for base in ["c", "e", "c"] {
            assert!(
                !carry
                    .on_base(&pull(URL), &verdict(base))
                    .expect("an answer")
            );
        }
        for before in ["c", "f", "c"] {
            let holds = carry.reads_on(&pull(URL), &verdict(before), &verdict("e"));
            assert!(!holds.expect("an answer"));
        }
    });
    let told = said
        .lines()
        .filter(|line| line.contains("Carry::shown"))
        .count();
    assert_eq!(told, 4, "{said}");
}

/// A `gh` that hangs told nothing of the PR, so whether the verdict counts is an error, not a no. Break: `answered`
/// taking a call that ran out of time for GitHub's answer.
#[test]
fn a_gh_that_hangs_does_not_tell_whether_a_verdict_counts() {
    let cache = TempDir::new().expect("a folder");
    let script = ScriptedGh::new(&[Answer::hung(30)]);
    let github = script.gh().with_deadline(Duration::from_millis(300));
    let verdict = Verdict {
        sha: Some(commit_id(&"b".repeat(40))),
        base_sha: Some(commit_id(&"c".repeat(40))),
        ..verdict_of("reviewer", Decision::Approve)
    };
    let mut carry = Carry::new(&github, Known::new(cache.path()), Carry::monotonic());
    carry
        .kept(&pull(URL), &commit_id(HEAD), &verdict)
        .expect_err("gh did not answer");
}
