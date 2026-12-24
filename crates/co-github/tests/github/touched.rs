//! Who touched a pull request, from a `gh` that prints recorded answers.

use co_fixtures::github::{Answer, ScriptedGh};
use co_github::{GitHub, GitHubError, Login, Touched};

const URL: &str = "https://github.com/acme/tools/pull/114";
const FIRST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const MERGE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// The lengths GitHub gives for a request of two commits, a comment, two reviews and an inline comment.
#[derive(Clone, Copy)]
struct Counts {
    commits: usize,
    comments: usize,
    reviews: usize,
    inline: usize,
}

const WHOLE: Counts = Counts {
    commits: 2,
    comments: 1,
    reviews: 2,
    inline: 1,
};

/// What `gh` answers for the request, each list said to be as long as `counts` tells.
fn read(counts: Counts) -> Result<Touched, GitHubError> {
    let Counts {
        commits,
        comments,
        reviews,
        inline,
    } = counts;
    let answer = format!(
        r#"{{"data": {{"p0": {{"pullRequest": {{
        "commits": {{"totalCount": {commits}, "nodes": [
            {{"commit": {{"oid": "{FIRST}", "committedDate": "2026-10-06T10:00:00Z", "author": {{"user": {{"login": "bo"}}}}}}}},
            {{"commit": {{"oid": "{MERGE}", "committedDate": "2026-10-06T11:00:00Z", "author": {{"user": null}}}}}}]}},
        "comments": {{"totalCount": {comments}, "nodes": [
            {{"author": {{"login": "eve", "__typename": "User"}}, "authorAssociation": "NONE",
              "createdAt": "2026-10-06T12:00:00Z", "lastEditedAt": null, "url": "c-1", "body": "Hello"}}]}},
        "reviews": {{"totalCount": {reviews}, "nodes": [
            {{"author": {{"login": "bo", "__typename": "User"}}, "authorAssociation": "MEMBER",
              "submittedAt": "2026-10-06T12:00:00Z", "lastEditedAt": null, "url": "r-1", "body": "",
              "comments": {{"totalCount": {inline}, "nodes": [{{"lastEditedAt": "2026-10-07T09:00:00Z"}}]}}}},
            {{"author": {{"login": "bo", "__typename": "User"}}, "authorAssociation": "MEMBER",
              "submittedAt": null, "lastEditedAt": null, "url": "r-2", "body": "",
              "comments": {{"totalCount": 0, "nodes": []}}}}]}}
        }}}}}}}}"#
    );
    let script = ScriptedGh::new(&[Answer::ok(answer)]);
    script.gh().touched(&URL.parse().expect("a PR link"))
}

/// Breaks: drop a commit GitHub ties to no account; read a review's own edit alone, and its inline comment's is lost.
#[test]
fn each_commit_and_note_comes_with_who_made_it_and_when_it_last_changed() {
    let touched = read(WHOLE).expect("who touched it");
    let commits = touched
        .commits
        .iter()
        .map(|commit| (commit.sha.to_string(), commit.by.clone()));
    let bo = Login::from("bo");
    assert_eq!(
        commits.collect::<Vec<_>>(),
        [(FIRST.to_owned(), Some(bo.clone())), (MERGE.to_owned(), None)]
    );
    let [comment, review] = touched.notes.as_slice() else {
        panic!("a comment and the review that was sent: {:?}", touched.notes);
    };
    assert_eq!(
        (&comment.author, comment.member, comment.says),
        (&Login::from("eve"), false, true)
    );
    assert_eq!((&review.author, review.member, review.says), (&bo, true, true));
    assert_eq!(review.since(), "2026-10-07T09:00:00+00:00".parse().expect("a time"));
}

/// Break: answer the nodes GitHub gave without their count.
#[test]
fn a_list_that_github_cuts_is_an_error_and_never_a_shorter_list() {
    let cuts = [
        ("the commits", Counts { commits: 3, ..WHOLE }),
        ("the comments", Counts { comments: 101, ..WHOLE }),
        ("the reviews", Counts { reviews: 101, ..WHOLE }),
        ("the inline comments", Counts { inline: 51, ..WHOLE }),
    ];
    for (list, counts) in cuts {
        let told = read(counts).expect_err(list).to_string();
        assert!(told.contains(list), "{list}: {told}");
    }
}
