//! What an act is, and what is stored of its start.

use std::collections::BTreeMap;

use co_core::Kind;
use co_github::{
    Act,
    Before,
    MergeMethod,
    RunApproval,
    Seen,
};

use crate::{
    repo,
    sha,
};

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const RUN: &str = "https://github.com/acme/deployment/actions/runs/7";
const PR: &str = "https://github.com/acme/deployment/pull/12";

fn merge(approves: bool) -> Act {
    Act::Merge {
        pr: PR.parse().expect("a pull request"),
        head: sha(HEAD),
        base: "main".to_owned(),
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
/// protected environment; or name the repository's page for each.
#[test]
fn an_act_has_a_kind_a_repository_and_a_page() {
    let run = || RUN.parse().expect("a run");
    let acts = [
        (merge(false), Kind::Merge, PR),
        (approve(), Kind::Approve, PR),
        (
            Act::ApproveRun {
                run: run(),
                attempt: 1,
                environment: "testnet".into(),
                head: sha(HEAD),
            },
            Kind::Approve,
            RUN,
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
            "https://github.com/acme/deployment/actions/workflows/roll.yml",
        ),
        (
            Act::Rerun {
                run: run(),
                attempt: 1,
                head: sha(HEAD),
            },
            Kind::Apply,
            RUN,
        ),
        (
            Act::PublishRelease {
                repo: repo("acme/deployment"),
                release: 9,
                tag: "v1.4.0".into(),
                head: sha(HEAD),
                title: String::new(),
                prerelease: false,
                text: String::new(),
                files: BTreeMap::new(),
            },
            Kind::Release,
            "https://github.com/acme/deployment/releases",
        ),
    ];
    for (act, kind, page) in acts {
        assert_eq!(
            (act.kind(), act.repo()),
            (kind, &repo("acme/deployment")),
            "{act:?}"
        );
        assert_eq!(act.page(), page);
        assert_eq!(act.steps(), [act]);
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
    let at = r#""at":"2026-12-03T08:00:00+00:00""#;
    let bare: Before = serde_json::from_str(&format!("{{{at}}}")).expect("an older line");
    assert_eq!(
        (
            &bare.by,
            bare.program,
            bare.newest,
            bare.approvals.len(),
            &bare.base,
            bare.draft,
            bare.pressed
        ),
        (&None, false, None, 0, &None, false, false)
    );
    let newer: Before =
        serde_json::from_str(&format!(r#"{{{at},"later":1}}"#)).expect("a newer line");
    assert_eq!(newer, bare);
    let whole = Before {
        by: Some("ada".into()),
        program: true,
        newest: Some(6),
        approvals: vec![RunApproval {
            environment: "testnet".into(),
            by: "ada".into(),
            approved: true,
        }],
        base: Some("main".into()),
        draft: true,
        pressed: true,
        ..bare
    };
    let line = serde_json::to_string(&whole).expect("a line");
    assert_eq!(
        serde_json::from_str::<Before>(&line).expect("the same"),
        whole
    );
}

/// What was seen is stored as it is. Break: rename a kind, or leave the wait for an approval out.
#[test]
fn what_was_seen_is_one_line_of_json() {
    let runs = Seen::Runs {
        link: RUN.into(),
        waits: true,
    };
    let line = format!(r#"{{"is":"runs","link":"{RUN}","waits":true}}"#);
    assert_eq!(serde_json::to_string(&runs).expect("a line"), line);
    assert_eq!(serde_json::from_str::<Seen>(&line).expect("the same"), runs);
    let not_done: Seen =
        serde_json::from_str(r#"{"is":"not_done","why":"closed"}"#).expect("a line");
    assert_eq!(
        not_done,
        Seen::NotDone {
            why: "closed".into()
        }
    );
}
