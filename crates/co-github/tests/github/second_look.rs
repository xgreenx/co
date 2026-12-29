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
    read_with(&[Build::ROLES], text)
}

/// The same with `samples`, files of the sample company.
fn read_with(samples: &[&str], text: &str) -> Result<SecondLook, ConfigError> {
    let folder = TempDir::new().expect("a folder");
    for name in samples {
        let sample = Build::compiled().text(name).expect("the sample's file");
        fs::write(folder.path().join(name), sample).expect("written");
    }
    fs::write(folder.path().join(SecondLook::FILE), text).expect("written");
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

/// Break: take an entry that names no file as one that calls nobody, or an importance that `routing.toml` lacks as one that
/// no change has.
#[test]
fn an_entry_that_calls_for_nothing_is_refused() {
    let entry =
        |names: &str| format!("[[always_read_by]]\n{names}roles = [\"developer\"]\n");
    let refused = read(&entry("")).expect_err("no files").to_string();
    assert!(
        refused.contains("without files and importance"),
        "{refused}"
    );
    let gate = entry("importance = [\"gate\"]\n");
    let refused = read(&gate).expect_err("no routing.toml").to_string();
    assert!(refused.contains("routing.toml"), "{refused}");
    let samples = [Build::ROLES, "routing.toml"];
    read_with(&samples, &gate).expect("the sample's importance");
    let grate = entry("importance = [\"grate\"]\n");
    let refused = read_with(&samples, &grate).expect_err("a typo").to_string();
    assert!(refused.contains("\"grate\"; known: "), "{refused}");
}
