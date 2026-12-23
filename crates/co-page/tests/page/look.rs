//! `page.look` over a company's settings.

use std::fs;

use co_core::daemon::Serves;
use co_core::{Build, PageLook, Refusal};
use co_page::look::Looks;

/// The answer to a company of a developer and a reviewer whose `page.toml` is `page`.
fn look(page: &str) -> Result<PageLook, Refusal> {
    let folder = tempfile::tempdir().expect("a folder");
    let roles = "[role.developer]\n[role.reviewer]\n";
    fs::write(folder.path().join("roles.toml"), roles).expect("the roles");
    fs::write(folder.path().join("page.toml"), page).expect("the page");
    let build = Build::at(folder.path());
    Looks { build }.serve(())
}

/// Break: leave out a table, or name an orbit otherwise than the tasks do.
#[test]
fn a_company_names_its_creatures_and_orbits() {
    let page = "unnamed = []\n[creatures]\ndeveloper = \"dart\"\n[orbits]\nnow = \"This week\"\n";
    let answer = serde_json::to_string(&look(page).expect("an answer")).expect("it writes");
    assert_eq!(
        answer,
        r#"{"creatures":{"developer":"dart"},"orbits":{"now":"This week"}}"#
    );
}

/// Break: ask for either table.
#[test]
fn a_company_that_names_none_has_a_look() {
    assert_eq!(look("unnamed = []\n").expect("an answer"), PageLook::default());
}

/// Break: take a creature for any role, or an orbit of any name.
#[test]
fn a_misspelt_role_or_orbit_is_refused() {
    let role = look("unnamed = []\n[creatures]\ndevelloper = \"dart\"\n").expect_err("no such role");
    assert!(role.to_string().contains("develloper"), "{role}");
    let orbit = look("unnamed = []\n[orbits]\nsoon = \"Soon\"\n").expect_err("no such orbit");
    assert!(orbit.to_string().contains("soon"), "{orbit}");
}
