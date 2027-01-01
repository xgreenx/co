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

const SERVING: &str = r#"
[member.neon-1]
work = "acme/work/neon-1"

[launcher.adapter.antigravity]
executable = ".local/opt/agy/antigravity"
model = "gemini"

[launcher.adapter.antigravity.service]
clear = "unset -m 'X_*'"
ports = 2
ask = "/probe/read"
body = "{\"uri\":\"file:///no/such/file\"}"
headers = { "Content-Type" = "application/json", "Connect-Protocol-Version" = "1" }
"#;

/// The whole service table reaches `install.guard`, each key under its own name and the headers by name.
#[test]
fn a_service_table_becomes_the_install_guard() {
    let (_root, build) = build(SERVING);
    let config = HarnessToml::of(&build).expect("harness.toml parses");
    let neon = config.member(&member_name("neon-1")).expect("a row");

    let install = config
        .install(
            (Vendor::Antigravity, neon),
            Path::new("/Users/x"),
            Arc::new(Words::Lead(Vec::new())),
            Arc::new(SharedRecord::at(PathBuf::from("/Users/x/.cache/neon-1"))),
        )
        .expect("antigravity has a table");

    let guard = install.guard.expect("a serving CLI carries its guard");
    assert_eq!(guard.clear, "unset -m 'X_*'");
    assert_eq!(guard.ports, 2);
    assert_eq!(guard.ask, "/probe/read");
    assert_eq!(guard.body, r#"{"uri":"file:///no/such/file"}"#);
    // The headers come by name, so their order does not turn on how they were written.
    assert_eq!(
        guard.headers,
        vec![
            ("Connect-Protocol-Version".to_owned(), "1".to_owned()),
            ("Content-Type".to_owned(), "application/json".to_owned()),
        ]
    );
}

/// A service table that leaves out `body` and `headers` carries neither, not a default of some other key's.
#[test]
fn a_service_table_without_body_or_headers_is_empty_there() {
    let text = "[member.neon-1]\nwork = \"w\"\n\n[launcher.adapter.antigravity]\n\
                executable = \"a\"\nmodel = \"m\"\n\n[launcher.adapter.antigravity.service]\n\
                clear = \"c\"\nports = 1\nask = \"/a\"\n";
    let (_root, build) = build(text);
    let config = HarnessToml::of(&build).expect("harness.toml parses");
    let neon = config.member(&member_name("neon-1")).expect("a row");

    let install = config
        .install(
            (Vendor::Antigravity, neon),
            Path::new("/h"),
            Arc::new(Words::Lead(Vec::new())),
            Arc::new(SharedRecord::at(PathBuf::new())),
        )
        .expect("antigravity has a table");

    let guard = install.guard.expect("a serving CLI carries its guard");
    assert!(guard.body.is_empty(), "{:?}", guard.body);
    assert!(guard.headers.is_empty(), "{:?}", guard.headers);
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
