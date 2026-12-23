//! The `co` binary: its usage, and how it answers a command it does not know.

use clap::CommandFactory;
use co_cli::Cli;
use std::error::Error;
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn help_prints_the_usage_and_exits_0() -> Result<(), Box<dyn Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_co")).arg("--help").output()?;
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8(out.stdout)?.contains("Usage: co"));
    Ok(())
}

/// Break: leave the commit out, and a bug report does not say which `co` it is of.
#[test]
fn the_version_names_the_commit_of_the_checkout() -> Result<(), Box<dyn Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_co")).arg("--version").output()?;
    assert_eq!(out.status.code(), Some(0));
    let said = String::from_utf8(out.stdout)?;
    let version = concat!("co ", env!("CARGO_PKG_VERSION"));
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.git").exists();
    if !checkout {
        assert_eq!(said.trim_end(), version);
        return Ok(());
    }
    let commit = said
        .trim_end()
        .strip_prefix(version)
        .and_then(|rest| rest.strip_prefix(" (")?.strip_suffix(')'))
        .ok_or_else(|| said.clone())?;
    assert!(
        commit.len() >= 10 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
        "{said}"
    );
    Ok(())
}

#[test]
fn an_unknown_command_exits_2_with_its_name() -> Result<(), Box<dyn Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_co")).arg("frobnicate").output()?;
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr)?.contains("frobnicate"));
    Ok(())
}

/// Break: leave `--prices` out of `co usage`'s group, or read standard input before it.
#[test]
fn usage_takes_prices_alone_or_json_alone() -> Result<(), Box<dyn Error>> {
    let usage = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_co"))
            .arg("usage")
            .args(args)
            .stdin(Stdio::null())
            .output()
    };
    let prices = usage(&["--prices"])?;
    assert_eq!(
        prices.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&prices.stderr)
    );
    assert!(String::from_utf8(prices.stdout)?.contains("\nclaude-opus-5-6 "));
    for refused in [&[][..], &["--prices", "--json"]] {
        assert_eq!(usage(refused)?.status.code(), Some(2), "{refused:?}");
    }
    Ok(())
}

#[test]
fn a_rust_log_that_is_no_filter_is_said_in_plain_text() -> Result<(), Box<dyn Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("--help")
        .env("RUST_LOG", "co_core=debgu")
        .output()?;
    let said = String::from_utf8(out.stderr)?;
    assert!(said.contains("RUST_LOG is no filter"), "{said}");
    assert!(!said.contains('\u{1b}'), "{said:?}");
    Ok(())
}

#[test]
fn each_command_name_belongs_to_one_area() {
    // clap's own check of the tree: two areas naming the same command (`msg`) fail here, by name.
    Cli::command().debug_assert();
}
