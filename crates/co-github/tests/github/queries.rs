//! GitHub's batched and listed answers, read through a `gh` that prints recorded answers: a PR GitHub cannot resolve
//! drops alone, a fork's branch heads no stack, and names and texts keep every character.

use co_fixtures::{
    github::{
        BOT_LOGIN,
        OWNER_LOGIN,
    },
    tasks::commit_id,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::Path,
    slice,
    time::Duration,
};

use co_core::{
    At,
    Clock as _,
    PrState,
    PullRequestRef,
    Sha,
    SystemClock,
};
use co_fixtures::{
    Program as _,
    github::{
        Answer,
        SIGNED_OFF,
        ScriptedGh,
        ci_at,
        opened,
    },
};
use co_github::{
    Answers,
    Asked,
    Association,
    AtLine,
    Base,
    ByPr,
    Carrier,
    CheckStands,
    Ci,
    Gh,
    GitHub,
    GitHubError,
    GitHubReview,
    Head,
    Landed,
    Login,
    MOST_KNOWN,
    MainRow,
    MergeStatus,
    Merged,
    Note,
    Outcome,
    PostId,
    PullRequest,
    RequiredChecks,
    ReviewDecision,
    ReviewState,
    RollupState,
    Size,
    Spoken,
    Tips,
};
use tempfile::TempDir;

use crate::{
    repo,
    sha,
};

const READABLE: &str = "https://github.com/acme/tools/pull/114";
const HIDDEN: &str = "https://github.com/acme/site/pull/7";
const HEAD: &str = "cccccccccccccccccccccccccccccccccccccccc";
const OLD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The line breaks of Unicode other than `\n`.
const BREAKS: [&str; 3] = ["\u{2028}", "\u{2029}", "\u{85}"];
const UNRESOLVED: &str = "Could not resolve to a Repository";

fn reference(url: &str) -> PullRequestRef {
    url.parse().expect("a PR link")
}

/// What `gh api graphql` prints when a field of the batch cannot be resolved: the answer, and exit 1.
fn unresolved(stdout: String) -> Answer {
    Answer {
        stdout,
        stderr: UNRESOLVED.into(),
        code: 1,
        hang: None,
    }
}

/// An open PR of READABLE at HEAD on `main`, with the count GitHub gives.
fn at_head(count: u64) -> PullRequest {
    let mut pr = opened(reference(READABLE), HEAD);
    (pr.base, pr.base_sha, pr.changed_count) =
        ("main".into(), Some(commit_id(&"b".repeat(40))), count);
    pr
}

fn merged(count: u64) -> PullRequest {
    PullRequest {
        state: PrState::Merged,
        ..at_head(count)
    }
}

/// A name in a JSON string.
fn quoted(name: &str) -> String {
    name.replace('\n', "\\n")
}

/// GitHub's list of files, each a path and the old path of a rename.
fn listed(entries: &[(&str, Option<&str>)]) -> String {
    let rows: Vec<String> = entries
        .iter()
        .map(|(name, old)| {
            let (status, old) = old.map_or(("modified", String::new()), |old| {
                ("renamed", format!(r#""previous_filename": "{old}", "#))
            });
            format!(
                r#"{{"filename": "{}", {old}"status": "{status}", "patch": "@@ -1 +1 @@\n-a\n+b", "changes": 2}}"#,
                quoted(name)
            )
        })
        .collect();
    format!("[{}]", rows.join(", "))
}

/// GitHub's compare over the files of `entries`.
fn compared(entries: &[(&str, Option<&str>)]) -> String {
    format!(
        r#"{{"status": "ahead", "files": {}, "merge_base_commit": {{"sha": "{}"}}}}"#,
        listed(entries),
        "f".repeat(40)
    )
}

/// Break: read a team's request, or one whose reviewer the reader may not see, as a user's, and the batch fails; take
/// a deleted account's PR for a member's, and its opener is no ghost; keep a user's first request, not the last, and
/// the owner's is the earlier one.
#[test]
fn a_head_names_each_user_asked_to_review_it_and_when_last() {
    let pr = format!(
        r#"{{"headRefOid": "{HEAD}", "title": "Keys that turn", "createdAt": "2026-12-17T08:00:00Z", "readied": {{"nodes": []}}, "additions": 10, "deletions": 2, "changedFiles": 3, "state": "OPEN", "isDraft": false, "headRefName": "feature", "isCrossRepository": true, "author": null, "authorAssociation": "MEMBER", "baseRefName": "main", "timelineItems": {{"nodes": [{{"oldBase": "t010-reqwatch"}}]}}, "reviewRequests": {{"nodes": [{{"requestedReviewer": {{"login": "{OWNER_LOGIN}"}}}}, {{"requestedReviewer": {{"login": "cy"}}}}, {{"requestedReviewer": {{}}}}, {{"requestedReviewer": null}}]}}, "requests": {{"nodes": [{{"createdAt": "2026-12-03T10:06:27Z", "requestedReviewer": {{"login": "{OWNER_LOGIN}"}}}}, {{"createdAt": "2026-12-22T04:17:31Z", "requestedReviewer": {{"login": "{OWNER_LOGIN}"}}}}, {{"createdAt": "2026-12-22T05:00:00Z", "requestedReviewer": {{"login": "bo"}}}}, {{"createdAt": "2026-12-22T05:00:01Z", "requestedReviewer": {{}}}}, {{"createdAt": "2026-12-22T05:00:02Z", "requestedReviewer": null}}]}}}}"#
    );
    let script = ScriptedGh::new(&[Answer::ok(format!(
        r#"{{"data": {{"p0": {{"pullRequest": {pr}}}}}}}"#
    ))]);
    let found = script
        .gh()
        .heads(&[reference(READABLE)])
        .and_then(Answers::whole)
        .expect("the heads");
    let head = Head {
        sha: commit_id(HEAD),
        title: "Keys that turn".to_owned(),
        ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
        size: Size {
            files: 3,
            added: 10,
            removed: 2,
        },
        state: PrState::Open,
        draft: false,
        fork: true,
        author: Login::ghost(),
        member: true,
        base: "main".into(),
        branch: "feature".to_owned(),
        deleted_base: Some("t010-reqwatch".into()),
        asked: vec![
            Asked {
                of: Login::from(OWNER_LOGIN),
                at: Some(
                    "2026-12-22T04:17:31+00:00"
                        .parse()
                        .expect("co's form of a time"),
                ),
            },
            Asked {
                of: Login::from("cy"),
                at: None,
            },
        ],
    };
    assert_eq!(found, BTreeMap::from([(reference(READABLE), head)]));
}

/// Breaks: take a request that GitHub does not show for one of ours, or a stranger's by its fork or by its opener alone.
#[test]
fn a_request_of_a_fork_or_one_that_is_not_shown_is_a_stranger_s() {
    let head = |fork: bool, login: &str| {
        format!(
            r#"{{"pullRequest": {{"headRefOid": "{HEAD}", "title": "Keys that turn", "createdAt": "2026-12-17T08:00:00Z", "readied": {{"nodes": []}}, "additions": 1, "deletions": 0, "changedFiles": 1, "state": "CLOSED", "isDraft": false, "headRefName": "feature", "isCrossRepository": {fork}, "author": {{"login": "{login}", "__typename": "User"}}, "authorAssociation": "NONE", "baseRefName": "main", "timelineItems": {{"nodes": []}}, "reviewRequests": {{"nodes": []}}, "requests": {{"nodes": []}}}}}}"#
        )
    };
    let prs = [READABLE, HIDDEN].map(reference);
    let ours = head(true, OWNER_LOGIN);
    for (second, theirs) in [
        (head(true, "somebody"), true),
        ("null".to_owned(), true),
        (head(false, "somebody"), false),
        (head(true, OWNER_LOGIN), false),
    ] {
        let both = format!(r#"{{"data": {{"p0": {ours}, "p1": {second}}}}}"#);
        let answer = match second.as_str() {
            "null" => unresolved(both),
            _ => Answer::ok(both),
        };
        let script = ScriptedGh::new(&[answer]);
        let found = script.gh().stranger_s(&prs).expect("an answer");
        assert_eq!(found.is_some(), theirs, "{second}");
    }
}

#[test]
fn no_data_at_all_is_an_error() {
    let script = ScriptedGh::new(&[unresolved(String::new())]);
    let found = script
        .gh()
        .activity(&[reference(READABLE), reference(HIDDEN)])
        .and_then(Answers::whole);
    assert!(
        matches!(&found, Err(GitHubError::Failed { stderr, .. }) if stderr.contains(UNRESOLVED)),
        "{found:?}"
    );
}

/// Break: a batch of fewer than 100 PRs per question, or a null field failing the whole batch.
#[test]
fn the_states_of_many_prs_are_one_question_and_one_github_cannot_resolve_drops_alone() {
    let prs: Vec<PullRequestRef> = (1..=100)
        .map(|n| reference(&format!("https://github.com/acme/site/pull/{n}")))
        .collect();
    let fields: Vec<String> = (0..100)
        .map(|i| match i {
            41 => format!(r#""p{i}": null"#),
            _ => format!(
                r#""p{i}": {{"pullRequest": {{"state": "MERGED", "isDraft": false, "author": {{"login": "{BOT_LOGIN}", "__typename": "Bot"}}}}}}"#
            ),
        })
        .collect();
    let script = ScriptedGh::new(&[unresolved(format!(
        r#"{{"data": {{{}}}}}"#,
        fields.join(", ")
    ))]);
    let states = script
        .gh()
        .pr_states(&prs)
        .and_then(Answers::whole)
        .expect("the states");
    let expected: ByPr<PrState> = prs
        .iter()
        .filter(|pr| pr.number != 42)
        .map(|pr| (pr.clone(), PrState::Merged))
        .collect();
    assert_eq!(states, expected);
    let calls = script.calls();
    assert_eq!(calls.len(), 1);
    let query = calls[0].last().expect("the query");
    assert_eq!(query.matches("pullRequest(number:").count(), 100);
    assert!(query.contains("fragment State on PullRequest"));
}

/// One query tells the stacks of all: a PR stands on the open PR its own repository's base branch heads, not on a fork's
/// from a branch of that name; on none where it is based on `main`, though a fork's PR may head a `main` of its own; and
/// on none whose branch is gone. Breaks: take the first PR listed; drop the default-branch test.
#[test]
fn a_pr_stacks_on_the_open_pr_that_heads_its_base() {
    let own = r#"{"url": "https://github.com/acme/tools/pull/279", "isCrossRepository": false}"#;
    let fork =
        r#"{"url": "https://github.com/acme/tools/pull/300", "isCrossRepository": true}"#;
    let raw = |base: &str, headed: Option<&[&str]>| {
        let base_ref = headed.map_or("null".to_owned(), |prs| {
            format!(
                r#"{{"associatedPullRequests": {{"nodes": [{}]}}}}"#,
                prs.join(", ")
            )
        });
        format!(
            r#"{{"pullRequest": {{"opinions": {{"nodes": []}}, "mergeStateStatus": "CLEAN", "reviewDecision": null, "canBeRebased": true, "state": "OPEN", "baseRefName": "{base}", "baseRef": {base_ref}, "baseRepository": {{"defaultBranchRef": {{"name": "main"}}, "rebaseMergeAllowed": true, "mergeCommitAllowed": true, "squashMergeAllowed": true}}}}}}"#
        )
    };
    let asked = [
        (raw("failure-close", Some(&[fork, own])), Some(279)),
        (raw("failure-close", Some(&[fork])), None),
        (raw("main", Some(&[own])), None),
        (raw("gone", None), None),
    ];
    let fields: Vec<String> = asked
        .iter()
        .enumerate()
        .map(|(i, (raw, _))| format!(r#""p{i}": {raw}"#))
        .collect();
    let script = ScriptedGh::new(&[Answer::ok(format!(
        r#"{{"data": {{{}}}}}"#,
        fields.join(", ")
    ))]);
    let pr =
        |number: u64| reference(&format!("https://github.com/acme/tools/pull/{number}"));
    let prs: Vec<PullRequestRef> = (280..).map(pr).take(asked.len()).collect();
    let states = script
        .gh()
        .merge_states(&prs)
        .and_then(Answers::whole)
        .expect("the merge states");
    for (at, (raw, on)) in prs.iter().zip(asked) {
        assert_eq!(states[at].stacked_on, on.map(pr), "{raw}");
    }
    assert_eq!(script.calls().len(), 1);
}

/// Two queries that each wait for the other end only when both are open at once: a pipe opens once it has a reader and
/// a writer. Break: ask one batch after the other.
#[test]
fn the_queries_for_many_prs_go_out_together() {
    let dir = TempDir::new().expect("a temporary folder");
    let gh = dir.path().join("gh");
    gh.stand_in(
        r#"#!/bin/sh
met=$(dirname "$0")/met
mkfifo "$met" 2>/dev/null
case "$*" in
*"number: 9)"*) echo here > "$met" ;;
*) read -r _ < "$met" ;;
esac
echo '{"data": {}}'
"#,
    )
    .expect("an executable script");
    let prs: Vec<PullRequestRef> = (1..=9)
        .map(|number| reference(&format!("https://github.com/acme/tools/pull/{number}")))
        .collect();
    let states = Gh::new(gh)
        .with_deadline(Duration::from_secs(5))
        .merge_states(&prs)
        .and_then(Answers::whole);
    assert!(states.expect("both answers").is_empty());
}

/// One query answers for the merge, the notes, the base's tip and the last commit with its parents, of several PRs too; a
/// PR with no commit shows nothing. Breaks: read the parents from the commits that tell of a push; or ask for each PR alone.
#[test]
fn a_look_reads_a_pr_from_one_answer() {
    let look = |newest: &str| {
        let one = format!(
            r#"{{"pullRequest": {{"opinions": {{"nodes": []}}, "mergeStateStatus": "CLEAN", "reviewDecision": null, "canBeRebased": true, "state": "OPEN", "baseRefName": "main", "baseRepository": {{"defaultBranchRef": {{"name": "main"}}, "rebaseMergeAllowed": true, "mergeCommitAllowed": true, "squashMergeAllowed": true}}, "author": {{"login": "ada", "__typename": "User"}}, "authorAssociation": "MEMBER", "commits": {{"nodes": [{{"commit": {{"committedDate": "2026-12-03T08:00:00Z", "url": "https://github.com/acme/tools/commit/1", "message": "one", "author": null, "parents": {{"totalCount": 1}}}}}}]}}, "comments": {{"nodes": []}}, "reviews": {{"nodes": []}}, "body": "Sundays too", "baseRefOid": "{OLD}", "newest": {{"nodes": [{newest}]}}}}}}"#
        );
        let raw = format!(r#"{{"data": {{"p0": {one}, "p1": {one}}}}}"#);
        let script = ScriptedGh::new(&[Answer::ok(raw)]);
        let pr = reference(READABLE);
        let other = reference(&format!("{READABLE}0"));
        let mut looks = script
            .gh()
            .looks(&[pr.clone(), other.clone()])
            .and_then(Answers::whole)
            .expect("the answer");
        assert_eq!(script.calls().len(), 1);
        assert_eq!(looks.remove(&other), looks.get(&pr).cloned());
        looks.remove(&pr)
    };
    let merged = format!(
        r#"{{"commit": {{"oid": "{HEAD}", "parents": {{"nodes": [{{"oid": "{OLD}"}}, {{"oid": "{HEAD}"}}]}}}}}}"#
    );
    let shown = look(&merged).expect("a PR with a commit");
    assert_eq!(shown.merge.status, MergeStatus::Clean);
    assert!(shown.activity.pushed.is_some());
    assert_eq!(shown.text.as_deref(), Some("Sundays too"));
    let base = Base {
        branch: "main".to_owned(),
        tip: sha(OLD),
    };
    let (head, parents) = (sha(HEAD), vec![sha(OLD), sha(HEAD)]);
    assert_eq!(
        shown.tips,
        Tips {
            base,
            head,
            parents
        }
    );
    assert_eq!(look(""), None);
}

/// The answer is one that GitHub gave. Break: ask for or read a field by another name than GitHub's.
#[test]
fn a_merge_state_reads_as_github_gives_it() {
    let given = include_str!("fixtures/merge-state.json");
    let states = ScriptedGh::new(&[Answer::ok(given)])
        .gh()
        .merge_states(&[reference(READABLE)])
        .and_then(Answers::whole)
        .expect("the merge states");
    let state = &states[&reference(READABLE)];
    assert_eq!(state.status, MergeStatus::Blocked);
    assert!(!state.rebaseable);
    let methods = state.methods;
    assert_eq!(
        [methods.rebase, methods.merge, methods.squash],
        [true, true, true]
    );
}

/// Each setting on alone. Break: read one of the three from another's field.
#[test]
fn a_merge_state_tells_the_methods_its_repo_allows() {
    for on in 0..3 {
        let raw = format!(
            r#"{{"data": {{"p0": {{"pullRequest": {{"opinions": {{"nodes": []}}, "mergeStateStatus": "CLEAN", "reviewDecision": null, "canBeRebased": true, "state": "OPEN", "baseRefName": "main", "baseRepository": {{"defaultBranchRef": {{"name": "main"}}, "rebaseMergeAllowed": {}, "mergeCommitAllowed": {}, "squashMergeAllowed": {}}}}}}}}}}}"#,
            on == 0,
            on == 1,
            on == 2
        );
        let states = ScriptedGh::new(&[Answer::ok(raw)])
            .gh()
            .merge_states(&[reference(READABLE)])
            .and_then(Answers::whole)
            .expect("the merge states");
        let methods = states[&reference(READABLE)].methods;
        assert_eq!(
            [methods.rebase, methods.merge, methods.squash],
            [on == 0, on == 1, on == 2]
        );
    }
}

/// Breaks: go by a review's state alone, by the reviewer's first review, or by an outsider's or a bot's; or read the reviews
/// that the notes are made of.
#[test]
fn a_merge_state_tells_which_of_the_repo_s_people_ask_for_changes() {
    let vetoers = |reviews: &[(u64, &str, &str, &str, &str, &str)]| {
        let one = |(id, login, kind, tie, state, body): &(
            u64,
            &str,
            &str,
            &str,
            &str,
            &str,
        )| {
            format!(
                r#"{{"fullDatabaseId": "{id}", "state": "{state}", "author": {{"login": "{login}", "__typename": "{kind}"}}, "authorAssociation": "{tie}", "submittedAt": "2026-12-03T08:00:00Z", "body": "{body}"}}"#
            )
        };
        let nodes = reviews.iter().map(one).collect::<Vec<_>>().join(", ");
        let raw = format!(
            r#"{{"data": {{"p0": {{"pullRequest": {{"opinions": {{"nodes": [{nodes}]}}, "mergeStateStatus": "CLEAN", "reviewDecision": null, "canBeRebased": true, "state": "OPEN", "baseRefName": "main", "baseRepository": {{"defaultBranchRef": {{"name": "main"}}, "rebaseMergeAllowed": true, "mergeCommitAllowed": true, "squashMergeAllowed": true}}}}}}}}}}"#
        );
        let states = ScriptedGh::new(&[Answer::ok(raw)])
            .gh()
            .merge_states(&[reference(READABLE)])
            .and_then(Answers::whole)
            .expect("the merge states");
        let state = &states[&reference(READABLE)];
        assert_eq!(state.asks_changes(), !state.vetoers.is_empty());
        state.vetoers.clone()
    };
    let asks = "Changes requested: the name";
    let plain = (1, "ada", "User", "MEMBER", "COMMENTED", asks);
    assert_eq!(vetoers(&[plain]), ["ada"]);
    let pressed = (1, "ada", "User", "MEMBER", "CHANGES_REQUESTED", "");
    assert_eq!(vetoers(&[pressed]), ["ada"]);
    let lifted = (2, "ada", "User", "MEMBER", "APPROVED", "");
    assert_eq!(vetoers(&[pressed, lifted]), [""; 0]);
    let done = "Changes requested earlier are done";
    let approves = (2, "ada", "User", "MEMBER", "APPROVED", done);
    assert_eq!(vetoers(&[pressed, approves]), [""; 0]);
    let outsider = (1, "eve", "User", "NONE", "COMMENTED", asks);
    let bot = (2, "lint", "Bot", "MEMBER", "COMMENTED", asks);
    assert_eq!(vetoers(&[outsider, bot]), [""; 0]);
}

/// Break: take the field's absence for a word, and every pull request seems to merge by itself.
#[test]
fn a_merge_state_tells_whether_the_pr_merges_by_itself() {
    let by_itself = |set: &str| {
        let raw = format!(
            r#"{{"data": {{"p0": {{"pullRequest": {{"opinions": {{"nodes": []}}, "mergeStateStatus": "BLOCKED", "reviewDecision": "REVIEW_REQUIRED", "canBeRebased": true, "state": "OPEN", "baseRefName": "main", "autoMergeRequest": {set}, "baseRepository": {{"defaultBranchRef": {{"name": "main"}}, "rebaseMergeAllowed": true, "mergeCommitAllowed": true, "squashMergeAllowed": true}}}}}}}}}}"#
        );
        let states = ScriptedGh::new(&[Answer::ok(raw)])
            .gh()
            .merge_states(&[reference(READABLE)])
            .and_then(Answers::whole);
        states.expect("the merge states")[&reference(READABLE)].by_itself
    };
    assert!(by_itself(r#"{"enabledAt": "2026-12-03T08:00:00Z"}"#));
    assert!(!by_itself("null"));
}

/// Break: read a word this build does not list as an error, and one PR's new word fails every PR asked with it.
#[test]
fn a_merge_state_reads_github_s_words() {
    let read = |status: &str, decision: &str| {
        let raw = format!(
            r#"{{"data": {{"p0": {{"pullRequest": {{"opinions": {{"nodes": []}}, "mergeStateStatus": "{status}", "reviewDecision": {decision}, "canBeRebased": true, "state": "OPEN", "baseRefName": "main", "baseRepository": {{"defaultBranchRef": {{"name": "main"}}, "rebaseMergeAllowed": true, "mergeCommitAllowed": true, "squashMergeAllowed": true}}}}}}}}}}"#
        );
        let states = ScriptedGh::new(&[Answer::ok(raw)])
            .gh()
            .merge_states(&[reference(READABLE)])
            .and_then(Answers::whole)
            .expect("the merge states");
        states
            .into_values()
            .map(|state| (state.status, state.decision))
            .next()
    };
    for (status, reads) in [
        ("CLEAN", MergeStatus::Clean),
        ("UNSTABLE", MergeStatus::Unstable),
        ("DIRTY", MergeStatus::Dirty),
        ("BEHIND", MergeStatus::Behind),
        ("BLOCKED", MergeStatus::Blocked),
        ("DRAFT", MergeStatus::Draft),
        ("UNKNOWN", MergeStatus::Unknown),
        ("A_NEW_WORD", MergeStatus::Unknown),
    ] {
        assert_eq!(read(status, "null"), Some((reads, None)));
        assert_eq!(
            reads.to_string(),
            if status == "A_NEW_WORD" {
                "UNKNOWN"
            } else {
                status
            }
        );
    }
    for (decision, reads) in [
        ("APPROVED", ReviewDecision::Approved),
        ("CHANGES_REQUESTED", ReviewDecision::ChangesRequested),
        ("REVIEW_REQUIRED", ReviewDecision::ReviewRequired),
    ] {
        let quoted = format!("\"{decision}\"");
        assert_eq!(
            read("BLOCKED", &quoted),
            Some((MergeStatus::Blocked, Some(reads)))
        );
    }
}

/// Break: read a dismissed request for changes as one that stands.
#[test]
fn a_dismissed_request_for_changes_holds_nothing() {
    let review = |state| GitHubReview {
        commit: Some(commit_id(HEAD)),
        body: "Changes requested: the cap is wrong.".into(),
        state,
        author: "bo".into(),
        association: Association::Member,
        bot: false,
        id: 1,
        at: None,
    };
    assert_eq!(
        GitHubReview::vetoers(&[review(ReviewState::ChangesRequested)]),
        ["bo"]
    );
    assert!(GitHubReview::vetoers(&[review(ReviewState::Dismissed)]).is_empty());
}

/// Break: read an answer line by line, and split it on every Unicode line break.
#[test]
fn a_review_keeps_a_line_break_of_unicode() {
    for mark in BREAKS {
        let line = format!(
            r#"[{{"commit_id": "{HEAD}", "body": "a{mark}b", "state": "COMMENTED", "user": {{"login": "{BOT_LOGIN}", "type": "Bot"}}, "author_association": "NONE", "id": 1, "submitted_at": "2026-12-17T10:00:00Z"}}]"#
        );
        let script = ScriptedGh::new(&[Answer::ok(line)]);
        let reviews = script
            .gh()
            .reviews(&reference(READABLE))
            .expect("the reviews");
        let review = GitHubReview {
            commit: Some(commit_id(HEAD)),
            body: format!("a{mark}b"),
            state: ReviewState::Commented,
            author: BOT_LOGIN.to_owned(),
            association: Association::Outside,
            bot: true,
            id: 1,
            at: Some("2026-12-17T10:00:00+00:00".parse().expect("a moment")),
        };
        assert_eq!(reviews, [review], "{}", mark.escape_unicode());
    }
}

/// Break: read the answer line by line.
#[test]
fn a_prs_file_name_is_whole_whatever_it_holds() {
    let names: Vec<String> = BREAKS
        .iter()
        .chain(&["\n"])
        .map(|mark| format!("bin/a{mark}b/src/lib.rs"))
        .collect();
    let entries: Vec<(&str, Option<&str>)> =
        names.iter().map(|n| (n.as_str(), None)).collect();
    let count = names.len() as u64;
    let script = ScriptedGh::new(&[Answer::ok(compared(&entries))]);
    assert_eq!(
        script
            .gh()
            .changed_files(&at_head(count))
            .expect("the files"),
        names
    );
    let script = ScriptedGh::new(&[Answer::ok(listed(&entries))]);
    assert_eq!(
        script
            .gh()
            .changed_files(&merged(count))
            .expect("the files"),
        names
    );
}

/// Between the head read and the file read, another push can make the PR's files docs only: compare at the head still
/// lists the code, and a rename its old path too. GitHub's count can be of an old base. Breaks: read the PR's own list for an
/// open PR under the cap; check the count; or name the base alone, which a tag of that name answers.
#[test]
fn the_files_are_those_of_the_head_the_gate_read() {
    let script = ScriptedGh::new(&[Answer::ok(compared(&[
        ("ts/src/a.ts", None),
        ("ts/src/b.ts", Some("specs/old.md")),
    ]))]);
    let files = script.gh().changed_files(&at_head(5)).expect("the files");
    assert_eq!(files, ["ts/src/a.ts", "ts/src/b.ts", "specs/old.md"]);
    let calls = script.calls();
    assert_eq!(calls.len(), 1);
    let repo = &reference(READABLE).repo;
    assert!(calls[0].contains(&format!("repos/{repo}/compare/refs/heads/main...{HEAD}")));
    assert!(!calls[0].contains(&"--paginate".to_owned()));
}

#[test]
fn a_pr_without_files_has_none() {
    let script = ScriptedGh::new(&[Answer::ok(compared(&[]))]);
    assert_eq!(
        script.gh().changed_files(&at_head(0)).expect("the files"),
        Vec::<String>::new()
    );
}

/// Once merged, main holds the head, so compare lists nothing: the PR's own list, a rename's old path too, is read
/// from every page. A link that becomes a file stands there twice, and GitHub counts it once. Breaks: `changed_files` ignoring
/// the merge; or the entries counted in place of the paths.
#[test]
fn a_merged_prs_files_are_its_own_list() {
    let script = ScriptedGh::new(&[Answer::ok(listed(&[
        ("ts/src/a.ts", None),
        ("ts/src/b.ts", Some("specs/old.md")),
        ("link", None),
        ("link", None),
    ]))]);
    let files = script.gh().changed_files(&merged(3)).expect("the files");
    assert_eq!(
        files,
        ["ts/src/a.ts", "ts/src/b.ts", "specs/old.md", "link"]
    );
    let calls = script.calls();
    assert_eq!(calls.len(), 1);
    let repo = &reference(READABLE).repo;
    assert!(calls[0].contains(&format!("repos/{repo}/pulls/114/files?per_page=100")));
    assert!(calls[0].contains(&"--paginate".to_owned()));
}

/// A merge base is the compare's `merge_base_commit`, asked of main by its full ref; an answer without one is
/// refused. Break: pass a missing commit on as an empty one.
#[test]
fn a_merge_base_is_the_compares_merge_base_commit_and_no_commit_is_refused() {
    let script = ScriptedGh::new(&[
        Answer::ok(format!(r#"{{"merge_base_commit": {{"sha": "{OLD}"}}}}"#)),
        Answer::ok(r#"{"merge_base_commit": null}"#),
    ]);
    let gh = script.gh();
    let base = gh
        .merge_base(&repo("o/r"), "refs/heads/main", HEAD)
        .expect("the merge base");
    assert_eq!(base, sha(OLD));
    let refused = gh
        .merge_base(&repo("o/r"), "refs/heads/main", HEAD)
        .expect_err("null is no commit");
    assert!(matches!(&refused, GitHubError::Shape { .. }), "{refused}");
    let calls = script.calls();
    assert!(calls[0].contains(&format!("repos/o/r/compare/refs/heads/main...{HEAD}")));
}

/// Break: `pull_request` not asking or reading `state`, `is_bot` or `headRefName`.
#[test]
fn a_pr_reads_its_state_and_its_head_branch() {
    for state in [PrState::Merged, PrState::Open, PrState::Closed] {
        let raw = format!(
            r#"{{"url": "{READABLE}", "headRefOid": "{HEAD}", "baseRefName": "main", "author": {{"login": "x", "is_bot": false}}, "changedFiles": 4, "state": "{}", "headRefName": "t9"}}"#,
            state.to_string().to_uppercase()
        );
        let script = ScriptedGh::new(&[Answer::ok(raw)]);
        let pr = script
            .gh()
            .pull_request(Some(READABLE), None, Path::new("."))
            .expect("the PR");
        assert_eq!(
            (pr.state, pr.outside(), pr.head_branch.as_str()),
            (state, true, "t9")
        );
        let asked = script.calls()[0].last().cloned().expect("the fields");
        for field in ["state", "headRefName"] {
            assert!(asked.split(',').any(|f| f == field), "{field} in {asked}");
        }
    }
}

/// Each text of a PR stands on its writer's side, the title, the description and the change on its opener's. The members
/// write through our App, which GitHub calls no member of the repository. Break: ask for the association alone, or take
/// the opener for one of ours.
#[test]
fn a_prs_texts_stand_apart_by_who_wrote_them() {
    let namesake = BOT_LOGIN.trim_end_matches("[bot]");
    let comments = [
        comment(BOT_LOGIN, "Bot", "NONE", "from the app"),
        comment("bo", "User", "MEMBER", "from a member"),
        comment("eve", "User", "NONE", "from outside"),
        comment(namesake, "User", "NONE", "from a namesake"),
    ];
    let texts = |opener: &str| {
        let pull = format!(
            r#"{{"title": "the title", "body": null, {opener}, "head": {{"sha": "{HEAD}"}}, "base": {{"ref": "main"}}}}"#
        );
        let answers = [
            pull,
            "the change".to_owned(),
            format!("[{}]", comments.join(", ")),
            r#"[{"user": null, "author_association": "MEMBER", "body": null}]"#
                .to_owned(),
            "[]".to_owned(),
        ]
        .map(Answer::ok);
        let script = ScriptedGh::new(&answers);
        script
            .gh()
            .pr_text(&reference(READABLE))
            .expect("the texts")
    };
    let app = format!(
        r#""user": {{"login": "{BOT_LOGIN}", "type": "Bot"}}, "author_association": "NONE""#
    );
    let ours = texts(&app);
    assert_eq!(
        ours.ours,
        "the title\n\nthe change\nfrom the app\nfrom a member\n\n"
    );
    assert_eq!(ours.outside, "from outside\nfrom a namesake\n");
    let nobody = r#""user": null, "author_association": "NONE""#;
    for opener in [
        r#""user": {"login": "eve", "type": "User"}, "author_association": "CONTRIBUTOR""#,
        nobody,
    ] {
        let theirs = texts(opener);
        assert_eq!(theirs.ours, "from the app\nfrom a member\n\n", "{opener}");
        assert_eq!(
            theirs.outside, "the title\n\nthe change\nfrom outside\nfrom a namesake\n",
            "{opener}"
        );
    }
}

#[test]
fn a_prs_commits_come_whole_from_every_page() {
    let script = ScriptedGh::new(&[Answer::ok(format!(
        r#"[{{"sha": "{OLD}"}}][{{"sha": "{HEAD}"}}]"#
    ))]);
    assert_eq!(
        script
            .gh()
            .pr_commits(&reference(READABLE))
            .expect("the commits"),
        [sha(OLD), sha(HEAD)]
    );
    let call = &script.calls()[0];
    let repo = &reference(READABLE).repo;
    assert!(call.contains(&"--paginate".to_owned()));
    assert!(call.contains(&format!("repos/{repo}/pulls/114/commits?per_page=100")));
}

/// An open PR has no merge commit. Break: take another repository's or the PR itself for one below, or name one once a commit.
#[test]
fn the_merged_prs_a_pr_stands_on_come_from_its_commits() {
    let pr = reference(READABLE);
    let holder = |number: u64, of: &str, merged: bool| {
        let landed = match merged {
            true => format!(r#"{{"oid": "{OLD}"}}"#),
            false => "null".to_owned(),
        };
        format!(
            r#"{{"number": {number}, "headRefOid": "{HEAD}", "baseRefName": "main", "baseRepository": {{"nameWithOwner": "{of}"}}, "mergeCommit": {landed}}}"#
        )
    };
    let repo = pr.repo.as_str();
    let commit = |holders: &[String]| {
        let holders = holders.join(", ");
        format!(r#"{{"commit": {{"associatedPullRequests": {{"nodes": [{holders}]}}}}}}"#)
    };
    let commits = [
        commit(&[
            holder(8, repo, false),
            holder(9, "else/where", true),
            holder(7, repo, true),
        ]),
        commit(&[holder(7, repo, true), holder(pr.number, repo, true)]),
    ];
    let answer = format!(
        r#"{{"data": {{"p0": {{"pullRequest": {{"commits": {{"nodes": [{}]}}}}}}}}}}"#,
        commits.join(", ")
    );
    let script = ScriptedGh::new(&[Answer::ok(answer)]);
    let merged = Merged {
        number: 7,
        head: sha(HEAD),
        base: "main".into(),
        landed: sha(OLD),
    };
    assert_eq!(script.gh().merged_below(&pr).expect("the PRs"), [merged]);
}

/// Breaks: tell a commit as one that GitHub lacks where the answer refuses a part or leaves the commit out; or ask
/// about none.
#[test]
fn the_commits_that_github_knows_are_those_it_names() {
    let repo = repo("acme/tools");
    let both = BTreeSet::from([sha(HEAD), sha(OLD)]);
    let known = |answer: String| {
        let script = ScriptedGh::new(&[Answer::ok(answer)]);
        script.gh().known(&repo, &both)
    };
    let held = format!(r#""c{HEAD}": {{"oid": "{HEAD}"}}"#);
    let told = |rest: &str| format!(r#"{{"data": {{"repository": {{{held}{rest}}}}}}}"#);
    let lacks = format!(r#", "c{OLD}": null"#);
    assert_eq!(known(told(&lacks)).expect("both"), [sha(HEAD)].into());
    known(told("")).expect_err("one is left out");
    let refused = format!(
        r#"{{"data": {{"repository": {{{held}{lacks}}}}}, "errors": [{{"message": "timed out"}}]}}"#
    );
    known(refused).expect_err("a part is refused");
    let script = ScriptedGh::new(&[]);
    let none = script.gh().known(&repo, &BTreeSet::new());
    assert_eq!(none.expect("nothing is asked"), BTreeSet::new());
}

/// Breaks: leave out a commit that no request holds, or tell one that GitHub lacks; name a request of another repository; or
/// take a stranger's for ours, by its fork or by its opener alone.
#[test]
fn the_requests_of_a_commit_are_those_of_its_repository() {
    let repo = repo("acme/tools");
    let request = |number: u64, of: &str, fork: bool, by: &str| {
        format!(
            r#"{{"url": "https://github.com/{of}/pull/{number}", "isCrossRepository": {fork}, "author": {by}}}"#
        )
    };
    let user = |login: &str| format!(r#"{{"login": "{login}", "__typename": "User"}}"#);
    let of = "acme/tools";
    let requests = [
        request(3, "somebody/tools", false, &user("somebody")),
        request(4, of, false, &user("somebody")),
        request(5, of, true, &user("somebody")),
        request(6, of, true, &user(OWNER_LOGIN)),
        request(7, of, true, "null"),
    ];
    let [alone, lacked] = ["a", "b"].map(|digit| sha(&digit.repeat(40)));
    let answer = format!(
        r#"{{"data": {{"repository": {{
            "c{HEAD}": {{"associatedPullRequests": {{"nodes": [{}]}}}},
            "c{alone}": {{"associatedPullRequests": {{"nodes": []}}}},
            "c{lacked}": null}}}}}}"#,
        requests.join(", ")
    );
    let script = ScriptedGh::new(&[Answer::ok(answer)]);
    let asked = BTreeSet::from([sha(HEAD), alone.clone(), lacked]);
    let told = script.gh().carriers(&repo, &asked).expect("an answer");
    let of =
        [(4, true), (5, false), (6, true), (7, false)].map(|(number, ours)| Carrier {
            pr: reference(&format!("https://github.com/acme/tools/pull/{number}")),
            ours,
        });
    assert_eq!(
        told,
        BTreeMap::from([(sha(HEAD), of.to_vec()), (alone, Vec::new())])
    );
}

/// The answer is one that GitHub gave of two merged pull requests, under other names: of each, a commit of its branch and the
/// one that its squash made. Breaks: ask for or read a field by another name than GitHub's; or take a fork's for ours once
/// it is merged.
#[test]
fn the_requests_of_a_merged_commit_read_as_github_gives_them() {
    let given = include_str!("fixtures/carriers.json");
    let of_a_branch = [
        "edf169b38b2adc54451bce494a3a3a5514040afa",
        "b04b2988591c79793d964ebdac2b50e88eccc648",
    ];
    let of_a_fork = [
        "8b297a45ba455941a7110e52aa7e8e9c636b6506",
        "a0f67858ee643b8bac0ca823f0bfe9fef8dcfc3e",
    ];
    let carried = |commits: [&str; 2], number: u64, ours: bool| {
        let pr = reference(&format!("https://github.com/acme/tools/pull/{number}"));
        commits.map(|commit| {
            let pr = pr.clone();
            (sha(commit), vec![Carrier { pr, ours }])
        })
    };
    let expected: BTreeMap<Sha, Vec<Carrier>> = carried(of_a_branch, 4051, true)
        .into_iter()
        .chain(carried(of_a_fork, 4057, false))
        .collect();
    let asked = expected.keys().cloned().collect();
    let script = ScriptedGh::new(&[Answer::ok(given)]);
    let told = script.gh().carriers(&repo("acme/tools"), &asked);
    assert_eq!(told.expect("an answer"), expected);
    let query = script.query(0);
    assert!(
        query.contains("associatedPullRequests(")
            && query.contains("{ url isCrossRepository author { login __typename } }"),
        "{query}"
    );
}

/// Breaks: ask about more commits in one query than it takes, drop what an earlier query told, or pass over a commit that a
/// later one leaves out.
#[test]
fn more_commits_than_one_query_takes_are_asked_about_in_several() {
    let repo = repo("acme/tools");
    let many: Vec<Sha> = (0..=MOST_KNOWN)
        .map(|n| sha(&format!("{n:040x}")))
        .collect();
    let (first, last) = many.split_at(MOST_KNOWN);
    let all = BTreeSet::from_iter(many.iter().cloned());
    let told = |of: &[Sha]| {
        let held: Vec<String> = of
            .iter()
            .map(|commit| format!(r#""c{commit}": {{"oid": "{commit}"}}"#))
            .collect();
        let held = held.join(", ");
        Answer::ok(format!(r#"{{"data": {{"repository": {{{held}}}}}}}"#))
    };
    let script = ScriptedGh::new(&[told(first), told(last)]);
    assert_eq!(script.gh().known(&repo, &all).expect("each"), all);
    let asked: Vec<usize> = script
        .calls()
        .iter()
        .map(|call| call.join(" ").matches("object(oid:").count())
        .collect();
    assert_eq!(asked, [MOST_KNOWN, 1]);
    for (one, two) in [(&first[1..], last), (first, &[][..])] {
        let script = ScriptedGh::new(&[told(one), told(two)]);
        let cut = script.gh().known(&repo, &all);
        cut.expect_err("one is left out");
    }
}

/// GitHub sends a null commit once a force-push dropped it, and a null user for a deleted account. Break: the fields
/// read as plain `String`, so one such review fails the whole list.
#[test]
fn a_review_with_a_null_commit_or_author_reads_as_empty() {
    let line = r#"[{"commit_id": null, "body": null, "state": "COMMENTED", "user": null, "author_association": "NONE", "id": 3}]"#;
    let script = ScriptedGh::new(&[Answer::ok(line)]);
    let reviews = script
        .gh()
        .reviews(&reference(READABLE))
        .expect("the reviews");
    assert_eq!(
        (
            &reviews[0].commit,
            reviews[0].author.as_str(),
            reviews[0].id
        ),
        (&None, "", 3)
    );
}

/// A branch named with `#` or `?` would cut the route short. Break: the refs put into the compare route unencoded.
#[test]
fn a_compare_route_encodes_its_branch() {
    let script =
        ScriptedGh::new(&[Answer::failed("HTTP 404"), Answer::failed("HTTP 404")]);
    let github = script.gh();
    let _ = github.compare(&repo("o/r"), "refs/heads/fix#1?x", HEAD);
    let _ = github.contains(&repo("o/r"), &sha(HEAD), "refs/heads/a%b");
    let calls = script.calls();
    assert!(
        calls[0].contains(&format!(
            "repos/o/r/compare/refs/heads/fix%231%3Fx...{HEAD}"
        )),
        "{:?}",
        calls[0]
    );
    assert!(
        calls[1].contains(&format!("repos/o/r/compare/{HEAD}...refs/heads/a%25b")),
        "{:?}",
        calls[1]
    );
}

/// A comment on READABLE's conversation: by `author`, a GitHub account of `kind` tied to the repo as `association`,
/// saying `body`.
fn comment(author: &str, kind: &str, association: &str, body: &str) -> String {
    format!(
        r#"{{"user": {{"login": "{author}", "type": "{kind}"}}, "author_association": "{association}", "created_at": "2026-12-18T04:47:44Z", "updated_at": "2026-12-18T04:47:44Z", "html_url": "{READABLE}#issuecomment-1", "body": "{body}"}}"#
    )
}

/// The note a comment on READABLE's conversation reads as: by a person of the repo, saying `text`.
fn comment_note(author: &str, text: &str) -> Note {
    Note {
        author: Login::from(author),
        at: "2026-12-18T04:47:44+00:00"
            .parse()
            .expect("co's form of a time"),
        edited: None,
        url: format!("{READABLE}#issuecomment-1"),
        bot: false,
        says: true,
        agent: false,
        member: true,
        commit: false,
        text: text.into(),
    }
}

/// Breaks: lose the review, the line or the thread that a comment is of; or name a line that a push took away.
#[test]
fn a_comment_on_a_line_is_read_with_its_review_and_its_place() {
    let on = |line: &str, ids: &str| {
        let written = comment("bo", "User", "COLLABORATOR", "Why this order?");
        let place = format!(
            r#"{{"pull_request_review_id": 7, "path": "src/menu.rs", "line": {line}, {ids}"#
        );
        written.replacen('{', &place, 1)
    };
    let asks = on("3", r#""id": 70, "#);
    let answers = on("null", r#""id": 71, "in_reply_to_id": 70, "#);
    let list = format!("[{asks}, {answers}]");
    let script = ScriptedGh::new(&[Answer::ok(list)]);

    let read = script.gh().inline(&reference(READABLE)).expect("the lines");

    let spoken = |text: &str| Spoken {
        review: Some(7),
        at_line: Some(AtLine {
            path: "src/menu.rs".to_owned(),
            thread: 70,
        }),
        note: comment_note("bo", text),
    };
    assert_eq!(
        read,
        [
            spoken("src/menu.rs:3: Why this order?"),
            spoken("src/menu.rs: Why this order?")
        ]
    );

    // As GitHub answered for a public repository: a contributor's, then a member's, on lines that a push took away.
    let script =
        ScriptedGh::new(&[Answer::ok(include_str!("fixtures/comments-at-lines.json"))]);
    let recorded = script
        .gh()
        .inline(&reference(READABLE))
        .expect("its own answer");
    let told = recorded
        .iter()
        .map(|one| (one.review, one.note.asks(), one.note.text.as_str()));
    let told: Vec<_> = told.collect();
    let first = "src/lib.rs: This addition is unnecessary";
    assert_eq!(told[0], (Some(6524241798), false, first));
    let edited = "2026-12-27T22:54:58+00:00".parse().expect("a time");
    assert_eq!(recorded[0].note.edited, Some(edited));
    let (review, asks, text) = told[1];
    assert!(
        asks && text.starts_with("CHANGELOG.md: Yeah, you can push"),
        "{text}"
    );
    assert_eq!(review, Some(5717993243));
}

/// A PR's conversation is its issue's comments, through every page, each the note the activity query makes of it.
/// Break: the PR's review comments read, the pages after the first dropped, a bot, an outsider or a blank text read as a
/// person of the repo asking, the owner's own words taken for an agent's by how they begin, or the company's own line
/// taken for the owner's.
#[test]
fn a_conversation_reads_each_comment_through_every_page_as_a_note() {
    let line = format!("Approved at {} by the company agent.", "0a1b2c3d".repeat(5));
    let lines = [
        comment("bo", "User", "COLLABORATOR", "Why this order?"),
        comment("github-actions[bot]", "Bot", "NONE", " "),
        comment(
            OWNER_LOGIN,
            "User",
            "OWNER",
            "Answered by the developer agent: see the diff.",
        ),
        comment(OWNER_LOGIN, "User", "OWNER", &line),
    ];
    let script = ScriptedGh::new(&[Answer::ok(format!("[{}]", lines.join(", ")))]);

    let notes = script
        .gh()
        .conversation(&reference(READABLE))
        .expect("the comments");

    let bot = Note {
        bot: true,
        says: false,
        member: false,
        ..comment_note("github-actions[bot]", " ")
    };
    let owner = comment_note(
        OWNER_LOGIN,
        "Answered by the developer agent: see the diff.",
    );
    let company = Note {
        agent: true,
        ..comment_note(OWNER_LOGIN, &line)
    };
    let bo = comment_note("bo", "Why this order?");
    assert_eq!(notes, [bo, bot, owner, company]);
    let asks: Vec<bool> = notes.iter().map(Note::asks).collect();
    assert_eq!(asks, [true, false, true, false]);
    let calls = script.calls();
    let route = "repos/acme/tools/issues/114/comments?per_page=100".to_owned();
    assert!(
        calls[0].contains(&route) && calls[0].contains(&"--paginate".to_owned()),
        "{:?}",
        calls[0]
    );
}

/// Break: read a review where a comment is read, and GitHub has none of that number.
#[test]
fn one_post_s_writer_is_read_where_it_stands() {
    let line =
        r#"{"user": {"login": "bo", "type": "User"}, "author_association": "MEMBER"}"#;
    for (posted, route, link) in [
        (PostId::Comment(5), "issues/comments/5", "issuecomment-5"),
        (PostId::Inline(5), "pulls/comments/5", "discussion_r5"),
        (
            PostId::Review(5),
            "pulls/114/reviews/5",
            "pullrequestreview-5",
        ),
    ] {
        let script = ScriptedGh::new(&[Answer::ok(line)]);
        let pr = reference(READABLE);

        assert!(script.gh().by_insider(&pr, posted).expect("its writer"));

        let route = format!("repos/acme/tools/{route}");
        assert!(
            script.calls()[0].contains(&route),
            "{:?}",
            script.calls()[0]
        );
        assert_eq!(posted.on(&pr), format!("{READABLE}#{link}"));
    }
}

/// GitHub sends a null user for a deleted account. Break: the author read as an object always, so one such comment
/// fails the whole conversation.
#[test]
fn a_comment_by_a_deleted_account_is_the_ghost_s() {
    let line = format!(
        r#"[{{"user": null, "author_association": "NONE", "created_at": "2026-12-18T04:47:44Z", "updated_at": "2026-12-18T04:47:44Z", "html_url": "{READABLE}#issuecomment-1", "body": "gone"}}]"#
    );
    let script = ScriptedGh::new(&[Answer::ok(line)]);

    let notes = script
        .gh()
        .conversation(&reference(READABLE))
        .expect("the comments");

    let ghost = Note {
        member: false,
        ..comment_note(&Login::ghost().to_string(), "gone")
    };
    assert_eq!(notes, [ghost]);
}

/// Break: read an answer line by line, and split it on every Unicode line break.
#[test]
fn a_comment_keeps_a_line_break_of_unicode() {
    for mark in BREAKS {
        let line = comment("bo", "User", "COLLABORATOR", &format!("a{mark}b"));
        let script = ScriptedGh::new(&[Answer::ok(format!("[{line}]"))]);

        let notes = script
            .gh()
            .conversation(&reference(READABLE))
            .expect("the comments");

        let note = comment_note("bo", &format!("a{mark}b"));
        assert_eq!(notes, [note], "{}", mark.escape_unicode());
    }
}

/// A made-up answer in GitHub's shape, for PR 64 of acme/site: each job of its head's last run is one
/// GitHub did not start, for the account's billing.
const REFUSED: &str = include_str!("../checks/refused-for-billing.json");
/// A made-up answer for PR 23: its docs check ran and exited 1.
const FAILED: &str = include_str!("../checks/failed-on-code.json");

/// GitHub's answer for check runs, each a job by its id with how many steps it began, one without a step refused for
/// billing; null for one that is gone.
fn begun(runs: &[(&str, Option<u32>)]) -> Answer {
    let node = |(id, steps): &(&str, Option<u32>)| {
        steps.map_or("null".to_owned(), |steps| {
            let said = if steps == 0 { UNPAID } else { "" };
            let page = "https://github.com/acme/site/actions/runs/7/job/9";
            check_run(id, steps, page, said)
        })
    };
    let nodes: Vec<String> = runs.iter().map(node).collect();
    Answer::ok(format!(r#"{{"data": {{"nodes": [{}]}}}}"#, nodes.join(",")))
}

/// What GitHub notes on a job that it did not start, for the account's billing.
const UNPAID: &str = "The job was not started because recent account payments have failed or your spending limit needs to be increased.";

/// The check run `id` of the run 7 with the number 9, `steps`, its `page` and what GitHub `said` first of it.
fn check_run(id: &str, steps: u32, page: &str, said: &str) -> String {
    format!(
        r#"{{"id": "{id}", "databaseId": 9, "detailsUrl": "{page}", "steps": {{"totalCount": {steps}}},
        "annotations": {{"nodes": [{{"message": "{said}"}}]}},
        "checkSuite": {{"workflowRun": {{"databaseId": 7}}}}}}"#
    )
}

/// GitHub's answer for the three failed runs of [`REFUSED`], each a job without a step of which it said what `said` holds.
fn unbegun(said: [&str; 3]) -> Answer {
    let page = "https://github.com/acme/site/actions/runs/7/job/9";
    let runs = ["run-1", "run-2", "run-3"].iter().zip(said);
    let nodes: Vec<String> = runs
        .map(|(id, said)| check_run(id, 0, page, said))
        .collect();
    Answer::ok(format!(r#"{{"data": {{"nodes": [{}]}}}}"#, nodes.join(",")))
}

/// A job that GitHub never started for another reason, such as a deployment that a person refused, is red. Breaks: take each
/// job without a step for one refused for billing, or give it no name of its own.
#[test]
fn a_job_never_started_for_another_reason_is_red() {
    let pr = reference("https://github.com/acme/site/pull/64");
    for (said, refused, unstarted) in [
        (
            [""; 3],
            &[][..],
            &["Unit tests", "Benchmarks", "Release build"][..],
        ),
        (
            [UNPAID, "", UNPAID],
            &["Unit tests", "Release build"],
            &["Benchmarks"],
        ),
    ] {
        let script = ScriptedGh::new(&[Answer::ok(REFUSED), unbegun(said)]);
        let read = script
            .gh()
            .checks(slice::from_ref(&pr))
            .and_then(Answers::whole);
        let ci = &read.expect("the checks")[&pr];
        assert_eq!(ci.refused, refused);
        assert_eq!(ci.unstarted, unstarted);
        assert!(ci.red());
        // The first run alone tells when it ended.
        assert_eq!(ci.failed.is_some(), said[0].is_empty());
    }
}

/// A job GitHub never started for the account's billing reads failed and refused, and its PR is not red; one that ran and
/// failed is red. Break: ask nothing of a failed run, and PR 64 reads red though none of its code ran.
#[test]
fn a_job_refused_for_billing_is_not_red() {
    let pr = "https://github.com/acme/site/pull/64";
    let script = ScriptedGh::new(&[Answer::ok(REFUSED), unbegun([UNPAID; 3])]);
    let checks = script
        .gh()
        .checks(&[reference(pr)])
        .and_then(Answers::whole)
        .expect("the checks");
    let ci = &checks[&reference(pr)];
    assert_eq!(ci.state, Some(RollupState::Failure));
    assert_eq!(ci.failing, ["Unit tests", "Benchmarks", "Release build"]);
    assert_eq!(ci.refused, ci.failing);
    assert_eq!(ci.unstarted, [""; 0]);
    assert!(!ci.red());
    let query = script.query(1);
    assert!(
        query.contains(r#"nodes(ids: ["run-1", "run-2", "run-3"])"#),
        "{query}"
    );
    assert!(query.contains("steps(first: 1) { totalCount }"), "{query}");
    assert!(query.contains("annotations(first: 1)"), "{query}");

    let pr = "https://github.com/acme/site/pull/23";
    let checks = ScriptedGh::new(&[Answer::ok(FAILED), begun(&[("run-1", Some(4))])])
        .gh()
        .checks(&[reference(pr)])
        .and_then(Answers::whole)
        .expect("the checks");
    let ci = &checks[&reference(pr)];
    assert_eq!(
        (ci.failing.as_slice(), ci.refused.as_slice()),
        (&["Docs check".to_owned()][..], &[][..])
    );
    assert!(ci.red());
}

/// A program may make a check run in the name of a workflow's run: it has no steps, and fails all the same. Two workflows may
/// each run a check of one name, and the one that ran failed. Breaks: take each check run without steps for a job that never
/// started, though GitHub's words on it speak of billing, or a name for refused where another check of it ran and failed, or
/// was not started for another reason.
#[test]
fn a_check_that_failed_is_not_hidden_by_one_that_never_started() {
    let pr = reference("https://github.com/acme/site/pull/64");
    let job = "https://github.com/acme/site/actions/runs/7/job/9";
    let made = "https://github.com/acme/site/runs/9";
    // Without suites of two workflows the newer check of a name stands for both.
    let of = |event: &str| {
        format!(
            r#""name": "Unit tests", "checkSuite": {{"id": "{event}", "app": null,
            "workflowRun": {{"event": "{event}", "workflow": {{"id": "checks"}}}}}},"#
        )
    };
    let named_twice = REFUSED
        .replace(r#""name": "Unit tests","#, &of("push"))
        .replace(r#""name": "Benchmarks","#, &of("pull_request"));
    for (checks, pages, steps, refused) in [
        (
            REFUSED,
            [made, job, job],
            [0, 0, 0],
            &["Benchmarks", "Release build"][..],
        ),
        (
            &named_twice,
            [job, job, job],
            [0, 3, 0],
            &["Release build"][..],
        ),
    ] {
        let runs = ["run-1", "run-2", "run-3"].iter().zip(pages).zip(steps);
        let nodes: Vec<String> = runs
            .map(|((id, page), steps)| check_run(id, steps, page, UNPAID))
            .collect();
        let told = format!(r#"{{"data": {{"nodes": [{}]}}}}"#, nodes.join(","));
        let script = ScriptedGh::new(&[Answer::ok(checks), Answer::ok(told)]);
        let read = script
            .gh()
            .checks(slice::from_ref(&pr))
            .and_then(Answers::whole);
        let ci = &read.expect("the checks")[&pr];
        assert_eq!(ci.refused, refused);
        assert!(ci.red());
    }
}

/// GitHub's rate limit pays the steps asked of each check of each PR as one connection more. Break: ask it in
/// checks.graphql, or send the second query with no id.
#[test]
fn a_head_with_no_failed_check_run_costs_one_query_without_steps() {
    let engine = reference("https://github.com/acme-labs/engine/pull/35");
    let script = ScriptedGh::new(&[Answer::ok(STATUSES)]);
    let ci = script
        .gh()
        .checks(slice::from_ref(&engine))
        .and_then(Answers::whole)
        .expect("the checks")[&engine]
        .clone();
    assert_eq!(ci.failing.len(), 2, "commit statuses, which hold no steps");
    assert_eq!(script.calls().len(), 1);
    assert!(!script.query(0).contains("steps"), "{}", script.query(0));
}

/// Break: read no error of the second query, and a job that never started reads as red code.
#[test]
fn checks_whose_steps_do_not_read_are_not_read() {
    let pr = reference("https://github.com/acme/site/pull/64");
    let script = ScriptedGh::new(&[Answer::ok(REFUSED), Answer::ok("{}")]);
    script
        .gh()
        .checks(&[pr])
        .expect_err("the steps did not read");
}

/// The ends of each PR come from one query, and a PR GitHub does not resolve has none. Break: ask one PR at a time.
#[test]
fn the_ends_of_many_prs_are_one_query() {
    let [one, gone] = [
        reference("https://github.com/acme/site/pull/1"),
        reference("https://github.com/acme/site/pull/2"),
    ];
    let [tip, head, parent] = ["c0ffee", "beef", "f00d"].map(commit_id);
    let answer = format!(
        r#"{{"data": {{"p0": {{"pullRequest": {{"baseRefName": "main", "baseRefOid": "{tip}", "newest": {{"nodes":
        [{{"commit": {{"oid": "{head}", "parents": {{"nodes": [{{"oid": "{parent}"}}]}}}}}}]}}}}}}, "p1": null}}}}"#
    );
    let script = ScriptedGh::new(&[Answer::ok(answer)]);
    let read = script
        .gh()
        .tips(&[one.clone(), gone])
        .and_then(Answers::whole)
        .expect("the ends");
    let base = Base {
        branch: "main".to_owned(),
        tip,
    };
    let parents = vec![parent];
    assert_eq!(
        read,
        [(
            one,
            Tips {
                base,
                head,
                parents
            }
        )]
        .into()
    );
    assert_eq!(script.calls().len(), 1);
}

/// Break: give a renamed file by its new path alone, or the first hundred files as all of them.
#[test]
fn the_paths_of_many_prs_are_one_query_that_tells_which_it_cannot_list() {
    let prs = [1, 2, 3, 4]
        .map(|n| reference(&format!("https://github.com/acme/site/pull/{n}")));
    let listed = |kind: &str, more: bool| {
        format!(
            r#"{{"pullRequest": {{"files": {{"nodes": [{{"path": "a.rs", "changeType": "ADDED"}},
            {{"path": "b.rs", "changeType": "{kind}"}}], "pageInfo": {{"hasNextPage": {more}}}}}}}}}"#
        )
    };
    let (plain, renamed, long) = (
        listed("DELETED", false),
        listed("RENAMED", false),
        listed("DELETED", true),
    );
    let answer = format!(
        r#"{{"data": {{"p0": {plain}, "p1": {renamed}, "p2": {long}, "p3": null}}}}"#
    );
    let script = ScriptedGh::new(&[Answer::ok(answer)]);
    let read = script
        .gh()
        .changed_paths(&prs)
        .and_then(Answers::whole)
        .expect("the paths");
    let [plain, renamed, long, _] = prs;
    let whole = ["a.rs", "b.rs"].map(str::to_owned).to_vec();
    assert_eq!(
        read,
        [(plain, Some(whole)), (renamed, None), (long, None)].into()
    );
    assert_eq!(script.calls().len(), 1);
}

/// A made-up answer for PR 48 of acme/tools: three runs of its head failed, the last of
/// them listed first.
const RUNS: &str = include_str!("../checks/runs-failed-apart.json");
/// A made-up answer for PR 35 of acme-labs/engine: two commit statuses failed, the later
/// listed first.
const STATUSES: &str = include_str!("../checks/statuses-failed-apart.json");

/// CI is red since the first of its failing checks ended: a check that fails after it leaves that time, a rerun moves
/// it. Break: read the last one's end, and each check that fails beside the first is a new failure; count the jobs
/// refused for billing, and a rerun beside one of them ends at the same time; ask the steps of a run that
/// passed, and it costs a connection. Beside it stands the last one's end: break it as the first's.
#[test]
fn ci_is_red_since_the_first_check_that_ran_and_failed() {
    let tools = "https://github.com/acme/tools/pull/48";
    let core = "https://github.com/acme-labs/engine/pull/35";
    let billed = "https://github.com/acme/site/pull/64";
    let first_ended =
        |steps| begun(&[("run-1", None), ("run-4", Some(4)), ("run-5", Some(steps))]);
    for (answers, pr, failed, last) in [
        (
            vec![Answer::ok(RUNS), first_ended(4)],
            tools,
            Some("2026-11-09T10:14:58+00:00"),
            Some("2026-11-09T10:15:42+00:00"),
        ),
        (
            vec![Answer::ok(RUNS), first_ended(0)],
            tools,
            Some("2026-11-09T10:15:11+00:00"),
            Some("2026-11-09T10:15:42+00:00"),
        ),
        (
            vec![Answer::ok(STATUSES)],
            core,
            Some("2026-12-02T07:30:05+00:00"),
            Some("2026-12-02T07:31:50+00:00"),
        ),
        (
            vec![Answer::ok(REFUSED), unbegun([UNPAID; 3])],
            billed,
            None,
            None,
        ),
    ] {
        let script = ScriptedGh::new(&answers);
        let checks = script
            .gh()
            .checks(&[reference(pr)])
            .and_then(Answers::whole)
            .expect("the checks");
        let [first, last] = [failed, last]
            .map(|at| at.map(|at| at.parse::<At>().expect("co's form of a time")));
        let ci = &checks[&reference(pr)];
        assert_eq!((ci.failed, ci.last_owed), (first, last), "{pr}");
        let query = script.query(0);
        assert!(
            query.contains("completedAt") && query.contains("createdAt"),
            "{query}"
        );
        if pr == tools {
            let steps = script.query(1);
            assert!(
                steps.contains(r#"(ids: ["run-1", "run-4", "run-5"])"#),
                "{steps}"
            );
        }
    }
}

/// A made-up answer for PR 31: one machine's first try was cancelled, `lints` was cancelled once and failed once, `docs`
/// runs, `tests on windows` waits for a machine, GitHub gave `nightly` up, and the base's rules require `ci` and `sign-off`.
const CANCELLED: &str = include_str!("../checks/cancelled-try.json");

/// GitHub's answer for the checks of a request into `main` of a repository whose default branch is `default`.
fn into_main(default: &str) -> Answer {
    let named =
        |branch: &str| format!("\"defaultBranchRef\": {{ \"name\": {branch:?} }}");
    Answer::ok(CANCELLED.replace(&named("main"), &named(default)))
}

/// The settings name what tests a head that goes into the default branch of its repository. Break: name it for every
/// branch, or for every repository.
#[test]
fn a_head_is_tested_by_the_jobs_the_settings_name_for_its_repository() {
    let pr = reference("https://github.com/acme/site/pull/31");
    let row = |repo: &str, job: &str| {
        format!(
            "[[main]]\nrepo = {repo:?}\nworkflows = {{ \"ci.yml\" = {job:?} }}\nrepair = \"30m\"\n"
        )
    };
    let rows = [row("acme/site", "whole"), row("acme/tools", "tools")];
    let mains = MainRow::read(&rows.concat()).expect("the rows");
    for (default, tests) in [("main", vec!["whole"]), ("next", vec![])] {
        let script = ScriptedGh::new(&[into_main(default), begun(&[])]);
        let mains = mains.clone();
        let checks = script
            .gh()
            .testing_by(move || mains.clone())
            .checks(slice::from_ref(&pr))
            .and_then(Answers::whole);
        assert_eq!(checks.expect("the checks")[&pr].tests, tests, "{default}");
    }
}

/// Two rows of one repository name the same branch, whatever each says. Break: take the jobs of both.
#[test]
fn a_repository_has_one_row() {
    let row = |branch: &str| {
        format!(
            "[[main]]\nrepo = \"acme/site\"\nbranch = {branch:?}\nworkflows = {{ \"ci.yml\" = \"ci\" }}\nrepair = \"30m\"\n"
        )
    };
    let refused = MainRow::read(&[row("main"), row("release")].concat())
        .expect_err("two rows")
        .to_string();
    assert!(
        refused.contains("names acme/site twice") && refused.contains("default branch"),
        "{refused}"
    );
}

/// The checks that the settings require for a repository stand in place of those that the rules of its default branch name at
/// GitHub. A row that names none, one of another repository, and a request into another branch leave GitHub's; a branch that
/// the row names decides nothing. Break: add them to GitHub's, or read each row for every base.
#[test]
fn the_settings_name_the_required_checks_over_github() {
    let pr = reference("https://github.com/acme/site/pull/31");
    let required = |repo: &str, default: &str, named: &str| {
        let row = format!(
            "[[main]]\nrepo = {repo:?}\nworkflows = {{}}\nrepair = \"30m\"\n{named}"
        );
        let mains = MainRow::read(&row).expect("the row");
        let script = ScriptedGh::new(&[into_main(default), begun(&[])]);
        let checks = script
            .gh()
            .testing_by(move || mains.clone())
            .checks(slice::from_ref(&pr))
            .and_then(Answers::whole);
        checks.expect("the checks")[&pr].required.clone()
    };
    let named = "required = [\"docs\"]\n";
    let at_github = required("acme/site", "main", "");
    assert!(!at_github.is_empty() && at_github != ["docs"]);
    assert_eq!(required("acme/site", "main", named), ["docs"]);
    let elsewhere = format!("branch = \"next\"\n{named}");
    assert_eq!(required("acme/site", "main", &elsewhere), ["docs"]);
    assert_eq!(required("acme/site", "next", named), at_github);
    assert_eq!(required("acme/tools", "main", named), at_github);
}

/// A cancelled check is told from a failed one, one that runs from both, and the rules' checks are named whether they
/// run or not. One that started after the last failure is owed since its start. Break: drop `baseRef` from
/// checks.graphql; count a check that also failed as cancelled, or a cancelled one as never started; take the time of the
/// failed ones alone; or drop `status` from the query, and a check that waits seems to run; or count a completed status
/// alone as no end, and one that GitHub gave up seems to run.
#[test]
fn a_heads_checks_tell_the_cancelled_the_running_and_the_required() {
    let pr = reference("https://github.com/acme/site/pull/31");
    // It was cancelled before it got a machine.
    let unbegun = begun(&[("run-2", Some(0))]);
    let script = ScriptedGh::new(&[Answer::ok(CANCELLED), unbegun]);
    let ci = script
        .gh()
        .checks(slice::from_ref(&pr))
        .and_then(Answers::whole)
        .expect("the checks")[&pr]
        .clone();
    assert_eq!(ci.failing, ["tests on macos", "lints"]);
    assert_eq!(ci.cancelled, ["tests on macos"]);
    assert_eq!((ci.refused.len(), ci.unstarted.len()), (0, 0));
    // One that GitHub gave up told nothing, so a merge still waits for it.
    assert_eq!(ci.running, ["nightly", "tests on windows", "docs"]);
    let at =
        |time: &str| -> Option<At> { Some(time.parse().expect("co's form of a time")) };
    let stands = |name: &str| {
        ci.checks
            .iter()
            .rfind(|check| check.name == name)
            .map(|check| check.stands)
    };
    assert_eq!(
        stands("tests on windows"),
        Some(CheckStands::Waits(at("2026-12-02T07:31:20+00:00")))
    );
    assert_eq!(
        stands("docs"),
        Some(CheckStands::Runs(at("2026-12-02T07:33:10+00:00")))
    );
    let (started, ended) = (
        at("2026-12-02T07:30:05+00:00"),
        at("2026-12-02T07:32:40+00:00"),
    );
    let over = |outcome, started, ended| {
        Some(CheckStands::Ended {
            outcome,
            started,
            ended,
        })
    };
    assert_eq!(stands("lints"), over(Some(Outcome::Failed), started, ended));
    let (started, ended) = (
        at("2026-12-01T07:31:20+00:00"),
        at("2026-12-02T07:31:20+00:00"),
    );
    assert_eq!(stands("nightly"), over(None, started, ended));
    assert_eq!(ci.last_owed, at("2026-12-02T07:33:10+00:00"));
    assert_eq!(ci.required, ["ci", "sign-off"]);
    let query = script.calls()[0].last().cloned().expect("the query");
    assert!(
        query.contains("requiredStatusChecks { context }"),
        "{query}"
    );
    assert!(
        query.split_whitespace().any(|field| field == "status"),
        "{query}"
    );
}

/// A made-up answer for PRs 51 to 56, whose heads each ran their checks twice; on the last two, `tests` runs anew and
/// `ci`, which waits for it, is not listed again yet. On the last, the first `ci` started after the new `tests`.
const RAN_AGAIN: &str = include_str!("../checks/ran-again.json");

/// The newest run of a check speaks for it: a head passes once the run after a cancelled one passed, fails when its
/// newest was cancelled, and waits while its newest waits or is still to come. One workflow's run never stands for
/// another's of the same name. Break: judge every run; take the last one listed; tell checks apart by name alone; keep
/// the checks of a suite a newer one took over; or order the suites by their checks' starts.
#[test]
fn the_newest_run_of_a_check_speaks_for_it() {
    let prs = [51, 52, 53, 54, 55, 56]
        .map(|number| reference(&format!("https://github.com/acme/site/pull/{number}")));
    let script = ScriptedGh::new(&[Answer::ok(RAN_AGAIN), begun(&[])]);
    let checks = script
        .gh()
        .checks(&prs)
        .and_then(Answers::whole)
        .expect("the checks");
    let stands: Vec<_> = prs
        .iter()
        .map(|pr| {
            (
                checks[pr].required_checks().to_string(),
                checks[pr].outcome(),
            )
        })
        .collect();
    let stood = |says: &str, outcome| (says.to_owned(), outcome);
    assert_eq!(
        stands,
        [
            stood("passed", Some(Outcome::Passed)),
            stood("FAILED: ci", Some(Outcome::Failed)),
            stood("still running: ci", None),
            stood("FAILED: ci", Some(Outcome::Failed)),
            stood("still running: ci", None),
            stood("still running: ci", None),
        ]
    );
    assert!(checks[&prs[0]].failing.is_empty(), "{:?}", checks[&prs[0]]);
    assert!(
        script
            .query(0)
            .contains("workflowRun { event workflow { id } }")
    );
}

/// A made-up answer for PRs 61 to 66 and 68, each head with a sign-off check that passed: a workflow that has listed no job
/// yet; one whose listed job passed while others are to come; one through while a second waits; all through beside
/// another app's suite that never runs; an older run of a workflow left open beside its newer one; a first workflow and
/// no check at all; and one whose listed job runs.
const TO_COME: &str = include_str!("../checks/workflows-to-come.json");

/// A head has passed only once each workflow started for it has ended, also one of which the rollup lists nothing yet.
/// Break: take the rollup's word; count another app's suite; judge every run of a workflow; or name one
/// beside its own job that runs.
#[test]
fn a_head_passes_once_each_of_its_workflows_ended() {
    let prs = [61, 62, 63, 64, 65, 66, 68]
        .map(|number| reference(&format!("https://github.com/acme/site/pull/{number}")));
    let script = ScriptedGh::new(&[Answer::ok(TO_COME)]);
    let checks = script
        .gh()
        .checks(&prs)
        .and_then(Answers::whole)
        .expect("the checks");
    let stands: Vec<_> = prs
        .iter()
        .map(|pr| {
            (
                checks[pr].required_checks().to_string(),
                checks[pr].outcome(),
            )
        })
        .collect();
    let stood = |says: &str, outcome| (says.to_owned(), outcome);
    assert_eq!(
        stands,
        [
            stood("still running: workflow CI", None),
            stood("still running: workflow CI", None),
            stood("still running: workflow Browsers", None),
            stood("passed", Some(Outcome::Passed)),
            stood("passed", Some(Outcome::Passed)),
            stood("still running: workflow CI", None),
            stood("still running: tests", None),
        ]
    );
}

/// A made-up answer for PRs 71 to 73, whose workflow skipped `browsers` while each was a draft: nothing ran since; it runs
/// since the PR is ready; and it passed there.
const SKIPPED: &str = include_str!("../checks/skipped-on-a-draft.json");

/// A check that a draft skipped tests nothing, though GitHub counts it as passed, and says nothing beside the newer one of
/// the same head. Breaks: take a skipped check for one that passed; or ask that each one of the name passed.
#[test]
fn a_check_skipped_on_a_draft_has_not_passed() {
    let prs = [71, 72, 73]
        .map(|number| reference(&format!("https://github.com/acme/site/pull/{number}")));
    let script = ScriptedGh::new(&[Answer::ok(SKIPPED)]);
    let checks = script
        .gh()
        .checks(&prs)
        .and_then(Answers::whole)
        .expect("the checks");
    let passed = prs.each_ref().map(|pr| checks[pr].has_passed("browsers"));
    assert_eq!(passed, [false, false, true]);
}

/// GitHub gave each of these answers for a page that was merged and for a request that is open; only names were changed, and
/// lists cut. A request that was a draft first has `browsers` twice at one head: skipped, then passed. Breaks, each
/// in turn: judge the skipped run of a workflow beside its newer one; or read the link of a request from another field.
#[test]
fn what_proves_a_page_reads_as_github_gives_it() {
    let site = repo("acme/site");
    let asked = |answer: &str| ScriptedGh::new(&[Answer::ok(answer)]);
    let pr = reference("https://github.com/acme/site/pull/244");
    let head = sha("450bc45e6f9e2d7d11535ebae651a18aa4013527");

    let ready = asked(include_str!("fixtures/ready-after-a-draft.json"));
    let checks = ready
        .gh()
        .checks(slice::from_ref(&pr))
        .and_then(Answers::whole)
        .expect("the checks");
    let ci = &checks[&pr];
    assert_eq!(ci.head, head);
    assert!(ci.has_passed("ci") && ci.has_passed("browsers"), "{ci:?}");
    assert!(!ci.has_passed("Tests"), "the draft skipped it: {ci:?}");

    let rev = sha("0ff0ed5dbabfffab11fc959175e6c1012fb71ace");
    let landed = asked(include_str!("fixtures/landed.json"));
    let landed = landed
        .gh()
        .merged(&site, rev.as_str(), None)
        .expect("the commits");
    assert_eq!(
        landed[0],
        Landed {
            commit: rev,
            tree: sha("e14297408545bf7d2f0e490f990d7894ba7c1672"),
            parent: Some(sha("540ff87ea0b739ad7f5bec097ac6c2cf729456e7")),
            pr: Some(pr.clone()),
        }
    );

    let open = |answer: &str| asked(answer).gh().open_pr(&site, "bo/search-page");
    let listed = open(include_str!("fixtures/listed.json")).expect("the list");
    let link = reference("https://github.com/acme/site/pull/1640");
    assert_eq!(listed, Some(link));
    assert_eq!(open("[]").expect("an empty list"), None);

    let viewed = asked(include_str!("fixtures/viewed.json"));
    let viewed = viewed
        .gh()
        .pull_request(Some(&pr.to_string()), None, Path::new("."))
        .expect("the request");
    assert_eq!((viewed.reference, viewed.head_sha), (pr, head));
    assert_eq!((viewed.state, viewed.draft), (PrState::Merged, false));
}

/// Right after a push GitHub may leave a suite of the head empty: that request is not told yet, and the others are. Breaks:
/// refuse the whole answer; or pass over the empty suite, and a head whose workflow starts reads as passed.
#[test]
fn a_suite_without_an_answer_leaves_its_own_request_untold() {
    let prs = [61, 62, 63, 64, 65, 66, 68]
        .map(|number| reference(&format!("https://github.com/acme/site/pull/{number}")));
    // The request whose checks all passed.
    let id = TO_COME.find("\"s-640\"").expect("its suite");
    let from = TO_COME[..id].rfind('{').expect("its start");
    let to = id + TO_COME[id..].find('}').expect("its end") + 1;
    let answer = [&TO_COME[..from], "null", &TO_COME[to..]].concat();
    let script = ScriptedGh::new(&[Answer::ok(&answer)]);

    let (told, unread) = script.gh().checks(&prs).expect("the checks").apart();

    let empty = &prs[3];
    let others: Vec<_> = prs.iter().filter(|pr| *pr != empty).collect();
    assert_eq!(told.keys().collect::<Vec<_>>(), others);
    assert_eq!(unread.prs().collect::<Vec<_>>(), [empty]);
    let why = unread.why(empty).expect("why");
    assert_eq!(why.to_string(), "GitHub has not told it yet");
    assert!(!why.answered(), "it is asked again");
}

/// A check of another app may end before GitHub has made the push's first workflow. Break: call a head without a
/// workflow passed while its checks are fresh; or wait for a workflow for ever.
#[test]
fn a_fresh_head_waits_for_its_first_workflow() {
    let pr = reference("https://github.com/acme/site/pull/67");
    let ended_ago = |ago: Duration| {
        let ended = SystemClock.now() - ago;
        let script = ScriptedGh::new(&[Answer::ok(
            SIGNED_OFF.replace("2026-12-25T05:08:16Z", &ended.to_string()),
        )]);
        let checks = script
            .gh()
            .checks(slice::from_ref(&pr))
            .and_then(Answers::whole)
            .expect("the checks");
        (
            checks[&pr].required_checks().to_string(),
            checks[&pr].outcome(),
        )
    };
    assert_eq!(
        ended_ago(Duration::ZERO),
        ("still running: the first workflow".to_owned(), None)
    );
    assert_eq!(
        ended_ago(Duration::from_secs(120)),
        ("passed".to_owned(), Some(Outcome::Passed))
    );
}

/// The required checks alone say how a head stands: the ones the rules require; without rules each that ran,
/// whatever it is called; and beside them the ones that test the change. Break: read the rollup's own state; take one
/// check for the only one by its name; count a check the head does not run yet as passed, a required one or one that
/// tests the change; or let those that test the change stand in place of the others.
#[test]
fn the_required_checks_of_a_head_decide_how_it_stands() {
    let names = |names: &[&str]| -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    };
    let head =
        |required: &[&str], failing: &[&str], running: &[&str], passed: &[&str]| Ci {
            required: names(required),
            failing: names(failing),
            running: names(running),
            passed: names(passed),
            ..ci_at("3b9ad07c", Some(RollupState::Failure), "feature", "main")
        };
    for (ci, stands, says) in [
        (
            head(&["ci"], &["macos"], &[], &["ci"]),
            RequiredChecks::Passed,
            "passed",
        ),
        (
            head(&[], &["macos"], &[], &["ci"]),
            RequiredChecks::Failed(names(&["macos"])),
            "FAILED: macos",
        ),
        (
            head(&[], &[], &[], &["site"]),
            RequiredChecks::Passed,
            "passed",
        ),
        (
            head(&["ci", "site"], &["ci"], &["site"], &[]),
            RequiredChecks::Failed(names(&["ci"])),
            "FAILED: ci",
        ),
        (
            head(&[], &["site"], &[], &["api"]),
            RequiredChecks::Failed(names(&["site"])),
            "FAILED: site",
        ),
        (
            head(&["ci", "site"], &[], &["site"], &["api"]),
            RequiredChecks::Running(names(&["ci", "site"])),
            "still running: ci, site",
        ),
        (
            Ci {
                state: None,
                ..head(&["ci"], &[], &[], &[])
            },
            RequiredChecks::Absent(names(&["ci"])),
            "none at this head",
        ),
        (
            Ci {
                cancelled: names(&["ci"]),
                ..head(&["ci"], &["ci"], &[], &["ci"])
            },
            RequiredChecks::Failed(names(&["ci"])),
            "FAILED: ci",
        ),
        (
            Ci {
                tests: names(&["ci"]),
                ..head(&[], &[], &[], &["DCO"])
            },
            RequiredChecks::Untested(names(&["ci"])),
            "not tested yet: ci",
        ),
        (
            Ci {
                tests: names(&["ci"]),
                state: None,
                ..head(&[], &[], &[], &[])
            },
            RequiredChecks::Untested(names(&["ci"])),
            "not tested yet: ci",
        ),
        (
            Ci {
                tests: names(&["ci"]),
                ..head(&[], &[], &["ci"], &["DCO"])
            },
            RequiredChecks::Running(names(&["ci"])),
            "still running: ci",
        ),
        (
            Ci {
                tests: names(&["ci"]),
                ..head(&[], &["site"], &[], &["DCO", "ci"])
            },
            RequiredChecks::Failed(names(&["site"])),
            "FAILED: site",
        ),
        (
            Ci {
                tests: names(&["whole"]),
                ..head(&[], &["format"], &[], &["DCO", "whole"])
            },
            RequiredChecks::Failed(names(&["format"])),
            "FAILED: format",
        ),
        (
            Ci {
                tests: names(&["whole"]),
                ..head(&["DCO"], &[], &["whole"], &["DCO"])
            },
            RequiredChecks::Running(names(&["whole"])),
            "still running: whole",
        ),
    ] {
        assert_eq!(ci.required_checks(), stands, "{ci:?}");
        assert_eq!(stands.to_string(), says);
    }
}

/// A check that ran and failed beside runs GitHub refused keeps the PR red; a red rollup that names no failing check
/// stays red.
#[test]
fn a_failure_beside_a_refused_run_is_red() {
    let pr = "https://github.com/acme/site/pull/64";
    let checks = ScriptedGh::new(&[Answer::ok(REFUSED), unbegun([UNPAID; 3])])
        .gh()
        .checks(&[reference(pr)])
        .and_then(Answers::whole)
        .expect("the checks");
    let refused = checks[&reference(pr)].clone();
    let beside = Ci {
        failing: [refused.failing.clone(), vec!["Docs check".to_owned()]].concat(),
        ..refused.clone()
    };
    assert!(beside.red());
    let unnamed = Ci {
        failing: Vec::new(),
        refused: Vec::new(),
        ..refused
    };
    assert!(unnamed.red());
}

/// GitHub lists a labelled PR among the issues, and its link keeps the repo's own case, while co names it lowercase. Break: the link compared with case.
#[test]
fn an_issue_of_a_repo_named_in_capitals_is_read() {
    let script = ScriptedGh::new(&[Answer::ok(
        r#"[{"number": 8, "html_url": "https://github.com/Acme/Tools/pull/8", "pull_request": {"url": "https://api.github.com/repos/Acme/Tools/pulls/8"}},
            {"number": 7, "html_url": "https://github.com/Acme/Tools/issues/7"}]"#,
    )]);
    let issues = script
        .gh()
        .issues(&repo("acme/tools"), "red-team", "app")
        .expect("the issues");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].number, 7);
}

/// An issue number past its range is an answer of the wrong shape, not issue 0. Break: `parse().unwrap_or_default()`.
#[test]
fn an_issue_number_past_its_range_is_a_shape_error() {
    let past = "123456789012345678901";
    let script = ScriptedGh::new(&[Answer::ok(format!(
        r#"[{{"number": {past}, "html_url": "https://github.com/Acme/Tools/issues/{past}"}}]"#
    ))]);
    let issues = script.gh().issues(&repo("acme/tools"), "red-team", "app");
    assert!(
        matches!(issues, Err(GitHubError::Shape { .. })),
        "{issues:?}"
    );
}
