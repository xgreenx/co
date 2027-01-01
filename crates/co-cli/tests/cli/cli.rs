//! The `co` binary: its usage, and how it answers a command it does not know.

use clap::CommandFactory;
use co_cli::{
    Cli,
    provenance::Provenance,
};
use co_core::{
    CODE_OWNER,
    PERFORMANCE_ENGINEER,
    RELEASE_OPERATOR,
    SECURITY_AUDITOR,
    TEAM_LEAD,
};
use co_messages::files::{
    LARGEST,
    MOST,
};
use co_sys::Bytes;
use std::{
    error::Error,
    io,
    process::{
        Command,
        Stdio,
    },
};

#[test]
fn help_prints_the_usage_and_exits_0() -> Result<(), Box<dyn Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("--help")
        .output()?;
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8(out.stdout)?.contains("Usage: co"));
    Ok(())
}

/// Break: read the commit in a development build too, and each commit builds the crate and its test programs again.
#[test]
fn the_version_of_a_development_build_names_no_commit() -> Result<(), Box<dyn Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("--version")
        .output()?;
    assert_eq!(out.status.code(), Some(0));
    let version = concat!("co ", env!("CARGO_PKG_VERSION"), " (dev)\n");
    assert_eq!(String::from_utf8(out.stdout)?, version);
    Ok(())
}

/// Breaks: leave the commit out of a version; name a build of `main` by the number before it.
#[test]
fn a_version_and_a_build_of_main_name_their_commit() {
    let number = "1.2.3";
    let of = |commit| Provenance::Version { number, commit }.to_string();
    assert_eq!(of(Some("6cbde7b5")), "1.2.3 (6cbde7b5)");
    assert_eq!(of(None), "1.2.3");
    let main = Provenance::Main { commit: "6cbde7b5" };
    assert_eq!(main.to_string(), "main at 6cbde7b5");
}

#[test]
fn an_unknown_command_exits_2_with_its_name() -> Result<(), Box<dyn Error>> {
    let out = Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("frobnicate")
        .output()?;
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr)?.contains("frobnicate"));
    Ok(())
}

/// `co usage --prices | head -1` prints the line and nothing on the errors. Break: end at the first line that nobody reads.
#[test]
fn a_reader_that_closes_the_output_early_is_told_nothing() -> Result<(), Box<dyn Error>> {
    let (reader, output) = io::pipe()?;
    drop(reader);
    let ended = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["usage", "--prices"])
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(Stdio::piped())
        .spawn()?
        .wait_with_output()?;
    assert_eq!(String::from_utf8(ended.stderr)?, "");
    assert_eq!(ended.status.code(), Some(0));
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

/// A key between backticks is a word to type.
/// Break: write `the release-operator` in the help of a command or of a flag.
#[test]
fn the_help_of_each_command_names_a_role_by_words() {
    let keys = [
        CODE_OWNER,
        PERFORMANCE_ENGINEER,
        RELEASE_OPERATOR,
        SECURITY_AUDITOR,
        TEAM_LEAD,
    ];
    let mut found = Vec::new();
    let mut open = vec![Cli::command()];
    while let Some(mut command) = open.pop() {
        let help = command.render_long_help().to_string();
        let said: Vec<&str> = help.split('`').step_by(2).collect();
        for key in keys
            .iter()
            .filter(|key| said.iter().any(|text| text.contains(**key)))
        {
            found.push(format!("{}: {key}", command.get_name()));
        }
        open.extend(command.get_subcommands().cloned());
    }
    assert_eq!(found, Vec::<String>::new());
}

/// Break: write a file's size or the number of files by hand in the help of `co msg send`.
#[test]
fn the_help_of_a_sent_file_names_the_bounds_that_hold() {
    let mut command = Cli::command();
    let send = command
        .find_subcommand_mut("msg")
        .and_then(|msg| msg.find_subcommand_mut("send"))
        .expect("`co msg send` is a command");
    let file = send
        .get_arguments()
        .find(|argument| argument.get_id() == "file")
        .and_then(|argument| argument.get_help())
        .expect("`--file` has a help")
        .to_string();
    let bounds = format!("{} at most, up to {MOST} of them", Bytes(LARGEST));
    assert!(file.contains(&bounds), "{file}");
}
