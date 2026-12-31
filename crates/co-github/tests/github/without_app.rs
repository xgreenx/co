//! Whose word a note is in a company whose settings leave out `[app]`, or the owner's login.

use co_core::{
    At,
    company::{
        self,
        APP_LOGIN,
        APP_SINCE,
        BOT_LOGIN,
    },
};
use co_fixtures::{
    github::{
        APP_LOGIN as TESTS_APP,
        Answer,
        BOT_LOGIN as TESTS_BOT,
        OWNER_LOGIN,
        ScriptedGh,
    },
    settings::without,
};
use co_github::{
    Association,
    GitHub as _,
    GitHubReview,
    Login,
    Note,
    ReviewState,
};

/// A commit.
const HEAD: &str = "0a1b2c3d4e5f60718293a4b5c6d7e8f901234567";

/// A note of `author` at `at`, signed by an agent where `agent`.
fn note(author: &str, at: &str, agent: bool) -> Note {
    Note {
        author: Login::from(author),
        at: at.parse::<At>().expect("co's form of a time"),
        edited: None,
        url: "https://github.com/acme/tools/pull/114#note".into(),
        bot: false,
        says: true,
        agent,
        member: true,
        commit: false,
        text: "Merge it".into(),
    }
}

/// Without an App no login is the App's, and an unsigned note of the owner's login is the owner's own word whenever it
/// was written, while the same note signed by a member is the company's. Breaks: count an owner's note as ours where
/// no `since` is set, or take a login for the App's without one.
#[test]
fn without_an_app_the_owner_s_unsigned_note_is_the_owner_s() {
    let app = "[app]\n# `app/<login>` in gh's answers, `<login>[bot]` in the REST API's.\nlogin = \"ada-s-agent\"\n\
               # From here on an unsigned note from the owner's login is the owner's own: agents post as the App.\n\
               since = 2026-11-01T00:00:00Z\n";
    without(app, "without_app::the_child_without_an_app");
}

/// The child that the case above runs with settings without `[app]`.
#[test]
#[ignore = "the child that a company without an App runs"]
fn the_child_without_an_app() {
    assert_eq!(
        (APP_LOGIN.get(), BOT_LOGIN.get(), APP_SINCE.get()),
        (None, None, None)
    );
    assert!(!Login::from(TESTS_APP).is_app());
    for at in ["2020-01-01T00:00:00+00:00", "2026-12-26T00:00:00+00:00"] {
        let unsigned = note(OWNER_LOGIN, at, false);
        assert!(!unsigned.ours() && unsigned.asks(), "{at}");
        let signed = note(OWNER_LOGIN, at, true);
        assert!(signed.ours() && !signed.asks(), "{at}");
    }
    // Agents post under the owner's login there, and their line alone tells them apart.
    let line = |body: &str| {
        format!(
            r#"{{"user": {{"login": "{OWNER_LOGIN}", "type": "User"}}, "author_association": "OWNER", "created_at": "2026-12-18T04:47:44Z", "updated_at": "2026-12-18T04:47:44Z", "html_url": "https://github.com/acme/tools/pull/114#issuecomment-1", "body": "{body}"}}"#
        )
    };
    let signed = line("Answered by the developer agent: see the diff.");
    let own = line("The developer agent answered this.");
    let script = ScriptedGh::new(&[Answer::ok(format!("[{signed}, {own}]"))]);
    let pr = "https://github.com/acme/tools/pull/114"
        .parse()
        .expect("a PR");
    let notes = script.gh().conversation(&pr).expect("the comments");
    let asks: Vec<bool> = notes.iter().map(Note::asks).collect();
    assert_eq!(asks, [false, true]);
}

/// In a company that names no login of its owner no account is the owner's: a comment by the login that the sample names is
/// a stranger's, and no approval is the owner's. Breaks: take a missing login for an empty one, which a
/// deleted account's review has; or for the login a review names.
#[test]
fn without_the_owner_s_login_nothing_on_github_is_the_owner_s() {
    without(
        "login = \"ada\"\n",
        "without_app::the_child_without_the_owner_s_login",
    );
}

/// The child that the case above runs with settings without the owner's login.
#[test]
#[ignore = "the child that a company without the owner's login runs"]
fn the_child_without_the_owner_s_login() {
    assert_eq!(company::OWNER_LOGIN.get(), None);
    for login in [OWNER_LOGIN, ""] {
        assert!(!Login::from(login).is_owner(), "{login:?}");
        let review = GitHubReview {
            commit: Some(HEAD.parse().expect("a commit")),
            body: String::new(),
            state: ReviewState::Approved,
            author: login.to_owned(),
            association: Association::Owner,
            bot: false,
            id: 7,
            at: None,
        };
        let head = HEAD.parse().expect("a commit");
        assert!(
            !review.owner_approves() && !review.owners_at(&head),
            "{login:?}"
        );
    }
    let before_the_app = note(OWNER_LOGIN, "2020-01-01T00:00:00+00:00", false);
    assert!(!before_the_app.ours(), "no member posted under it");
    assert!(
        Login::from(TESTS_BOT).is_app(),
        "the App is the company's still"
    );
}
