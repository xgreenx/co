//! Each read runs on the login its query needs: the App's, where it is installed and sees the whole answer, else the
//! one `gh` holds.

use co_core::{
    PrState,
    PullRequestRef,
};
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::{
    Answers,
    GitHub,
    GitHubError,
    OpenHead,
    ReadTokens,
};

use crate::repo;

const URL: &str = "https://github.com/acme/r/pull/7";
const OTHER: &str = "https://github.com/acme/r/pull/8";
/// A PR of an account the App is not on.
const ELSEWHERE: &str = "https://github.com/else/r/pull/9";
const APP: &str = "reads-acme";
/// The login `gh` holds.
const HOLDER: &str = "";
const LIMITED: &str = "gh: API rate limit already exceeded for installation ID 1.";
const REFUSED: &str = "Resource not accessible by integration";

/// An App that is installed on `acme` alone.
struct Installed;

impl ReadTokens for Installed {
    fn token(&self, account: &str) -> Option<String> {
        (account == "acme").then(|| APP.to_owned())
    }
}

fn prs(urls: &[&str]) -> Vec<PullRequestRef> {
    urls.iter()
        .map(|url| url.parse().expect("a PR link"))
        .collect()
}

/// An open PR of `settled.graphql` by a person GitHub ties to the repository by `association`.
fn settled(title: &str, association: &str) -> String {
    format!(
        r#"{{"pullRequest": {{"state": "OPEN", "title": "{title}", "author": {{"login": "bo", "__typename": "User"}},
            "authorAssociation": "{association}", "mergedAt": null, "mergedBy": null, "closedAt": null,
            "baseRefName": "main", "headRefName": "b", "isCrossRepository": false, "headRefOid": "cccccccccccccccccccccccccccccccccccccccc",
            "changedFiles": 3, "additions": 10, "deletions": 2, "mergeCommit": null}}}}"#
    )
}

/// A post of a person GitHub ties to the repository by `association`: a comment, or a review where `submitted`.
fn post(association: &str, submitted: bool) -> String {
    let rest = if submitted {
        r#""submittedAt": "2026-11-01T10:00:00Z", "comments": {"totalCount": 0}"#
    } else {
        r#""createdAt": "2026-11-01T10:00:00Z""#
    };
    format!(
        r#"{{"author": {{"login": "bo", "__typename": "User"}}, "authorAssociation": "{association}", "url": "c", "body": "Why?", {rest}}}"#
    )
}

/// A PR of `activity.graphql` with one comment and one review: the ties of who opened it, commented and reviewed.
fn activity([opener, commenter, reviewer]: [&str; 3]) -> String {
    format!(
        r#"{{"pullRequest": {{"author": {{"login": "cy", "__typename": "User"}}, "authorAssociation": "{opener}",
            "commits": {{"nodes": []}}, "comments": {{"nodes": [{}]}}, "reviews": {{"nodes": [{}]}}}}}}"#,
        post(commenter, false),
        post(reviewer, true)
    )
}

/// An open PR of `head.graphql` by a person GitHub ties to the repository by `association`.
fn head(association: &str) -> String {
    format!(
        r#"{{"pullRequest": {{"headRefOid": "cccccccccccccccccccccccccccccccccccccccc", "title": "Keys",
            "createdAt": "2026-12-17T08:00:00Z", "readied": {{"nodes": []}}, "additions": 1, "deletions": 0,
            "changedFiles": 1, "state": "OPEN", "isDraft": false, "headRefName": "b", "isCrossRepository": false, "author": {{"login": "bo", "__typename": "User"}},
            "authorAssociation": "{association}", "baseRefName": "main", "timelineItems": {{"nodes": []}},
            "reviewRequests": {{"nodes": []}}, "requests": {{"nodes": []}}}}}}"#
    )
}

/// GitHub's answer for the PRs of one query, in its order.
fn batch(prs: &[String]) -> Answer {
    let fields: Vec<String> = prs
        .iter()
        .enumerate()
        .map(|(i, pr)| format!(r#""p{i}": {pr}"#))
        .collect();
    Answer::ok(format!(r#"{{"data": {{{}}}}}"#, fields.join(", ")))
}

/// Break: read every query on the login `gh` holds.
#[test]
fn a_read_runs_as_the_app_where_it_is_installed() {
    let script = ScriptedGh::new(&[Answer::ok(r#"{"default_branch": "main"}"#)]);
    let gh = script.gh().reading_with(Installed);
    for name in ["acme/r", "else/r"] {
        assert_eq!(
            gh.repo_default_branch(&repo(name)).expect("an answer"),
            "main"
        );
    }
    assert_eq!(script.tokens(), [APP, HOLDER]);
}

/// One query of several accounts is one for each login. Break: hand the App's token to a batch of any account.
#[test]
fn a_batch_asks_each_login_for_its_own_accounts() {
    let script = ScriptedGh::new(&[
        batch(&[settled("ours", "MEMBER")]),
        batch(&[settled("theirs", "MEMBER")]),
    ]);
    let read = script
        .gh()
        .reading_with(Installed)
        .settlements(&prs(&[ELSEWHERE, URL]))
        .and_then(Answers::whole)
        .expect("both");
    assert_eq!(script.tokens(), [APP, HOLDER]);
    assert_eq!(read[&prs(&[URL])[0]].title.text, "ours");
    assert_eq!(read[&prs(&[ELSEWHERE])[0]].title.text, "theirs");
}

/// GitHub calls a member who shows the membership to nobody a contributor or a stranger, to the App alone. Break: take
/// the App's word, and a colleague's PR is an outsider's.
#[test]
fn whom_the_app_takes_for_an_outsider_the_other_login_is_asked_of() {
    for stranger in ["CONTRIBUTOR", "NONE"] {
        let script = ScriptedGh::new(&[
            batch(&[settled("a", "MEMBER"), settled("b", stranger)]),
            batch(&[settled("b", "MEMBER")]),
        ]);
        let read = script
            .gh()
            .reading_with(Installed)
            .settlements(&prs(&[URL, OTHER]))
            .and_then(Answers::whole)
            .expect("both");
        assert_eq!(script.tokens(), [APP, HOLDER]);
        assert!(
            !script.calls()[1].concat().contains("number: 7"),
            "the member's PR is read"
        );
        assert!(read.values().all(|pr| !pr.title.outside), "{stranger}");
    }
}

/// Break: ask only who opened the PR, only the comments, or only the reviews; the note of a colleague is then an
/// outsider's.
#[test]
fn a_poster_the_app_takes_for_an_outsider_is_asked_of_on_the_other_login() {
    let member = "MEMBER";
    for ties in [
        ["NONE", member, member],
        [member, "NONE", member],
        [member, member, "NONE"],
    ] {
        let script =
            ScriptedGh::new(&[batch(&[activity(ties)]), batch(&[activity([member; 3])])]);
        let read = script
            .gh()
            .reading_with(Installed)
            .activity(&prs(&[URL]))
            .and_then(Answers::whole)
            .expect("the activity");
        assert_eq!(script.tokens(), [APP, HOLDER], "{ties:?}");
        let notes: Vec<bool> = read
            .values()
            .flat_map(|pr| &pr.notes)
            .map(|note| note.member)
            .collect();
        assert_eq!(notes, [true, true], "{ties:?}");
    }
}

/// Break: take the App's word, and the head is an outsider's.
#[test]
fn a_heads_opener_the_app_takes_for_an_outsider_is_asked_of_on_the_other_login() {
    let script =
        ScriptedGh::new(&[batch(&[head("CONTRIBUTOR")]), batch(&[head("MEMBER")])]);
    let read = script
        .gh()
        .reading_with(Installed)
        .heads(&prs(&[URL]))
        .and_then(Answers::whole)
        .expect("the head");
    assert_eq!(script.tokens(), [APP, HOLDER]);
    assert!(read.values().all(|head| head.member));
}

/// The checks of a head hold commit statuses, which no token of the App's reads: they would read as none, and a red PR
/// as one that may merge. Break: let the App read `ChecksRaw`.
#[test]
fn checks_are_read_on_the_login_gh_holds() {
    let script = ScriptedGh::new(&[Answer::ok(r#"{"data": {}}"#)]);
    script
        .gh()
        .reading_with(Installed)
        .checks(&prs(&[URL]))
        .and_then(Answers::whole)
        .expect("an answer");
    assert_eq!(script.tokens(), [HOLDER]);
}

/// Break: take a refused part for an empty one, and a head whose checks GitHub refuses reads as one without any.
#[test]
fn a_pr_a_part_of_which_github_refuses_is_not_read() {
    let pr = r#"{"pullRequest": {"title": "Keep a deal", "changedFiles": 3, "additions": 10, "deletions": 2, "headRefName": "b", "baseRefName": "main", "baseRef": null, "isCrossRepository": false,
        "author": null, "isDraft": false, "head": {"nodes": [{"commit": {"oid": "cccccccccccccccccccccccccccccccccccccccc", "statusCheckRollup": null}}]}}}"#;
    let answer = |errors: &str| Answer {
        code: 1,
        ..Answer::ok(format!(
            r#"{{"data": {{"p0": {pr}}}, "errors": [{errors}]}}"#
        ))
    };
    let refused = format!(
        r#"{{"type": "FORBIDDEN", "path": ["p0", "pullRequest", "head", "nodes", 0, "commit", "statusCheckRollup"],
            "message": "{REFUSED}"}}"#
    );
    for (errors, read) in [("", 1), (refused.as_str(), 0)] {
        let script = ScriptedGh::new(&[answer(errors)]);
        assert_eq!(
            script
                .gh()
                .reading_with(Installed)
                .checks(&prs(&[URL]))
                .and_then(Answers::whole)
                .expect("an answer")
                .len(),
            read,
            "{errors}"
        );
    }
}

/// A repository the App was not given looks to it like none. Break: take its 404, or its null, for GitHub's answer.
#[test]
fn what_github_does_not_show_the_app_the_other_login_is_asked_for() {
    let script = ScriptedGh::new(&[
        Answer::failed("gh: Not Found (HTTP 404)"),
        Answer::ok(r#"{"default_branch": "main"}"#),
        batch(&["null".to_owned()]),
        batch(&[settled("a", "MEMBER")]),
        Answer::ok(r#"{"data": {"repository": null}}"#),
        Answer::ok(
            r#"{"data": {"repository": {"commit": {"oid": "cccccccccccccccccccccccccccccccccccccccc"}, "file": {"text": "t"}}}}"#,
        ),
    ]);
    let gh = script.gh().reading_with(Installed);
    assert_eq!(
        gh.repo_default_branch(&repo("acme/r")).expect("an answer"),
        "main"
    );
    assert_eq!(
        gh.settlements(&prs(&[URL]))
            .and_then(Answers::whole)
            .expect("an answer")
            .len(),
        1
    );
    let text = gh
        .file_text(&repo("acme/r"), "a.txt", "main")
        .expect("an answer");
    assert_eq!(text.as_deref(), Some("t"));
    assert_eq!(script.tokens(), [APP, HOLDER, APP, HOLDER, APP, HOLDER]);
}

/// Break: ask the other login after any refusal of the App's, and a query it may not read counts against that login
/// unseen.
#[test]
fn a_query_the_app_may_not_read_is_an_error() {
    let script = ScriptedGh::new(&[Answer::failed(format!("gh: {REFUSED} (HTTP 403)"))]);
    let refused = script
        .gh()
        .reading_with(Installed)
        .repo_default_branch(&repo("acme/r"))
        .expect_err("a refusal");
    assert!(refused.to_string().contains(REFUSED), "{refused}");
    assert_eq!(script.tokens(), [APP]);
}

/// Break: pause a limit for both logins, or let the daemon's reads use up the other login's too.
#[test]
fn the_app_s_limit_stops_its_own_reads_alone() {
    let script = ScriptedGh::new(&[
        Answer::failed(LIMITED),
        Answer::ok(r#"{"default_branch": "main"}"#),
    ]);
    let gh = script.gh().reading_with(Installed);
    gh.repo_default_branch(&repo("acme/r"))
        .expect_err("a refusal");
    let paused = gh
        .repo_default_branch(&repo("acme/r"))
        .expect_err("a pause");
    assert!(matches!(paused, GitHubError::Paused { .. }), "{paused}");
    assert_eq!(
        gh.repo_default_branch(&repo("else/r")).expect("an answer"),
        "main"
    );
    assert_eq!(script.tokens(), [APP, HOLDER]);
}

/// Break: drop the reserve, and no verdict and no merge gets through until the App's hour is over.
#[test]
fn a_read_with_a_reserve_goes_on_past_the_app_s_limit() {
    let script = ScriptedGh::new(&[
        Answer::failed(LIMITED),
        Answer::ok(r#"{"default_branch": "main"}"#),
        Answer::ok(r#"{"default_branch": "main"}"#),
        Answer::failed(LIMITED),
        batch(&[settled("a", "MEMBER")]),
    ]);
    let gh = script.gh().reading_with(Installed).with_reserve();
    for _ in 0..2 {
        assert_eq!(
            gh.repo_default_branch(&repo("acme/r")).expect("an answer"),
            "main"
        );
    }
    let read = gh
        .settlements(&prs(&[URL]))
        .and_then(Answers::whole)
        .expect("an answer");
    assert_eq!(read[&prs(&[URL])[0]].state, PrState::Open);
    assert_eq!(script.tokens(), [APP, HOLDER, HOLDER, APP, HOLDER]);
}

/// The accounts of one read each have a limit. Break: let one that is used up fail the read of the others.
#[test]
fn a_limit_that_is_used_up_leaves_the_other_accounts_requests_told() {
    let script =
        ScriptedGh::new(&[batch(&[settled("ours", "MEMBER")]), Answer::failed(LIMITED)]);
    let both = prs(&[URL, ELSEWHERE]);
    let read = script
        .gh()
        .reading_with(Installed)
        .settlements(&both)
        .expect("a part");
    let (told, unread) = read.clone().apart();
    assert_eq!(told.into_keys().collect::<Vec<_>>(), both[..1]);
    assert_eq!(unread.prs().collect::<Vec<_>>(), [&both[1]]);
    assert_eq!(
        unread.to_string().lines().count(),
        1,
        "why is said once for a repository: {unread}"
    );
    let error = read.whole().expect_err("who needs all of them gets none");
    assert!(
        error.limited() && error.to_string().contains(LIMITED),
        "{error}"
    );
}

/// Break: answer with nothing told where no account was read, and it looks as if GitHub had answered.
#[test]
fn a_read_of_which_nothing_was_told_fails() {
    let script = ScriptedGh::new(&[Answer::failed(LIMITED), Answer::failed(LIMITED)]);
    let read = script
        .gh()
        .reading_with(Installed)
        .settlements(&prs(&[URL, ELSEWHERE]));
    let error = read.expect_err("no account was read");
    assert!(error.to_string().contains(LIMITED), "{error}");
}

/// Why a check failed is asked after the checks themselves. Break: fail the read of every request where the limit is used
/// up between the two.
#[test]
fn checks_without_a_failed_run_are_told_though_the_limit_is_used_up_after_them() {
    let told = |state: &str, runs: &str| {
        format!(
            r#"{{"pullRequest": {{"title": "t", "changedFiles": 3, "additions": 10, "deletions": 2, "headRefName": "b", "baseRefName": "main", "isCrossRepository": false,
                "author": null, "isDraft": false, "head": {{"nodes": [{{"commit": {{
                "oid": "cccccccccccccccccccccccccccccccccccccccc",
                "statusCheckRollup": {{"state": "{state}", "contexts": {{"nodes": [{runs}]}}}}}}}}]}}}}}}"#
        )
    };
    let failed = r#"{"__typename": "CheckRun", "id": "run-1", "name": "Tests", "conclusion": "FAILURE"}"#;
    let script = ScriptedGh::new(&[
        batch(&[told("SUCCESS", ""), told("FAILURE", failed)]),
        Answer::failed(LIMITED),
    ]);
    let both = prs(&[URL, OTHER]);
    let (read, unread) = script
        .gh()
        .reading_with(Installed)
        .checks(&both)
        .expect("a part")
        .apart();
    assert_eq!(script.calls().len(), 2);
    assert_eq!(read.into_keys().collect::<Vec<_>>(), both[..1]);
    assert_eq!(unread.prs().collect::<Vec<_>>(), [&both[1]]);
}

/// The repositories of an account are one question. Those that the App does not see are asked for on the other login, and one
/// that this does not see either is told as such. Breaks: ask for each by itself; take one that is not shown for one without
/// a request; or let it take the others' answers along.
#[test]
fn the_open_heads_of_many_repositories_are_one_question() {
    let head = "a".repeat(40);
    let by_app = format!(
        r#"{{"data": {{"r0": {{"pullRequests": {{"nodes": [{{"number": 7, "headRefOid": "{head}", "baseRefName": "main", "isDraft": true}}]}}}}, "r1": {{"pullRequests": {{"nodes": []}}}}, "r2": null}}}}"#
    );
    let by_login = r#"{"data": {"r0": null, "r1": {"pullRequests": {"nodes": []}}}}"#;
    let script = ScriptedGh::new(&[Answer::ok(&by_app), Answer::ok(by_login)]);
    let gh = script.gh().reading_with(Installed);
    let repos = ["acme/a", "acme/b", "acme/hidden", "else/r"].map(repo);
    let told = gh.open_heads(&repos);
    let told: Vec<Option<Vec<OpenHead>>> = repos
        .iter()
        .map(|repo| told[repo].as_ref().ok().cloned())
        .collect();
    let open = OpenHead {
        pr: "https://github.com/acme/a/pull/7".parse().expect("a link"),
        head: head.parse().expect("a commit"),
        base: "main".to_owned(),
        draft: true,
    };
    let none = Some(Vec::new());
    assert_eq!(told, [Some(vec![open]), none.clone(), None, none]);
    assert_eq!(script.tokens(), [APP, HOLDER]);
}
