//! `second-look.toml` as the services read it.

use std::fs;

use co_core::{
    Build,
    ConfigError,
};
use co_github::SecondLook;
use tempfile::TempDir;

/// What a folder with the sample's roles and `text` as `second-look.toml` says.
fn read(text: &str) -> Result<SecondLook, ConfigError> {
    let folder = TempDir::new().expect("a folder");
    let roles = Build::compiled().text(Build::ROLES).expect("the roles");
    for (name, text) in [(Build::ROLES, roles.as_str()), (SecondLook::FILE, text)] {
        fs::write(folder.path().join(name), text).expect("written");
    }
    SecondLook::of(&Build::at(folder.path()))
}

/// The reviewer card's verdicts count for the developer's position. Break: ask only whether the company has the role.
#[test]
fn a_position_whose_verdict_nobody_gives_is_refused() {
    let named = |key: &str, role: &str| {
        read(&format!(
            "[[{key}]]\nfiles = [\"tests/**\"]\nroles = [\"{role}\"]\n"
        ))
    };
    for key in ["only_read_by", "always_read_by"] {
        named(key, "developer").expect("a position");
        for role in ["tester", "reviewer"] {
            let refused = named(key, role).expect_err("nobody gives it").to_string();
            assert!(refused.contains(SecondLook::FILE), "{refused}");
            assert!(refused.contains(role), "{refused}");
        }
    }
}

/// Break: take an entry without `roles` as one for nobody.
#[test]
fn an_entry_names_its_roles() {
    read("[[only_read_by]]\nfiles = [\"changes/*.md\"]\nroles = []\n").expect("nobody");
    let refused = read("[[only_read_by]]\nfiles = [\"changes/*.md\"]\n");
    let refused = refused.expect_err("no roles").to_string();
    assert!(refused.contains("roles"), "{refused}");
}
