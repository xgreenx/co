//! `FakeGitHub`'s record of what each batched read asked about.

use co_core::PullRequestRef;
use co_fixtures::github::{
    Batch,
    FakeGitHub,
};
use co_github::GitHub;

#[test]
fn each_batched_read_keeps_the_prs_it_asked_about() {
    let pr = |n: u32| {
        format!("https://github.com/O/R/pull/{n}")
            .parse::<PullRequestRef>()
            .expect("a PR link")
    };
    let fake = FakeGitHub::default();
    fake.merge_states(&[pr(1)]).expect("merge states");
    fake.activity(&[pr(1), pr(2)]).expect("activity");
    assert_eq!(
        fake.batched(Batch::MergeStates),
        vec!["https://github.com/o/r/pull/1"]
    );
    assert_eq!(
        fake.batched(Batch::Activity),
        vec![
            "https://github.com/o/r/pull/1",
            "https://github.com/o/r/pull/2"
        ]
    );
    assert!(fake.batched(Batch::PrStates).is_empty());
}
