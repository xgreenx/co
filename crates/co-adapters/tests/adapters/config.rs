//! `build/harness.toml` as a launcher reads it: a member's row, a vendor's CLI under the home, the skills.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
};

use co_adapters::{
    Vendor,
    config::{
        ConfigError,
        HarnessToml,
    },
};
use co_core::{
    Build,
    SharedRecord,
};
use co_fixtures::member_name;

use crate::starts::Words;

const HARNESS: &str = r#"
[member.ruby-1]
work = "acme/work/ruby-1"
ports = [47216, 47231]
note = "**You push nothing:** hand a change on as a patch file."

[member.amber-1]
work = "acme/work/amber-1"

[launcher]
skills = ["plain-words", "rust-rules"]

[launcher.adapter.kimi]
executable = ".local/bin/kimi"
model = "kimi-k2"
"#;

fn build(text: &str) -> (tempfile::TempDir, Build) {
    let root = tempfile::tempdir().expect("a temp folder");
    fs::write(root.path().join("harness.toml"), text).expect("harness.toml written");
    let build = Build::at(root.path());
    (root, build)
}

#[test]
fn a_member_reads_its_row_and_its_cli_under_the_home() {
    let (_root, build) = build(HARNESS);
    let config = HarnessToml::of(&build).expect("harness.toml parses");

    let red = config
        .member(&member_name("ruby-1"))
        .expect("ruby-1 has a row");
    assert_eq!(red.work, PathBuf::from("acme/work/ruby-1"));
    assert_eq!(config.skills(), ["plain-words", "rust-rules"]);

    let folder = PathBuf::from("/Users/x/.cache/co-harness/ruby-1");
    let install = config
        .install(
            (Vendor::Kimi, red),
            Path::new("/Users/x"),
            Arc::new(Words::Lead(Vec::new())),
            Arc::new(SharedRecord::at(folder.clone())),
        )
        .expect("kimi has a table");
    assert_eq!(
        install.program.path(),
        Path::new("/Users/x/.local/bin/kimi")
    );
    assert_eq!(
        (install.model.as_str(), install.folder),
        ("kimi-k2", folder)
    );
    let work = PathBuf::from("/Users/x/acme/work/ruby-1");
    let start = install.program.start(Vendor::Kimi, &[], &work, &[]);
    let command = start.expect("a start").command().expect("its command");
    assert_eq!(command.get_current_dir(), Some(work.as_path()));
    let programs = config.programs(Path::new("/Users/x"));
    assert!(
        programs.contains(&install.program.path().to_owned()),
        "{programs:?}"
    );
    let works = config.works(Path::new("/Users/x"));
    assert_eq!(works.get(&member_name("ruby-1")), Some(&work));
}

/// Break: give each member its role's card alone.
#[test]
fn a_members_note_ends_its_card() {
    let (_root, build) = build(HARNESS);
    let config = HarnessToml::of(&build).expect("harness.toml parses");
    let card = |name| {
        let row = config.member(&member_name(name)).expect("a row");
        row.card("You are a developer.\n6. Wait.\n".to_owned())
    };

    assert_eq!(
        card("ruby-1"),
        "You are a developer.\n6. Wait.\n**You push nothing:** hand a change on as a patch file.\n"
    );
    assert_eq!(card("amber-1"), "You are a developer.\n6. Wait.\n");
}

#[test]
fn a_member_or_cli_with_no_table_is_refused() {
    let (_root, build) = build(HARNESS);
    let config = HarnessToml::of(&build).expect("harness.toml parses");

    let ruby = config.member(&member_name("ruby-1")).expect("a row");
    let member = config
        .member(&member_name("moss-1"))
        .expect_err("moss-1 has no row");
    assert!(
        matches!(member, ConfigError::NoMember(ref missing) if *missing == member_name("moss-1")),
        "{member:?}"
    );
    let cli = config
        .install(
            (Vendor::Codex, ruby),
            Path::new("/Users/x"),
            Arc::new(Words::Unlaid),
            Arc::new(SharedRecord::at(PathBuf::new())),
        )
        .expect_err("codex has no table");
    assert!(
        matches!(cli, ConfigError::NoAdapter(Vendor::Codex)),
        "{cli:?}"
    );
}

#[test]
fn a_row_without_its_work_folder_does_not_parse() {
    let (_root, build) = build("[member.ruby-1]\npostgres = true\n");
    let refused = HarnessToml::of(&build).expect_err("a row needs work");
    assert!(
        matches!(
            refused,
            ConfigError::Build(co_core::ConfigError::Toml { .. })
        ),
        "{refused:?}"
    );
}

/// Break: key the adapter table by any string.
#[test]
fn a_misspelt_vendor_table_does_not_parse() {
    let (_root, build) = build(
        "[launcher.adapter.kodex]\nexecutable = \".local/bin/codex\"\nmodel = \"gpt\"\n",
    );
    let refused = HarnessToml::of(&build).expect_err("kodex is no vendor");
    assert!(
        matches!(
            refused,
            ConfigError::Build(co_core::ConfigError::Toml { .. })
        ),
        "{refused:?}"
    );
}
