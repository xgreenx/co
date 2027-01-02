//! The live `Gh` reads GitHub's answers whole, within its deadline, through a `gh` that prints recorded answers.

use std::{
    path::Path,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Changed,
    Conclusion,
    PrState,
    RunError,
};
use co_fixtures::{
    github::{
        Answer,
        OWNER_LOGIN,
        ScriptedGh,
        opened,
    },
    tasks::commit_id,
};
use co_github::{
    Answers,
    Commit,
    Compare,
    FileDiff,
    GitHub,
    GitHubError,
    Opened,
    PullRequest,
    PushKind,
    SearchKind,
    Size,
};

use crate::{
    repo,
    sha,
};

const HEAD: &str = "cccccccccccccccccccccccccccccccccccccccc";
const MERGE: &str = "dddddddddddddddddddddddddddddddddddddddd";
const URL: &str = "https://github.com/o/r/pull/7";

/// GitHub's compare of a head ahead of its base by `files`, each added with its patch.
fn compare_answer(files: &[(String, &str)]) -> String {
    let rows: Vec<String> = files
        .iter()
        .map(|(name, patch)| {
            format!(r#"{{"filename": "{name}", "status": "added", "patch": "{patch}", "changes": 1}}"#)
        })
        .collect();
    format!(
        r#"{{"status": "ahead", "files": [{}], "merge_base_commit": {{"sha": "{}"}}}}"#,
        rows.join(", "),
        "f".repeat(40)
    )
}

fn open_pr(base: &str) -> PullRequest {
    let mut pr = opened(URL.parse().expect("a PR link"), HEAD);
    pr.base = base.into();
    pr.base_sha = Some(commit_id(&"b".repeat(40)));
    pr
}

mod reads {
    use super::*;

    /// GitHub's refusal of a call once a login's hourly limit is used up, as `gh` prints it.
    const LIMITED: &str = "gh: API rate limit already exceeded for user ID 1.";

    /// A ruleset guards a branch not made yet; a protection one that is; a branch GitHub doesn't hold and no ruleset
    /// names is free. Where GitHub tells no rulesets, the branch itself says whether it is guarded, and one that it does not
    /// hold is free in a private repository alone, whose plan may have none. Break: read the protection alone, take its 404
    /// for a refusal, or go by the words of a 403.
    #[test]
    fn a_ruleset_or_a_protection_guards_a_branch() {
        let o_r = repo("o/r");
        let ruled = ScriptedGh::new(&[Answer::ok(r#"[{"type": "update"}]"#)]);
        assert!(ruled.gh().guarded(&o_r, "new").expect("the rules"));
        let protected =
            ScriptedGh::new(&[Answer::ok("[]"), Answer::ok(r#"{"protected": true}"#)]);
        assert!(protected.gh().guarded(&o_r, "release").expect("the branch"));
        let free = ScriptedGh::new(&[
            Answer::ok("[]"),
            Answer::failed("gh: Not Found (HTTP 404)"),
        ]);
        assert!(!free.gh().guarded(&o_r, "fix").expect("no branch"));
        let refusal = |why: &str| Answer::failed(format!("gh: {why} (HTTP 403)"));
        let missing = || Answer::failed("gh: Not Found (HTTP 404)");
        // Whatever GitHub writes, the branch tells whether it is guarded.
        for why in ["Upgrade to GitHub Pro", "This plan has no rulesets"] {
            for protected in [true, false] {
                let branch = Answer::ok(format!(r#"{{"protected": {protected}}}"#));
                let untold = ScriptedGh::new(&[refusal(why), branch]);
                assert_eq!(untold.gh().guarded(&o_r, "fix").expect(why), protected);
            }
            for private in [true, false] {
                let seen = Answer::ok(format!(r#"{{"private": {private}}}"#));
                let new = ScriptedGh::new(&[refusal(why), missing(), seen]);
                let guarded = new.gh().guarded(&o_r, "new");
                assert_eq!(guarded.ok(), private.then_some(false), "{why}");
            }
        }
    }

    /// GraphQL and REST have a limit each, so the other one goes on. Break: ask GitHub at each call, or pause both.
    #[test]
    fn a_refusal_for_the_rate_limit_pauses_its_quota_alone() {
        let script = ScriptedGh::new(&[
            Answer::failed(LIMITED),
            Answer::ok(r#"{"default_branch": "main"}"#),
        ]);
        let gh = script.gh();
        let pr = [URL.parse().expect("a PR link")];

        let refused = gh.heads(&pr).expect_err("a refusal");
        assert!(refused.to_string().contains(LIMITED), "{refused}");
        let paused = gh.heads(&pr).expect_err("a pause");

        assert!(matches!(paused, GitHubError::Paused { .. }), "{paused}");
        assert!(!paused.answered(), "a pause is no answer of GitHub's");
        assert_eq!(
            gh.repo_default_branch(&repo("o/r"))
                .expect("the REST API's answer"),
            "main"
        );
        assert_eq!(script.calls().len(), 2);
    }

    /// Break: keep the pause for good.
    #[test]
    fn github_is_asked_again_once_the_pause_is_over() {
        let script =
            ScriptedGh::new(&[Answer::failed(LIMITED), Answer::ok(r#"{"data": {}}"#)]);
        let gh = script.gh().with_pause(Duration::ZERO);
        let pr = [URL.parse().expect("a PR link")];

        gh.heads(&pr).expect_err("a refusal");

        assert_eq!(
            gh.heads(&pr)
                .and_then(Answers::whole)
                .expect("an answer")
                .len(),
            0
        );
    }

    /// Break: pause on each failure, and one repository GitHub does not show stops every read.
    #[test]
    fn another_failure_pauses_nothing() {
        let script = ScriptedGh::new(&[
            Answer::failed("gh: Not Found (HTTP 404)"),
            Answer::ok(r#"{"default_branch": "main"}"#),
        ]);
        let gh = script.gh();
        gh.repo_default_branch(&repo("o/gone"))
            .expect_err("a failure");
        assert_eq!(
            gh.repo_default_branch(&repo("o/r")).expect("an answer"),
            "main"
        );
    }

    #[test]
    fn a_search_hit_reads_github_s_z_times() {
        let answer = r#"[{"url": "https://github.com/o/r/pull/1", "title": "t", "author": {"login": "a"}, "authorAssociation": "NONE",
            "createdAt": "2026-11-02T16:00:00Z", "updatedAt": "2026-11-03T08:30:00Z", "labels": [], "assignees": [],
            "isDraft": false}]"#;
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let hits = script
            .gh()
            .search(SearchKind::Prs, &["o"], &[])
            .expect("the hits");
        let at = |text: &str| text.parse::<At>().expect("an At");
        assert_eq!(
            (hits[0].created_at, hits[0].updated_at),
            (
                at("2026-11-02T16:00:00+00:00"),
                at("2026-11-03T08:30:00+00:00")
            )
        );
    }

    #[test]
    fn a_commits_parents_come_first_parent_first() {
        let script = ScriptedGh::new(&[Answer::ok(format!(
            r#"{{"sha": "{HEAD}", "tree": {{"sha": "{MERGE}"}}, "parents": [{{"sha": "{}"}}, {{"sha": "{}"}}]}}"#,
            "a".repeat(40),
            "b".repeat(40)
        ))]);
        assert_eq!(
            script
                .gh()
                .parents(&repo("o/r"), &sha(HEAD))
                .expect("the parents"),
            [sha(&"a".repeat(40)), sha(&"b".repeat(40))]
        );
        assert!(script.calls()[0].contains(&format!("repos/o/r/git/commits/{HEAD}")));
    }

    /// Break: any compare GitHub answers read as contained, and a pin that is not on main passes for one that is.
    #[test]
    fn a_head_contains_a_commit_only_where_it_lacks_none_of_its_history() {
        for (status, held) in [
            ("ahead", true),
            ("identical", true),
            ("behind", false),
            ("diverged", false),
        ] {
            let script =
                ScriptedGh::new(&[Answer::ok(format!(r#"{{"status": "{status}"}}"#))]);
            let contains = script
                .gh()
                .contains(&repo("o/r"), &sha(MERGE), "main")
                .expect("an answer");
            assert_eq!(contains, held, "{status}");
        }
    }

    /// Break: count the commits of the base that the head lacks.
    #[test]
    fn a_head_is_ahead_by_the_commits_its_base_lacks() {
        let answer = r#"{"status": "diverged", "ahead_by": 12, "behind_by": 3}"#;
        let script = ScriptedGh::new(&[Answer::ok(answer)]);

        let ahead = script.gh().ahead(&repo("o/r"), &sha(MERGE), "main");

        assert_eq!(ahead.expect("an answer"), 12);
        assert!(script.calls()[0].contains(&format!("repos/o/r/compare/{MERGE}...main")));
    }

    /// Break: ask for the open ones alone, and one that merged is never seen.
    #[test]
    fn an_account_s_pull_requests_come_in_any_state_with_their_paths() {
        let answer = format!(
            r#"[{{"createdAt": "2026-12-01T08:00:00Z", "files": [{{"path": "a", "additions": 1}}, {{"path": "b/c"}}],
                "headRefOid": "{HEAD}", "mergedAt": "2026-12-02T08:00:00Z", "state": "MERGED",
                "url": "https://github.com/o/r/pull/7"}}]"#
        );
        let script = ScriptedGh::new(&[Answer::ok(answer.replace('\n', " "))]);

        let opened = script
            .gh()
            .opened_by(&repo("o/r"), "app/dependabot")
            .expect("a list");

        let time = |day: u8| format!("2026-12-0{day}T08:00:00Z").parse().expect("a time");
        let wanted = Opened {
            pr: "https://github.com/o/r/pull/7".parse().expect("a link"),
            head: sha(HEAD),
            state: PrState::Merged,
            opened: time(1),
            merged: Some(time(2)),
            paths: vec!["a".to_owned(), "b/c".to_owned()],
        };
        assert_eq!(opened, [wanted]);
        assert!(
            script.calls()[0]
                .join(" ")
                .contains("--state all --author app/dependabot"),
            "{:?}",
            script.calls()
        );
    }

    #[test]
    fn a_compare_keeps_each_files_patch_and_old_path() {
        let answer = format!(
            r#"{{"status": "ahead", "merge_base_commit": {{"sha": "{}"}}, "files": [{{"filename": "b.py", "status": "renamed", "previous_filename": "a.py", "sha": "{}", "patch": "@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file", "changes": 2}}, {{"filename": "logo.png", "status": "added", "sha": null, "changes": 0}}, {{"filename": "run.sh", "status": "modified", "sha": "", "changes": 0}}]}}"#,
            "f".repeat(40),
            "b".repeat(40)
        )
        .replace('\n', "\\n");
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let found = script
            .gh()
            .compare(&repo("o/r"), "main", HEAD)
            .expect("a compare");
        let files = vec![
            FileDiff {
                filename: "b.py".into(),
                status: "renamed".into(),
                previous_filename: Some("a.py".into()),
                blob: Some("b".repeat(40)),
                patch: Some("@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file".into()),
                changes: 2,
            },
            FileDiff {
                filename: "logo.png".into(),
                status: "added".into(),
                previous_filename: None,
                blob: None,
                patch: None,
                changes: 0,
            },
            // As GitHub tells of a file whose mode alone changes.
            FileDiff {
                filename: "run.sh".into(),
                status: "modified".into(),
                previous_filename: None,
                blob: None,
                patch: None,
                changes: 0,
            },
        ];
        assert_eq!(
            found,
            Compare {
                files,
                merge_base: "f".repeat(40)
            }
        );
    }

    #[test]
    fn a_file_diffs_bytes_are_the_lengths_of_its_strings_patch_and_all() {
        // Break: count the fixed fields, or leave the patch out — the patch is most of what a daemon keeps resident.
        let renamed = FileDiff {
            filename: "b.py".into(),                // 4
            status: "renamed".into(),               // 7
            previous_filename: Some("a.py".into()), // 4
            blob: Some("b".repeat(40)),             // 40
            patch: Some("-a\n+b".into()),           // 5
            changes: 2,                             // fixed, not counted
        };
        assert_eq!(renamed.diff_bytes(), 4 + 7 + 4 + 40 + 5);
        let added = FileDiff {
            filename: "logo.png".into(), // 8
            status: "added".into(),      // 5
            previous_filename: None,
            blob: None,
            patch: None,
            changes: 0,
        };
        assert_eq!(added.diff_bytes(), 8 + 5);
    }

    #[test]
    fn a_compare_at_githubs_cap_is_an_error() {
        let files: Vec<(String, &str)> = (0..300)
            .map(|n| (format!("{n}.py"), "@@ -0,0 +1 @@\\n+x"))
            .collect();
        let script = ScriptedGh::new(&[Answer::ok(compare_answer(&files))]);
        let found = script.gh().compare(&repo("o/r"), "main", HEAD);
        assert!(
            matches!(
                found,
                Err(GitHubError::Capped {
                    listed: 300,
                    cap: 300,
                    ..
                })
            ),
            "{found:?}"
        );
    }
}

/// An open PR's files: one compare of its base branch with the head, or its own list where the compare reaches
/// GitHub's 300-file cap.
mod changed_files {
    use super::*;

    fn capped() -> String {
        let files: Vec<(String, &str)> = (0..300)
            .map(|n| (format!("{n}.py"), "@@ -0,0 +1 @@\\n+x"))
            .collect();
        compare_answer(&files)
    }

    fn listed(count: usize) -> String {
        let mut rows: Vec<String> = (0..count - 1)
            .map(|n| {
                format!(r#"{{"filename": "{n}.py", "status": "added", "changes": 1}}"#)
            })
            .collect();
        rows.push(r#"{"filename": "new.py", "status": "renamed", "previous_filename": "old.py", "changes": 0}"#.into());
        format!("[{}]", rows.join(", "))
    }

    /// GitHub's PR 7 with `head`.
    fn headed(head: &str) -> String {
        format!(
            r#"{{"title": "t", "body": null, "head": {{"sha": "{head}"}}, "base": {{"ref": "main"}}}}"#
        )
    }

    /// Break: the capped compare's 300 files taken as the PR's, or its cap read as an error.
    #[test]
    fn a_pr_past_githubs_compare_cap_lists_every_file() {
        let script = ScriptedGh::new(&[
            Answer::ok(capped()),
            Answer::ok(listed(450)),
            Answer::ok(headed(HEAD)),
        ]);
        let files = script
            .gh()
            .changed_files(&open_pr("main"))
            .expect("the files");
        assert_eq!(files.len(), 451, "450 paths and the old path of a rename");
        assert!(
            files.contains(&"448.py".to_owned()) && files.contains(&"old.py".to_owned())
        );
        let calls = script.calls();
        assert!(calls[1].contains(&"repos/o/r/pulls/7/files?per_page=100".to_owned()));
        assert!(calls[1].contains(&"--paginate".to_owned()));
        assert!(calls[2].contains(&"repos/o/r/pulls/7".to_owned()));
    }

    /// The PR's list is read while GitHub holds the same head on both sides of it. Break: the head read dropped, and a
    /// push during the read hands the gate a list of another commit.
    #[test]
    fn a_head_that_moves_during_the_read_is_an_error() {
        let now = "d".repeat(40);
        let script = ScriptedGh::new(&[
            Answer::ok(capped()),
            Answer::ok(listed(450)),
            Answer::ok(headed(&now)),
        ]);
        let found = script.gh().changed_files(&open_pr("main"));
        assert!(
            matches!(&found, Err(GitHubError::Moved { head, now: moved, .. }) if head.as_str() == HEAD && *moved == commit_id(&now)),
            "{found:?}"
        );
    }

    /// GitHub's PR list stops at 3000 files. Break: a list at its own cap taken as whole.
    #[test]
    fn a_pr_list_at_its_own_cap_is_an_error() {
        let script = ScriptedGh::new(&[Answer::ok(capped()), Answer::ok(listed(3000))]);
        let found = script.gh().changed_files(&open_pr("main"));
        assert!(
            matches!(found, Err(GitHubError::Capped { cap: 3000, .. })),
            "{found:?}"
        );
    }

    /// Break: the merged list's count check dropped.
    #[test]
    fn a_merged_list_short_of_its_count_is_an_error() {
        let mut pr = open_pr("main");
        (pr.state, pr.changed_count) = (PrState::Merged, 3);
        let script = ScriptedGh::new(&[Answer::ok(listed(2))]);
        let found = script.gh().changed_files(&pr);
        assert!(
            matches!(
                found,
                Err(GitHubError::Miscounted {
                    counted: 3,
                    listed: 2,
                    ..
                })
            ),
            "{found:?}"
        );
    }

    /// Two entries of a list that GitHub gave: a file that only moved has no patch. Breaks: name a field otherwise than
    /// GitHub does; or ask a patch of each file.
    #[test]
    fn a_requests_files_read_as_github_lists_them() {
        let list = include_str!("fixtures/files.json");
        let script = ScriptedGh::new(&[Answer::ok(list)]);
        let files = script
            .gh()
            .pr_files(&URL.parse().expect("a PR link"))
            .expect("the files");
        let [moved, changed] = &files[..] else {
            panic!("{files:?}");
        };
        assert_eq!(moved.status, "renamed");
        assert_eq!(
            moved.filename,
            "crates/co-callers/tests/callers/sandbox/making.rs"
        );
        assert_eq!(
            moved.previous_filename.as_deref(),
            Some("crates/co-callers/tests/callers/making.rs")
        );
        assert_eq!((moved.changes, &moved.patch), (0, &None));
        assert_eq!(changed.status, "modified");
        assert_eq!((changed.changes, &changed.previous_filename), (2, &None));
        assert!(changed.blob.is_some());
        let patch = changed.patch.as_deref().unwrap_or_default();
        assert!(patch.starts_with("@@ -34,6 +34,7 @@"), "{patch}");
    }

    /// What GitHub answered of two commits and of a request's text, each cut to some of its fields: `gh api
    /// repos/<repo>/compare/<base>...<head>` with the first two files, and `gh api repos/<repo>/issues/<n>`. Break: read
    /// one of the fields by another name than GitHub's.
    #[test]
    fn a_compare_and_a_requests_text_read_as_github_gives_them() {
        let compared = include_str!("fixtures/compared.json");
        let script = ScriptedGh::new(&[Answer::ok(compared)]);
        let found = script.gh().compare(&repo("o/r"), "main", HEAD);
        let Compare { files, merge_base } = found.expect("a compare");
        assert_eq!(merge_base, "b1ff5d7b4271304629526fcc416ce58180a59495");
        let files: Vec<_> = files
            .iter()
            .map(|file| (file.filename.as_str(), file.status.as_str(), file.changes))
            .collect();
        assert_eq!(
            files,
            [
                ("crates/co-adapters/Cargo.toml", "modified", 3),
                ("crates/co-callers/Cargo.toml", "modified", 1)
            ]
        );

        let issue = include_str!("fixtures/issue.json");
        let script = ScriptedGh::new(&[Answer::ok(issue)]);
        let url = URL.parse().expect("a PR link");
        let text = script.gh().issue_text(&url).expect("the text");
        assert_eq!(text.opened.to_string(), "2026-12-29T15:35:11+00:00");
        let body = text.body.unwrap_or_default();
        assert!(body.contains("\n\n**Changes**\n- "), "{body}");
    }

    /// The watcher asks for an open PR's files every minute: one read per base and head. Break: the kept list
    /// dropped, or kept past a new head.
    #[test]
    fn an_open_prs_files_are_read_once_per_base_and_head() {
        let one = compare_answer(&[("a.py".into(), "@@ -0,0 +1 @@\\n+x")]);
        let script = ScriptedGh::new(&[Answer::ok(one)]);
        let gh = script.gh();
        gh.changed_files(&open_pr("main")).expect("the files");
        gh.changed_files(&open_pr("main")).expect("the files");
        assert_eq!(script.calls().len(), 1);
        let mut moved = open_pr("main");
        moved.head_sha = commit_id(&"e".repeat(40));
        gh.changed_files(&moved).expect("the files");
        assert_eq!(script.calls().len(), 2);
    }
}

/// The answer is one that `gh pr view` gave, with other names. Breaks: leave the field out of what is read; or call
/// a draft that closed unready.
#[test]
fn a_draft_is_unready_while_it_is_open() {
    let unready = |draft: bool, state: &str| {
        let answer = format!(
            r#"{{"author":{{"is_bot":true,"login":"app/ada"}},"baseRefName":"main","baseRefOid":"{HEAD}","changedFiles":28,
            "headRefName":"menu","headRefOid":"{HEAD}","isDraft":{draft},"state":"{state}","url":"{URL}"}}"#
        );
        let script = ScriptedGh::new(&[Answer::ok(&answer)]);
        let read = script.gh().pull_request(Some(URL), None, Path::new("."));
        read.expect("a request").unready()
    };
    let answers = [(true, "OPEN"), (true, "CLOSED"), (false, "OPEN")]
        .map(|(draft, state)| unready(draft, state));
    assert_eq!(answers, [true, false, false]);
}

/// Every call gets its deadline. Break: `within` waiting with no timeout, and a hung `gh` holds the caller.
#[test]
fn a_hung_call_ends_at_its_deadline() {
    let script = ScriptedGh::new(&[Answer::hung(30)]);
    let started = Instant::now();
    let found = script
        .gh()
        .with_deadline(Duration::from_millis(300))
        .parents(&repo("o/r"), &sha(HEAD));
    assert!(
        matches!(
            found,
            Err(GitHubError::Run {
                source: RunError::Timeout { .. },
                ..
            })
        ),
        "{found:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
}

/// Break: a failing call read as an empty answer.
#[test]
fn a_failing_call_is_an_error_with_its_stderr() {
    let script = ScriptedGh::new(&[Answer::failed("HTTP 502")]);
    let found = script.gh().parents(&repo("o/r"), &sha(HEAD));
    assert!(
        matches!(&found, Err(GitHubError::Failed { stderr, .. }) if stderr.contains("HTTP 502")),
        "{found:?}"
    );
}

/// Breaks: read `gh`'s own exit code for a missing login as any other failure, or any other one, or no `gh`, for it.
#[test]
fn a_machine_that_nobody_signed_in_is_told_from_a_call_that_fails() {
    let script = ScriptedGh::new(&[
        Answer {
            code: 4,
            ..Answer::failed("To get started with GitHub CLI, please run:  gh auth login")
        },
        Answer::failed("HTTP 502"),
    ]);
    let found = [(); 2].map(|()| script.gh().parents(&repo("o/r"), &sha(HEAD)));
    let nobody = found.map(|found| found.is_err_and(|error| error.nobody_signed_in()));
    assert_eq!(nobody, [true, false]);
}

/// GitHub's own words of a head, each list over all its pages. Breaks: read the first page alone; take a rule without
/// checks for a refusal; or keep a branch's `/` in the query.
#[test]
fn a_head_s_record_is_read_from_its_branch_its_rules_and_its_checks() {
    let zeros = "0".repeat(40);
    let pull = format!(
        r#"{{"head":{{"sha":"{HEAD}","ref":"feat/deal","repo":{{"full_name":"acme/site"}}}},"base":{{"ref":"main"}},"auto_merge":null}}"#
    );
    let moved = |kind: &str, by: &str, before: &str, after: &str| {
        format!(
            r#"{{"activity_type":"{kind}","actor":{by},"before":"{before}","after":"{after}"}}"#
        )
    };
    let app = r#"{"login":"acme-agent[bot]","type":"Bot","id":7}"#;
    let pushes = format!(
        "[{},{}]",
        moved("force_push", "null", MERGE, HEAD),
        moved("branch_creation", app, &zeros, MERGE)
    );
    let rules = r#"[{"type":"deletion"},{"type":"required_status_checks","parameters":{"required_status_checks":
        [{"context":"tests","integration_id":15}]}}]"#;
    let run = |name: &str, end: &str| {
        format!(
            r#"{{"check_runs":[{{"name":"{name}","app":{{"id":15}},"conclusion":{end}}}]}}"#
        )
    };
    let runs = format!("{}{}", run("tests", r#""success""#), run("lints", "null"));
    let script = ScriptedGh::new(&[pull, pushes, rules.to_owned(), runs].map(Answer::ok));
    let pr = "https://github.com/acme/site/pull/12"
        .parse()
        .expect("a PR link");
    let record = script.gh().head_record(&pr).expect("the record");
    assert!(record.own && !record.by_itself);
    assert_eq!(record.head, commit_id(HEAD));
    let kinds: Vec<PushKind> = record.pushes.iter().map(|push| push.kind).collect();
    assert_eq!(kinds, [PushKind::Moved, PushKind::BranchCreation]);
    assert!(record.pushes[0].by.is_none());
    assert_eq!(record.pushes[1].before, commit_id(&zeros));
    assert_eq!(
        (record.required.len(), record.required[0].app),
        (1, Some(15))
    );
    let ends: Vec<_> = record
        .runs
        .iter()
        .map(|run| (&*run.name, run.conclusion.clone()))
        .collect();
    assert_eq!(
        ends,
        [("tests", Some(Conclusion::Success)), ("lints", None)]
    );
    let asked = script.calls()[1].join(" ");
    assert!(
        asked.contains("activity?ref=refs%2Fheads%2Ffeat%2Fdeal"),
        "{asked}"
    );
}

/// GitHub writes its times with a `Z` and co keeps them as `At`, which writes `+00:00`.
mod times {
    use super::*;
    use co_core::PullRequestRef;
    use co_github::{
        Login,
        MergedAs,
        Note,
        Settlement,
        Title,
    };

    fn at(text: &str) -> At {
        text.parse().expect("co's form of a time")
    }

    /// Break: GraphQL's `mergedAt` read in co's own form, which refuses the `Z`.
    #[test]
    fn a_merged_prs_settlement_holds_githubs_merge_time() {
        let answer = format!(
            r#"{{"data": {{"p0": {{"pullRequest": {{"state": "MERGED", "title": "Keep a deal", "author": {{"login": "passer-by", "__typename": "User"}}, "authorAssociation": "NONE", "mergedAt": "2026-12-03T08:00:00Z", "mergedBy": {{"login": "{OWNER_LOGIN}"}}, "closedAt": "2026-12-03T08:00:00Z", "baseRefName": "main", "headRefName": "t1", "isCrossRepository": true, "headRefOid": "{HEAD}", "changedFiles": 3, "additions": 10, "deletions": 2, "mergeCommit": {{"oid": "{MERGE}"}}}}}}}}}}"#
        );
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let prs: [PullRequestRef; 1] = [URL.parse().expect("a PR link")];
        let found = script
            .gh()
            .settlements(&prs)
            .and_then(Answers::whole)
            .expect("the settlements");
        assert_eq!(
            found.get(&prs[0]),
            Some(&Settlement {
                state: PrState::Merged,
                title: Title {
                    text: "Keep a deal".into(),
                    outside: true,
                },
                at: Some(at("2026-12-03T08:00:00+00:00")),
                by: OWNER_LOGIN.to_owned(),
                base: "main".to_owned(),
                branch: "t1".into(),
                fork: true,
                head: commit_id(HEAD),
                size: Some(Size {
                    files: 3,
                    added: 10,
                    removed: 2,
                }),
                commit: Some(commit_id(MERGE)),
            })
        );
    }

    /// Break: read `mergedAt` in co's own form; the merged one then spoils the answer for the open one too.
    #[test]
    fn a_merged_pr_beside_an_open_one_tells_when_it_merged() {
        let one = |state: &str, merged: &str| {
            format!(
                r#"{{"pullRequest": {{"opinions": {{"nodes": []}}, "mergeStateStatus": "UNKNOWN", "reviewDecision": null, "canBeRebased": false, "state": "{state}", "baseRefName": "main", "baseRef": null, "autoMergeRequest": null, {merged}, "baseRepository": {{"defaultBranchRef": {{"name": "main"}}, "rebaseMergeAllowed": true, "mergeCommitAllowed": true, "squashMergeAllowed": true}}}}}}"#
            )
        };
        let merged = format!(
            r#""mergedAt": "2026-12-03T08:00:00Z", "mergeCommit": {{"oid": "{MERGE}"}}"#
        );
        let answer = format!(
            r#"{{"data": {{"p0": {}, "p1": {}}}}}"#,
            one("MERGED", &merged),
            one("OPEN", r#""mergedAt": null, "mergeCommit": null"#),
        );
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let prs: [PullRequestRef; 2] =
            [URL, &format!("{URL}0")].map(|url| url.parse().expect("a PR link"));
        let states = script
            .gh()
            .merge_states(&prs)
            .and_then(Answers::whole)
            .expect("the merge states");
        let landed = prs.map(|pr| states[&pr].landed.clone());
        let merge = MergedAs {
            at: at("2026-12-03T08:00:00+00:00"),
            commit: commit_id(MERGE),
        };
        assert_eq!(landed, [Some(merge), None]);
    }

    /// The owner's unsigned notes are the company's only before the App took every write. Break: `APP_SINCE` a day
    /// later.
    #[test]
    fn the_owners_unsigned_note_is_ours_only_before_the_app() {
        let note = |when: &str| Note {
            author: Login::from(OWNER_LOGIN),
            at: at(when),
            edited: None,
            url: URL.into(),
            bot: false,
            says: true,
            agent: false,
            member: true,
            commit: false,
            text: "Looks fine".into(),
        };
        assert!(note("2026-10-31T23:59:59+00:00").ours());
        assert!(!note("2026-11-01T00:00:00+00:00").ours());
    }
}

/// `Gh::built` reads GitHub's signed record of what built a program.
mod built {
    use super::*;

    /// Breaks: leave out the signer, the branch or the commit, name the signer by `--signer-workflow`, which takes the
    /// beginning of a name too, or take a refusal for a yes.
    #[test]
    fn a_program_is_proven_by_its_workflow_on_main_and_its_commit() {
        let commit = Commit {
            repo: "o/r".parse().expect("a repository"),
            rev: "0123456789".repeat(4).parse().expect("a commit"),
        };
        let refused = Answer::failed("Error: verifying with issuer \"sigstore.dev\"");
        let script = ScriptedGh::new(&[Answer::ok(""), refused]);
        let gh = script.gh();
        let built = || {
            gh.built(
                Path::new("/a/program"),
                &commit,
                ".github/workflows/release.yml",
            )
        };
        built().expect("a record");
        assert!(built().is_err());
        let signer =
            "https://github.com/o/r/.github/workflows/release.yml@refs/heads/main";
        let asked = [
            "attestation",
            "verify",
            "/a/program",
            "--repo",
            "o/r",
            "--cert-identity",
            signer,
            "--source-ref",
            "refs/heads/main",
            "--source-digest",
            commit.rev.as_str(),
            "--deny-self-hosted-runners",
        ];
        assert_eq!(script.calls()[0], asked);
    }
}

/// `Gh::published` answers no only for a repository GitHub showed: a row that waits for one it hides would wait unheard.
mod published {
    use super::*;

    fn read(answer: &str) -> (ScriptedGh, Result<bool, GitHubError>) {
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let release = "release:o/r@v1.2".parse().expect("a release");
        let found = script.gh().published(&release);
        (script, found)
    }

    /// Break: take a draft for a release that is out, or the missing one.
    #[test]
    fn a_release_is_out_once_it_is_no_draft() {
        let answers = [
            (r#"{"isDraft": false}"#, true),
            (r#"{"isDraft": true}"#, false),
            ("null", false),
        ];
        for (release, out) in answers {
            let (script, found) = read(&format!(
                r#"{{"data": {{"repository": {{"release": {release}}}}}}}"#
            ));
            assert_eq!(found.expect("an answer"), out, "{release}");
            let call = &script.calls()[0];
            for field in ["owner=o", "name=r", "tag=v1.2"] {
                assert!(call.contains(&field.to_owned()), "{call:?}");
            }
        }
    }

    /// Break: read a repository GitHub does not show as one without the release.
    #[test]
    fn a_repository_github_does_not_show_raises() {
        let (_script, found) = read(r#"{"data": {"repository": null}}"#);
        assert!(
            matches!(found, Err(GitHubError::Unreadable { .. })),
            "{found:?}"
        );
    }
}

/// `Gh::file_text` answers no file only for a commit it read: a note whose source it calls gone is judged again.
mod file_text {
    use super::*;

    fn read(answer: &str) -> (ScriptedGh, Result<Option<String>, GitHubError>) {
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        let found = script.gh().file_text(&repo("o/r"), "docs/a b.md", "HEAD");
        (script, found)
    }

    #[test]
    fn a_file_is_asked_beside_its_commit() {
        let (script, found) = read(&format!(
            r#"{{"data": {{"repository": {{"commit": {{"oid": "{HEAD}"}}, "file": {{"text": "one\ntwo\n"}}}}}}}}"#
        ));
        assert_eq!(found.expect("the text"), Some("one\ntwo\n".to_owned()));
        let call = &script.calls()[0];
        for field in ["owner=o", "name=r", "ref=HEAD", "file=HEAD:docs/a b.md"] {
            assert!(call.contains(&field.to_owned()), "{call:?}");
        }
    }

    /// Break: the commit not looked at, and a ref GitHub cannot resolve reads as a file that is gone.
    #[test]
    fn a_commit_or_repository_github_does_not_show_raises() {
        let (_script, found) =
            read(r#"{"data": {"repository": {"commit": null, "file": null}}}"#);
        assert!(matches!(found, Err(GitHubError::NoRef { .. })), "{found:?}");
        let (_script, found) = read(r#"{"data": {"repository": null}}"#);
        assert!(
            matches!(found, Err(GitHubError::Unreadable { .. })),
            "{found:?}"
        );
    }

    /// Break: a text GitHub withholds read as no file.
    #[test]
    fn a_folder_or_a_binary_file_raises() {
        for file in ["{}", r#"{"text": null}"#] {
            let (_script, found) = read(&format!(
                r#"{{"data": {{"repository": {{"commit": {{"oid": "{HEAD}"}}, "file": {file}}}}}}}"#
            ));
            assert!(
                matches!(found, Err(GitHubError::NoText { .. })),
                "{found:?}"
            );
        }
    }

    /// The answer is GitHub's own to this query about `octocat/Hello-World`, whose head has no `no/such.file`. Breaks: ask
    /// for each file on its own; hand a file's text on under another's path; or take a file that the answer leaves out
    /// for one that is not there.
    #[test]
    fn many_files_are_asked_in_one_call() {
        let told = r#"{"data":{"repository":{"commit":{"oid":"7fd1a60b01f91b314f59955a4e4d4e80d8edf11d"},"file":{"text":"Hello World!\n"},"file1":null}}}"#;
        let script = ScriptedGh::new(&[Answer::ok(told), Answer::ok(told)]);
        let texts = |paths: &[&str]| {
            script
                .gh()
                .file_texts(&repo("octocat/Hello-World"), paths, "HEAD")
        };
        let two = texts(&["README", "no/such.file"]).expect("the texts");
        assert_eq!(script.calls().len(), 1);
        assert_eq!(two["README"].as_deref(), Some("Hello World!\n"));
        assert_eq!(two["no/such.file"], None);
        let short = texts(&["README", "no/such.file", "a third"]);
        assert!(matches!(short, Err(GitHubError::Shape { .. })), "{short:?}");
    }

    /// Break: keep the texts of one query alone.
    #[test]
    fn files_past_one_query_are_all_told() {
        let mut files = r#""file":{"text":"a"}"#.to_owned();
        for n in 1..50 {
            files.push_str(&format!(r#","file{n}":{{"text":"a"}}"#));
        }
        let commit = "7".repeat(40);
        let told = format!(
            r#"{{"data":{{"repository":{{"commit":{{"oid":"{commit}"}},{files}}}}}}}"#
        );
        let script = ScriptedGh::new(&[Answer::ok(told)]);
        let paths: Vec<String> = (0..100).map(|n| format!("src/{n}.rs")).collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let texts = script.gh().file_texts(&repo("acme/r"), &paths, "HEAD");
        assert_eq!(texts.expect("the texts").len(), 100);
    }
}

/// A call GitHub refused because it holds no such thing is an answer; an outage, a spent rate limit or a call that ran
/// out of time is none. Break: any one status moved to the other side.
#[test]
fn only_a_thing_github_does_not_hold_is_an_answer_among_the_refusals() {
    let failed = |stderr: &str| GitHubError::Failed {
        command: "gh api".into(),
        stderr: stderr.into(),
    };
    for (stderr, answered) in [
        ("gh: Not Found (HTTP 404)", true),
        ("gh: Gone (HTTP 410)", true),
        ("gh: No commit found for SHA (HTTP 422)", true),
        ("gh: Bad Gateway (HTTP 502)", false),
        ("gh: API rate limit exceeded (HTTP 403)", false),
        ("error connecting to api.github.com", false),
    ] {
        assert_eq!(failed(stderr).answered(), answered, "{stderr}");
    }
}

/// Break: hand on the lines of a patch that holds fewer than GitHub counts.
#[test]
fn a_files_lines_are_told_only_where_its_patch_holds_them_all() {
    let mut file = FileDiff {
        filename: "docs/a.md".into(),
        status: "modified".into(),
        previous_filename: None,
        blob: None,
        patch: Some("@@ -1,2 +1,2 @@ a title\n same\n-one\r\n+--two\n\\ No newline at end of file".into()),
        changes: 2,
    };
    assert_eq!(Changed::from(&file).lines, Some(vec!["one\r", "--two"]));
    file.changes = 3;
    assert_eq!(Changed::from(&file).lines, None);
    file.patch = None;
    assert_eq!(Changed::from(&file).lines, None);
}
