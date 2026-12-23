//! What an act is, and what is stored of its start.

use std::collections::BTreeMap;

use co_core::Kind;
use co_github::{Act, Before, MergeMethod, RunApproval};

use crate::{repo, sha};

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const RUN: &str = "https://github.com/acme/deployment/actions/runs/7";
const PR: &str = "https://github.com/acme/deployment/pull/12";

fn merge(approves: bool) -> Act {
    Act::Merge {
        pr: PR.parse().expect("a pull request"),
        head: sha(HEAD),
        how: MergeMethod::Squash,
        approves,
    }
}

fn approve() -> Act {
    Act::Approve {
        pr: PR.parse().expect("a pull request"),
        head: sha(HEAD),
    }
}

/// A run that waits is let on by an approval. Break: call it an apply, and whoever may start a deployment may approve a
/// protected environment.
#[test]
fn an_act_has_a_kind_and_a_repository() {
    let run = || RUN.parse().expect("a run");
    let acts = [
        (merge(false), Kind::Merge),
        (approve(), Kind::Approve),
        (
            Act::ApproveRun {
                run: run(),
                attempt: 1,
                environment: "testnet".into(),
                head: sha(HEAD),
            },
            Kind::Approve,
        ),
        (
            Act::StartWorkflow {
                repo: repo("acme/deployment"),
                workflow: "roll.yml".parse().expect("a workflow's file"),
                branch: "main".into(),
                head: sha(HEAD),
                inputs: BTreeMap::new(),
            },
            Kind::Apply,
        ),
        (
            Act::Rerun {
                run: run(),
                attempt: 1,
                head: sha(HEAD),
            },
            Kind::Apply,
        ),
        (
            Act::PublishRelease {
                repo: repo("acme/deployment"),
                release: 9,
                tag: "v1.4.0".into(),
                head: sha(HEAD),
                prerelease: false,
                text: String::new(),
                files: BTreeMap::new(),
            },
            Kind::Release,
        ),
    ];
    for (act, kind) in acts {
        assert_eq!((act.kind(), act.repo()), (kind, &repo("acme/deployment")), "{act:?}");
        if act != merge(false) {
            assert_eq!(act.steps(), [act]);
        }
    }
}

/// Break: merge first, or leave the approval to the merge's doer.
#[test]
fn a_merge_with_an_approval_is_two_acts() {
    assert_eq!(merge(true).steps(), [approve(), merge(false)]);
    assert_eq!(merge(false).steps(), [merge(false)]);
}

/// What stands before a start is stored with it, and read again after a restart. Break: ask for a part that an older
/// line lacks, or refuse one that a newer line has.
#[test]
fn what_stood_before_a_start_reads_from_an_older_and_a_newer_line() {
    let at = r#""at":"2026-12-03T08:00:00Z""#;
    let bare: Before = serde_json::from_str(&format!("{{{at}}}")).expect("an older line");
    assert_eq!((bare.newest, bare.approvals.len(), &bare.base), (None, 0, &None));
    let newer: Before = serde_json::from_str(&format!(r#"{{{at},"later":1}}"#)).expect("a newer line");
    assert_eq!(newer, bare);
    let whole = Before {
        newest: Some(6),
        approvals: vec![RunApproval {
            environment: "testnet".into(),
            by: "ada".into(),
            approved: true,
        }],
        base: Some("main".into()),
        ..bare
    };
    let line = serde_json::to_string(&whole).expect("a line");
    assert_eq!(serde_json::from_str::<Before>(&line).expect("the same"), whole);
}
