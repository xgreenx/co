//! The variables of the lock's table.

use std::error::Error;

use co_command::lock::Lock;
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

const TABLE: &str = r#"
on = true
who = { only = ["one"] }
places = ["~/tool*"]
kept = ["~/settings.json"]
vars = { OWN_CONFIG = "~/work/a word" }
kept_vars = { OWN_LIMIT = "0" }
"#;

/// Breaks: take any text for a word, and a quote ends the value in the script; take a brace for a letter of the path, and
/// a mistyped place is one folder for all.
#[test]
fn a_value_of_the_whole_lock_is_a_path_or_a_word() {
    let read = |value: &str| {
        let table = TABLE.replace("\"0\"", value);
        toml::from_str::<Lock>(&table).map_err(|why| why.to_string())
    };
    for value in ["7", "a_b.c-1", "~/a", "/opt/{member}", "~/a/{member}/b"] {
        assert!(read(&format!("\"{value}\"")).is_ok(), "{value}");
    }
    let word = "is neither a path nor a plain word";
    let brace = "holds a brace beside `{member}`";
    for (value, says) in [
        ("", word),
        ("..", word),
        ("-x", word),
        ("a b", word),
        ("a'b", word),
        ("$HOME", word),
        ("{member}", word),
        ("~/a'b", "would misread"),
        ("~/a/{member}/b'c", "would misread"),
        ("~/a/{member}/../b", "names no place of its own"),
        ("~/a/{name}", brace),
        ("~/a/of-{member}", brace),
        ("~/a/{member}-b", brace),
        ("~/a/{member}/{member}", brace),
    ] {
        let why = read(&format!("\"{value}\"")).expect_err(value);
        assert!(why.contains(says), "{value}: {why}");
    }
    assert!(read("0").is_err(), "a number without quotes");
}

/// Break: take the member's place in a list of places or in `vars`, and it names a folder of that very name.
#[test]
fn a_member_s_place_stands_in_a_variable_of_the_whole_lock_alone() {
    for path in ["~/tool*", "~/settings.json", "~/work/a word"] {
        let table = TABLE.replace(path, "~/work/{member}");
        let why = toml::from_str::<Lock>(&table).expect_err(path).to_string();
        assert!(
            why.contains("`[lock.kept_vars]` alone takes"),
            "{path}: {why}"
        );
    }
}

/// Break: take a name in both tables, and the later line of the script decides unseen.
#[test]
fn a_variable_stands_in_one_table_of_the_lock() -> Outcome {
    let home = TempDir::new()?;
    let lock: Lock = toml::from_str(&TABLE.replace("OWN_LIMIT", "OWN_CONFIG"))?;
    let why = lock.standing(home.path()).expect_err("twice").to_string();
    assert!(
        why.starts_with("`OWN_CONFIG` stands in `[lock.vars]` and"),
        "{why}"
    );
    Ok(())
}
