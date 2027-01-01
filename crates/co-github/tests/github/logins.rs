//! The accounts that the settings list beside the owner's and the App's.

use co_fixtures::{
    github::{
        APP_LOGIN,
        OWNER_LOGIN,
    },
    settings::{
        COMPANY_TABLE,
        with,
    },
};
use co_github::Login;

/// Without a list the company looks after the owner's requests and the App's alone.
#[test]
fn without_a_list_the_owner_s_and_the_app_s_are_looked_after() {
    for (login, looked_after) in [
        (OWNER_LOGIN, true),
        (APP_LOGIN, true),
        ("grace", false),
        ("dependabot[bot]", false),
    ] {
        assert_eq!(Login::from(login).looked_after(), looked_after, "{login}");
    }
}

/// A listed account's requests are looked after as the company's, and its code is trusted no more than before.
/// Breaks: leave the list out of who is outside; count a bot that nobody listed; or trust the code of a listed account.
#[test]
fn a_listed_account_is_looked_after_and_not_trusted() {
    with(
        COMPANY_TABLE,
        "[company]\nlogins = [\"grace\", \"acme[bot]\"]\n",
        "logins::the_child_that_lists_two",
    );
}

/// The child that the case above runs with settings that list two accounts.
#[test]
#[ignore = "the child that a company with more accounts runs"]
fn the_child_that_lists_two() {
    for listed in ["grace", "Grace", "acme[bot]", "app/acme"] {
        let login = Login::from(listed);
        assert!(login.looked_after() && !login.opened_by_us(), "{listed}");
        assert!(
            !login.is_owner() && !login.opened_outside(login.is_bot()),
            "{listed}"
        );
    }
    // A person of the app's name is another account.
    assert!(Login::from("acme").opened_outside(false));
    let dependabot = Login::from("dependabot[bot]");
    assert!(!dependabot.looked_after() && !dependabot.opened_outside(true));
}
