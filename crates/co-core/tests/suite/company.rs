//! The company's settings, as its file gives them.

use std::{
    error::Error as _,
    path::Path,
};

use co_core::{
    Repo,
    RoleNames,
    company::{
        Place,
        Settings,
        SettingsError,
    },
};
use co_fixtures::settings::without;

/// The settings of the example company, with `from` replaced by `to`.
fn settings(from: &str, to: &str) -> Settings {
    let sample = include_str!("../../../co-fixtures/build/company.toml");
    let changed = sample.replacen(from, to, 1);
    assert_ne!(changed, sample, "the sample holds no {from:?}");
    let read = Settings::read(Path::new("company.toml"), &changed);
    read.unwrap_or_else(|error| panic!("{error}"))
}

/// Breaks: demand a repository; take a name from the folder on the disk; name an owner whom GitHub can have; or keep what no
/// repository's name may hold.
#[test]
fn a_company_without_a_repository_is_called_by_its_checkout_s_folder() {
    let named = settings("sample = true", "sample = false");
    assert!(named.remote);
    assert_eq!(named.repository, "ada/company");

    let gone = "repository = \"ada/company\"\n";
    let alone = settings(gone, "");
    assert!(!alone.remote);
    assert_eq!(alone.repository, "this.computer/company");
    let repo: Repo = alone.repository.parse().expect("a repository");
    assert!(
        repo.owner().contains('.'),
        "a login could be {}",
        repo.owner()
    );
    assert_eq!(alone.public_repositories, named.public_repositories);

    let text = include_str!("../../../co-fixtures/build/company.toml");
    let spaced = text.replacen(gone, "", 1).replacen(
        "checkout = \"company\"",
        "checkout = \"work/our shop/\"",
        1,
    );
    let spaced = Settings::read(Path::new("company.toml"), &spaced);
    let spaced = spaced.unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(spaced.repository, "this.computer/our-shop");
}

/// Break: keep the letters of either name as they are written, and no [`Repo`] is the company's own or the program's.
#[test]
fn the_repositories_of_the_company_and_the_program_are_known_in_any_letters() {
    let written = settings(
        "repository = \"ada/company\"",
        "repository = \"Ada/Company\"",
    );
    let repo: Repo = "Ada/Company".parse().expect("a repository");
    assert_eq!(repo.as_str(), written.repository);

    let written = settings("program = \"ada/co\"", "program = \"Ada/Co\"");
    let repo: Repo = "Ada/Co".parse().expect("a repository");
    assert_eq!(repo.as_str(), written.program_repository);
}

/// A company may name no login of its owner: a repository is then its own by the board's accounts alone. Breaks: demand
/// the login; or take an empty one.
#[test]
fn a_company_without_the_owner_s_login_reads() {
    let named = settings("sample = true", "sample = false");
    assert_eq!(named.owner_login.as_deref(), Some("ada"));
    let login = "login = \"ada\"\n";
    assert_eq!(settings(login, "").owner_login, None);

    let empty = include_str!("../../../co-fixtures/build/company.toml").replacen(
        login,
        "login = \"\"\n",
        1,
    );
    assert!(Settings::read(Path::new("company.toml"), &empty).is_err());
    without(login, "company::the_child_without_the_owner_s_login");
}

/// The child that the case above runs with settings without the owner's login.
#[test]
#[ignore = "the child that a company without the owner's login runs"]
fn the_child_without_the_owner_s_login() {
    let ours = |repo: &str| repo.parse::<Repo>().expect("a repository").ours();
    assert!(!ours("ada/tools"));
    assert!(ours("acme/tools"));
    assert!(RoleNames::is_kept("owner") && !RoleNames::is_kept(""));
}

const SHOP: &str = "[[repository]]\nname = \"this.computer/shop\"\ncheckout = \"code/shop\"\nmain = \"master\"\n\n";

/// The settings of the sample with `rows` before its owner.
fn with_rows(rows: &str) -> Result<Settings, SettingsError> {
    let sample = include_str!("../../../co-fixtures/build/company.toml");
    let text = sample.replacen("[owner]", &format!("{rows}[owner]"), 1);
    Settings::read(Path::new("company.toml"), &text)
}

/// Breaks: leave the company's own repository out where no server has it, or put it in where GitHub does; or take each
/// project's main branch for `main`.
#[test]
fn a_company_merges_in_its_own_repository_without_github_and_in_each_project() {
    let place = |name: &str, checkout: &str, main: &str| Place {
        repo: name.parse().expect("a repository"),
        checkout: checkout.into(),
        main: main.into(),
    };
    let shop = place("this.computer/shop", "code/shop", "master");
    let on_github = with_rows(SHOP).expect("the settings");
    assert_eq!(on_github.places, std::slice::from_ref(&shop));
    assert_eq!(shop.main_ref(), "refs/heads/master");

    let sample = include_str!("../../../co-fixtures/build/company.toml");
    let alone = sample
        .replacen("repository = \"ada/company\"\n", "", 1)
        .replacen("[owner]", &format!("{SHOP}[owner]"), 1);
    let alone = Settings::read(Path::new("company.toml"), &alone).expect("the settings");
    let own = place("this.computer/company", "company", "main");
    assert_eq!(alone.places, [own, shop]);
}

/// Breaks: take `main` for it where the settings name another, or demand the line.
#[test]
fn the_settings_name_the_company_s_main_branch() {
    let named = settings("[company]\n", "[company]\nmain = \"trunk\"\n");
    assert_eq!((named.main.as_str(), named.names_main), ("trunk", true));
    let unnamed = settings("sample = true", "sample = false");
    assert_eq!((unnamed.main.as_str(), unnamed.names_main), ("main", false));
    let alone = include_str!("../../../co-fixtures/build/company.toml").replacen(
        "repository = \"ada/company\"",
        "main = \"trunk\"",
        1,
    );
    let alone = Settings::read(Path::new("company.toml"), &alone).expect("the settings");
    let own = alone.places.first().expect("its own repository");
    assert_eq!(own.main_ref(), "refs/heads/trunk");
}

/// Each name is one repository's, and none that GitHub can hold: two would move one main branch. Break: take any of the rows.
#[test]
fn a_project_has_a_name_of_this_computer_and_of_its_own() {
    for (rows, why) in [
        (
            SHOP.replace("this.computer/shop", "ada/shop"),
            "names ada/shop",
        ),
        (SHOP.repeat(2), "names this.computer/shop twice"),
    ] {
        let error = with_rows(&rows).expect_err("a refusal");
        let error = error.source().expect("the reason").to_string();
        assert!(error.contains(why), "{error}");
    }
    let own = include_str!("../../../co-fixtures/build/company.toml")
        .replacen("repository = \"ada/company\"\n", "", 1)
        .replacen(
            "[owner]",
            &format!("{}[owner]", SHOP.replace("/shop\"\nch", "/company\"\nch")),
            1,
        );
    let error = Settings::read(Path::new("company.toml"), &own).expect_err("a refusal");
    assert!(
        error.to_string().contains("the company's own repository"),
        "{error}"
    );
}
