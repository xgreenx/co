//! Whose word an approval from the owner's account is.

use co_fixtures::github::{
    BOT_LOGIN,
    OWNER_LOGIN,
};
use co_github::{
    Association,
    GitHubReview,
    ReviewState,
};

/// A commit.
const HEAD: &str = "0a1b2c3d4e5f60718293a4b5c6d7e8f901234567";

/// An approval by `author` with the text `body`.
fn approval(author: &str, body: &str) -> GitHubReview {
    GitHubReview {
        commit: HEAD.parse().ok(),
        body: body.to_owned(),
        state: ReviewState::Approved,
        author: author.to_owned(),
        association: Association::Owner,
        bot: false,
        id: 7,
        at: None,
    }
}

/// The line that the company writes is its own under the owner's login; any other text there is the owner's own word, however
/// much it reads like one. Breaks: take a short commit; or a line with more before or after it, or below it.
#[test]
fn one_exact_line_makes_an_approval_the_company_s() {
    let line = format!("Approved at {HEAD} by the company agent.");
    let given = approval(OWNER_LOGIN, &line);
    assert!(given.from_agent() && !given.owner_approves());
    let dismissed = GitHubReview {
        state: ReviewState::Dismissed,
        ..given
    };
    assert!(
        dismissed.from_agent(),
        "a dismissed one stays the company's"
    );
    for own in [
        String::new(),
        format!("{line} Thanks"),
        format!("{line}\n\nAnd one more thing."),
        format!(" {line}"),
        "Approved at 0a1b2c3 by the company agent.".to_owned(),
        format!("Approve at {HEAD}: automatic review by the developer agents."),
        "Checked by the security agent: fine".to_owned(),
    ] {
        let review = approval(OWNER_LOGIN, &own);
        assert!(review.owner_approves() && !review.from_agent(), "{own:?}");
    }
    let copied = approval("bo", &line);
    assert!(!copied.from_agent() && !copied.owner_approves());
    assert!(approval(BOT_LOGIN, "").from_agent());
}
