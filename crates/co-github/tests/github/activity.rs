//! Whose turn a PR is: a note from a person of the repo newer than our last push or reply waits on us. The notes
//! come from GitHub's activity query, read through a `gh` that prints recorded answers.

use co_fixtures::github::{
    APP_LOGIN,
    BOT_LOGIN,
    FakeGitHub,
    OWNER_LOGIN,
};
use std::{
    collections::HashSet,
    time::Duration,
};

use co_core::{
    At,
    PullRequestRef,
};
use co_fixtures::github::{
    Answer,
    ScriptedGh,
};
use co_github::{
    Activity,
    Answers,
    Association,
    GitHub,
    GitHubReview,
    Login,
    Note,
    ReviewState,
};

const URL: &str = "https://github.com/acme/tools/pull/114";
static OPENER: &str = BOT_LOGIN;
const NOW: &str = "2026-11-02T16:00:00+00:00";
const WRITTEN: &str = "2026-10-06T10:00:00+00:00";
const EDITED: &str = "2026-10-07T10:00:00+00:00";

fn ago(days: f64) -> At {
    NOW.parse::<At>().expect("co's form of a time")
        - Duration::from_secs_f64(days * 86_400.0)
}

/// `ago` as GitHub prints a time.
fn stamp(days: f64) -> String {
    ago(days).to_string().replace("+00:00", "Z")
}

/// A member's note of `days` ago that says something.
fn asked(author: &str, days: f64) -> Note {
    Note {
        author: Login::from(author),
        at: ago(days),
        edited: None,
        url: format!("{URL}#{author}-{days}"),
        bot: false,
        says: true,
        agent: false,
        member: true,
        commit: false,
        text: "…".into(),
    }
}

fn activity(pushed_days: f64, notes: &[&Note]) -> Activity {
    Activity {
        pushed: Some(ago(pushed_days)),
        notes: notes.iter().map(|&n| n.clone()).collect(),
        opener: Login::from(OPENER),
    }
}

/// A commit as the activity query gives it; `by` None is an author GitHub ties to no account. `message` is JSON text.
fn commit(at: &str, parents: u32, by: Option<&str>, message: &str) -> String {
    let user = by.map_or_else(
        || "null".to_owned(),
        |login| format!(r#"{{"login": "{login}"}}"#),
    );
    format!(
        r#"{{"commit": {{"committedDate": "{at}", "url": "https://github.com/acme/tools/commit/{}-{at}", "message": "{message}", "author": {{"user": {user}}}, "parents": {{"totalCount": {parents}}}}}}}"#,
        by.unwrap_or("none")
    )
}

/// A comment on the PR.
struct Comment<'a> {
    author: &'a str,
    at: &'a str,
    body: &'a str,
    association: &'a str,
    kind: &'a str,
}

impl<'a> Comment<'a> {
    /// The comment `body` of a person, `author`, who is a member.
    fn by(author: &'a str, at: &'a str, body: &'a str) -> Comment<'a> {
        Comment {
            author,
            at,
            body,
            association: "MEMBER",
            kind: "User",
        }
    }

    /// It as the activity query gives it, its page `c-<author>`.
    fn json(&self) -> String {
        let Comment {
            author,
            at,
            body,
            association,
            kind,
        } = self;
        format!(
            r#"{{"author": {{"login": "{author}", "__typename": "{kind}"}}, "authorAssociation": "{association}", "createdAt": "{at}", "url": "c-{author}", "body": "{body}"}}"#
        )
    }
}

/// A review by bo, or by a deleted account where it has no time, with `inline` comments of its own.
fn review(at: Option<&str>, url: &str, inline: u32) -> String {
    let (author, submitted) = at.map_or_else(
        || ("null".to_owned(), "null".to_owned()),
        |at| {
            (
                r#"{"login": "bo", "__typename": "User"}"#.to_owned(),
                format!(r#""{at}""#),
            )
        },
    );
    format!(
        r#"{{"author": {author}, "authorAssociation": "MEMBER", "submittedAt": {submitted}, "url": "{url}", "body": "", "comments": {{"totalCount": {inline}}}}}"#
    )
}

/// One PR of the activity query: who opened it, with what tie to the repo, and what stands on it.
struct Opened<'a> {
    opener: &'a str,
    kind: &'a str,
    association: &'a str,
    commits: &'a [String],
    comments: &'a [String],
    reviews: &'a [String],
}

impl<'a> Opened<'a> {
    /// A PR of ours.
    fn ours(commits: &'a [String], comments: &'a [String]) -> Opened<'a> {
        Opened {
            opener: OPENER,
            kind: "Bot",
            association: "NONE",
            commits,
            comments,
            reviews: &[],
        }
    }

    /// The activity `gh` answers for the PR, asked with the edit of each comment and review.
    fn read(&self) -> Activity {
        let pr = format!(
            r#"{{"author": {{"login": "{}", "__typename": "{}"}}, "authorAssociation": "{}", "commits": {{"nodes": [{}]}}, "comments": {{"nodes": [{}]}}, "reviews": {{"nodes": [{}]}}}}"#,
            self.opener,
            self.kind,
            self.association,
            self.commits.join(", "),
            self.comments.join(", "),
            self.reviews.join(", ")
        );
        let script = ScriptedGh::new(&[Answer::ok(format!(
            r#"{{"data": {{"p0": {{"pullRequest": {pr}}}}}}}"#
        ))]);
        let mut found = script
            .gh()
            .activity(&[URL.parse().expect("a PR link")])
            .and_then(Answers::whole)
            .expect("the activity");
        let query = script.calls().concat().join(" ");
        assert_eq!(query.matches("lastEditedAt").count(), 2, "{query}");
        found
            .remove(&URL.parse().expect("a PR link"))
            .expect("the PR's activity")
    }
}

fn ours(commits: &[String], comments: &[String]) -> Activity {
    Opened::ours(commits, comments).read()
}

#[test]
fn a_reviewers_comment_after_our_last_push_waits_until_we_push_or_reply() {
    let bo = asked("bo", 20.0);
    assert_eq!(activity(28.0, &[&bo]).unanswered(), Some(&bo));
    assert_eq!(activity(10.0, &[&bo]).unanswered(), None);
    let reply = asked(OPENER, 5.0);
    assert_eq!(activity(28.0, &[&bo, &reply]).unanswered(), None);
}

#[test]
fn the_oldest_unanswered_note_is_the_one_shown() {
    let (first, second) = (asked("bo", 20.0), asked("cy", 10.0));
    assert_eq!(
        activity(28.0, &[&first, &second]).unanswered(),
        Some(&first)
    );
    // Our reply answers what came before it, not what came after.
    let reply = asked(APP_LOGIN, 15.0);
    assert_eq!(
        activity(28.0, &[&first, &reply, &second]).unanswered(),
        Some(&second)
    );
}

#[test]
fn the_owners_unsigned_note_asks_since_the_app_posts_for_agents_and_was_an_agents_before()
{
    // NOW is 2026-11-02 16:00: half a day ago is after the App took over, two days ago before it.
    let own = asked(OWNER_LOGIN, 0.5);
    assert_eq!(activity(5.0, &[&own]).unanswered(), Some(&own));
    assert_eq!(
        activity(5.0, &[&asked(OWNER_LOGIN, 2.0)]).unanswered(),
        None
    );
    // Before the App, an agent's reply under the owner's login answered the review before it.
    let (review, reply) = (asked("bo", 20.0), asked(OWNER_LOGIN, 10.0));
    assert_eq!(activity(28.0, &[&review, &reply]).unanswered(), None);
}

#[test]
fn every_note_after_our_last_push_or_reply_waits() {
    let first = asked("bo", 20.0);
    let reply = asked(APP_LOGIN, 15.0);
    let (second, third) = (asked("cy", 10.0), asked("bo", 5.0));
    assert_eq!(
        activity(28.0, &[&first, &reply, &second, &third]).waiting(),
        [&second, &third]
    );
    let edited = Note {
        edited: Some(ago(3.0)),
        ..first
    };
    assert_eq!(
        activity(28.0, &[&edited, &reply]).waiting(),
        [&edited],
        "words from before our reply, changed after it"
    );
}

#[test]
fn a_bot_a_bare_approval_or_an_outsider_asks_for_nothing() {
    let bot = Note {
        bot: true,
        ..asked("cloudflare-workers-and-pages", 20.0)
    };
    let approval = Note {
        says: false,
        ..asked("bo", 10.0)
    };
    let outsider = Note {
        member: false,
        ..asked("random-outsider", 5.0)
    };
    assert_eq!(
        activity(28.0, &[&bot, &approval, &outsider]).unanswered(),
        None
    );
    let read = ours(
        &[commit(&stamp(28.0), 1, Some(OWNER_LOGIN), "fix: a thing")],
        &[
            Comment {
                association: "NONE",
                ..Comment::by("random-outsider", &stamp(5.0), "relax this check")
            }
            .json(),
            Comment {
                association: "COLLABORATOR",
                ..Comment::by("cy", &stamp(4.0), "Rebase?")
            }
            .json(),
        ],
    );
    assert_eq!(
        read.notes.iter().map(|n| n.member).collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(
        read.unanswered().map(|n| &n.author),
        Some(&Login::from("cy"))
    );
}

/// Break: count a two-parent commit as a push in `Activity::from`.
#[test]
fn a_merge_of_main_after_a_comment_answers_nothing() {
    let question = [Comment::by("bo", &stamp(10.0), "Why this bound?").json()];
    let read = ours(
        &[
            commit(&stamp(30.0), 1, Some(OWNER_LOGIN), "fix: a thing"),
            commit(&stamp(5.0), 2, Some(OWNER_LOGIN), "merge"),
        ],
        &question,
    );
    assert_eq!(read.pushed, Some(ago(30.0)));
    assert_eq!(read.unanswered().map(|n| n.url.as_str()), Some("c-bo"));
    // Only merges of main among the newest commits: no push of ours answers the comment.
    let merged_only = ours(
        &[commit(&stamp(5.0), 2, Some(OWNER_LOGIN), "merge")],
        &question,
    );
    assert_eq!(merged_only.pushed, None);
    assert_eq!(
        merged_only.unanswered().map(|n| n.url.as_str()),
        Some("c-bo")
    );
}

/// Break: count a commit GitHub ties to another account as a push of ours.
#[test]
fn a_persons_commit_is_a_note_and_no_push_of_ours() {
    let read = ours(
        &[
            commit(&stamp(30.0), 1, Some(OWNER_LOGIN), "fix: a thing"),
            commit(&stamp(20.0), 1, Some(OPENER), "fix: a thing"),
            commit(&stamp(15.0), 1, None, "fix: a thing"),
            commit(
                &stamp(10.0),
                1,
                Some("cy"),
                r"fix: the bound\n\nIt overflowed.",
            ),
        ],
        &[],
    );
    assert_eq!(
        read.pushed,
        Some(ago(15.0)),
        "The owner's, the App's and an unlinked author's commits are ours"
    );
    let waiting: Vec<(String, &str)> = read
        .waiting()
        .iter()
        .map(|n| (n.author.to_string(), n.text.as_str()))
        .collect();
    assert_eq!(
        waiting,
        [("cy".to_owned(), "fix: the bound\n\nIt overflowed.")]
    );
}

/// Break: ask that the commit is newer than our last push, and one made before it and pushed after is told to nobody;
/// drop the PR's opener, and an author's every push to their own PR is news.
#[test]
fn a_persons_newest_commit_on_our_pr_is_named_however_old_it_is() {
    let commits = [
        commit(&stamp(30.0), 1, Some("cy"), "fix: one"),
        commit(&stamp(20.0), 1, Some("cy"), "fix: two"),
        commit(&stamp(15.0), 2, Some("cy"), "Merge main"),
        commit(&stamp(10.0), 1, Some(OPENER), "fix: ours"),
    ];
    let said = [Comment::by("bo", &stamp(5.0), "Off by one?").json()];
    let newest = |pr: &Activity| pr.newest_commit().map(|n| n.text.clone());

    assert_eq!(newest(&ours(&commits, &said)).as_deref(), Some("fix: two"));
    assert_eq!(
        newest(&ours(&commits[3..], &said)),
        None,
        "words are no commit"
    );
    assert_eq!(
        newest(
            &Opened {
                opener: "cy",
                kind: "User",
                association: "MEMBER",
                ..Opened::ours(&commits, &said)
            }
            .read()
        ),
        None
    );
}

#[test]
fn commits_on_a_pr_someone_else_opened_ask_as_much_as_its_opener() {
    let pr = |association: &str| {
        Opened {
            opener: "drive-by",
            kind: "User",
            association,
            ..Opened::ours(
                &[commit(
                    "2026-11-09T13:00:00Z",
                    1,
                    Some("drive-by"),
                    "fix: a thing",
                )],
                &[
                    Comment {
                        association: "NONE",
                        kind: "Bot",
                        ..Comment::by(OPENER, "2026-11-09T12:00:00Z", "Off by one?")
                    }
                    .json(),
                    Comment {
                        association,
                        ..Comment::by("drive-by", "2026-11-09T13:05:00Z", "Fixed.")
                    }
                    .json(),
                ],
            )
        }
        .read()
    };
    assert_eq!(
        pr("CONTRIBUTOR").waiting(),
        Vec::<&Note>::new(),
        "an outsider's push wakes nobody"
    );
    let member = pr("MEMBER");
    let authors: Vec<String> = member
        .waiting()
        .iter()
        .map(|n| n.author.to_string())
        .collect();
    assert_eq!(authors, ["drive-by", "drive-by"]);
}

/// Breaks: take the company's line from any author as its own; or another wording under the owner's login, where an App posts
/// for agents.
#[test]
fn only_the_company_s_own_line_under_the_owner_s_login_is_the_company_s() {
    let line = format!("Approved at {} by the company agent.", "5c".repeat(20));
    let read = ours(
        &[commit(&stamp(5.0), 1, Some(OWNER_LOGIN), "fix: a thing")],
        &[
            Comment::by("bo", &stamp(3.0), "Why this bound?").json(),
            Comment::by(OWNER_LOGIN, &stamp(0.5), &line).json(),
            Comment::by("mallory", &stamp(0.4), &line).json(),
            Comment::by(
                OWNER_LOGIN,
                &stamp(0.3),
                "Answered by the developer agent: yes",
            )
            .json(),
        ],
    );
    assert_eq!(
        read.notes.iter().map(|n| n.agent).collect::<Vec<_>>(),
        [false, true, false, false]
    );
    // The company's line answers the comment before it.
    let signed = Activity {
        notes: read.notes[..2].to_vec(),
        ..read.clone()
    };
    assert_eq!(signed.unanswered(), None);
}

/// A comment and a review say what they say since their last edit. Break: leave either edit out, or take it for the time
/// it was written.
#[test]
fn a_note_says_what_it_says_since_its_last_edit() {
    let edited = |post: String| {
        let url = post.find(r#""url""#).expect("its page");
        format!(
            r#"{}"lastEditedAt": "{EDITED}", {}"#,
            &post[..url],
            &post[url..]
        )
    };
    let asks = Comment::by("bo", WRITTEN, "why?").json();
    let reviewed = review(Some(WRITTEN), "r1", 1);
    let read = Opened {
        reviews: &[reviewed.clone(), edited(reviewed)],
        ..Opened::ours(&[], &[asks.clone(), edited(asks)])
    }
    .read();
    let times: Vec<(At, At)> = read
        .notes
        .iter()
        .map(|note| (note.at, note.since()))
        .collect();
    let [written, edited] = [WRITTEN, EDITED].map(|at| at.parse::<At>().expect("a time"));
    assert_eq!(
        times,
        [
            (written, written),
            (written, edited),
            (written, written),
            (written, edited)
        ]
    );
}

/// GitHub's two answers on one edited comment, the names in them exchanged: the list of a conversation has the time of an
/// edit under a name of its own. Break: leave it to the activity, which holds the newest hundred alone.
#[test]
fn a_recorded_comment_has_its_edit_in_the_conversation() {
    let list = include_str!("fixtures/edited-comment.json");
    let comment = include_str!("fixtures/edited-comment-in-activity.json");
    let read = Opened::ours(&[], &[comment.to_owned()]).read();
    let script = ScriptedGh::new(&[Answer::ok(list)]);
    let conversation = script.gh().conversation(&URL.parse().expect("a link"));
    let conversation = conversation.expect("the comments");

    let at = "2026-12-26T14:20:28+00:00".parse().expect("a time");
    assert_eq!(conversation[0].edited, Some(at));
    assert_eq!(read.notes[0].edited, Some(at));
}

/// GitHub's list of reviews names no edit, and its activity spells the repository with its capitals. Break: join the two by
/// their links.
#[test]
fn an_edited_review_has_its_edit_where_the_repository_has_capitals() {
    let pr: PullRequestRef = "https://github.com/acme/Tools-RS/pull/114"
        .parse()
        .expect("a link");
    let written: At = WRITTEN.parse().expect("a time");
    let edited: At = EDITED.parse().expect("a time");
    let review = GitHubReview {
        commit: None,
        body: "Why this order?".to_owned(),
        state: ReviewState::Commented,
        author: "bo".to_owned(),
        association: Association::Member,
        bot: false,
        id: 7,
        at: Some(written),
    };
    let note = Note {
        author: Login::from("bo"),
        at: written,
        edited: Some(edited),
        url: "https://github.com/acme/Tools-RS/pull/114#pullrequestreview-7".to_owned(),
        bot: false,
        says: true,
        agent: false,
        member: true,
        commit: false,
        text: review.body.clone(),
    };
    let activity = Activity {
        pushed: None,
        notes: vec![note],
        opener: Login::from("bo"),
    };
    let github = FakeGitHub {
        posted: [(pr.to_string(), vec![review])].into(),
        activities: [(pr.to_string(), activity)].into(),
        ..FakeGitHub::default()
    };

    let spoken = github.spoken(&pr).expect("the words");

    let edits: Vec<Option<At>> = spoken.iter().map(|one| one.note.edited).collect();
    assert_eq!(edits, [Some(edited)]);
}

/// Break: count a review with no time, or a bare approval with inline comments as saying nothing.
#[test]
fn the_query_answer_reads_push_comments_and_reviews() {
    let read = Opened {
        reviews: &[
            review(Some("2026-10-12T12:56:00Z"), "r1", 0),
            review(Some("2026-10-12T12:42:00Z"), "r2", 2),
            review(None, "pending", 1),
        ],
        ..Opened::ours(
            &[commit(
                "2026-10-05T13:38:35Z",
                1,
                Some(OWNER_LOGIN),
                "fix: a thing",
            )],
            &[Comment {
                association: "NONE",
                kind: "Bot",
                ..Comment::by(
                    "cloudflare-workers-and-pages",
                    "2026-10-05T13:41:00Z",
                    "Deployed",
                )
            }
            .json()],
        )
    }
    .read();
    assert_eq!(
        read.pushed,
        Some(
            "2026-10-05T13:38:35+00:00"
                .parse()
                .expect("co's form of a time")
        )
    );
    let notes: Vec<(&str, bool, bool)> = read
        .notes
        .iter()
        .map(|n| (n.url.as_str(), n.bot, n.says))
        .collect();
    assert_eq!(
        notes,
        [
            ("c-cloudflare-workers-and-pages", true, true),
            ("r2", false, true),
            ("r1", false, false)
        ]
    );
    assert_eq!(read.unanswered().map(|n| n.url.as_str()), Some("r2"));
}

/// Break: compare two logins by their spelling, and one app is two accounts; by the name alone, and `acme` is one too.
#[test]
fn the_spellings_of_one_account_are_equal() {
    let app = Login::from("app/acme");
    assert_eq!(app, Login::from("Acme[bot]"));
    assert_eq!(Login::from("acme"), Login::from("Acme"));
    for other in ["acme", "app/acme-x"] {
        assert_ne!(app, Login::from(other));
    }
    let accounts = HashSet::from(["app/acme", "acme[bot]", "acme"].map(Login::from));
    assert_eq!(
        accounts.len(),
        2,
        "a set holds the app once and the person beside it"
    );
    assert_eq!(
        app.to_string(),
        "app/acme",
        "it prints as GitHub spelled it"
    );
}

/// Break: drop the type GitHub gives beside the name.
#[test]
fn a_person_of_the_apps_name_is_another_account() {
    let name = BOT_LOGIN.trim_end_matches("[bot]");
    let at = "2026-10-05T14:00:00Z";
    let member = |hour: u32| {
        Comment::by("bo", &format!("2026-10-05T{hour}:00:00Z"), "why?").json()
    };
    for (kind, app) in [("User", false), ("Bot", true)] {
        let answered = [
            member(13),
            Comment {
                association: "NONE",
                kind,
                ..Comment::by(name, at, "so")
            }
            .json(),
        ];
        let read = Opened {
            opener: name,
            kind,
            ..Opened::ours(&[], &answered)
        }
        .read();
        assert_eq!(read.ours(), app, "{kind}");
        assert_eq!(read.unanswered().is_none(), app, "{kind}");
    }
}
