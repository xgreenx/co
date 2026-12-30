//! The tests that start a fence, built in one from a commit and run outside of it.

use std::{
    error::Error,
    io::Write as _,
    path::PathBuf,
    process::Command,
};

use co_callers::{
    Bounds,
    Compiler,
    Making,
    Outside,
};
use co_core::System;
use co_fixtures::github::Repo as _;
use flate2::{
    Compression,
    write::GzEncoder,
};

use crate::compiled::Written as _;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A build script that makes a program, as that of our tests' stand-ins does.
const MAKES: &str = r##"
use std::os::unix::fs::PermissionsExt as _;

fn main() {
    let made = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("made");
    std::fs::write(&made, "#!/bin/sh\necho made\n").unwrap();
    std::fs::set_permissions(&made, std::fs::Permissions::from_mode(0o555)).unwrap();
}
"##;

/// A test program of a crate: one test starts a sandbox, the clippy that it was built with, the program beside it and the one
/// that its build script made, and says what it was given. The others fail.
const TESTS: &str = r#"
mod sandbox {
    use std::process::Command;

    #[test]
    fn starts() {
        let done = Command::new("sandbox-exec")
            .args(["-p", "(version 1)(allow default)", env!("CARGO_BIN_EXE_shop")])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(done.stdout).unwrap(), "open\n");
        let clippy = Command::new(env!("TESTED_CLIPPY")).output().unwrap();
        assert_eq!(String::from_utf8(clippy.stdout).unwrap(), "reads\n");
        let made = Command::new(concat!(env!("OUT_DIR"), "/made")).output().unwrap();
        assert_eq!(String::from_utf8(made.stdout).unwrap(), "made\n");
        let code = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(code.join("Cargo.toml").is_file());
        assert!(std::fs::write(env!("CARGO_BIN_EXE_shop"), "mine").is_err());
    }
}

mod sandboxed {
    #[test]
    fn never() {
        panic!("it started");
    }
}

#[test]
fn neither() {
    panic!("it started");
}
"#;

/// Breaks: build with cargo outside the fence; leave out the programs that a test starts, those of a build
/// script too, or the clippy; start what the build
/// wrote; keep incremental files; or name the crates of these tests anywhere.
#[test]
fn the_tests_of_a_commit_are_built_in_the_fence_and_run_outside() -> Outcome {
    let clone = tempfile::tempdir()?;
    let at = clone.path();
    at.init("main");
    let version = Compiler::SERVES.version();
    let package = "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    for (file, text) in [
        (
            "rust-toolchain.toml",
            format!("[toolchain]\nchannel = \"{version}\"\n").as_str(),
        ),
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"3\"\nmembers = [\"crates/shop\"]\n",
        ),
        ("crates/shop/Cargo.toml", package),
        (
            "crates/shop/src/main.rs",
            "fn main() {\n    println!(\"open\");\n}\n",
        ),
        ("crates/shop/build.rs", MAKES),
        ("crates/shop/tests/all/main.rs", TESTS),
        // The place of a test decides, whatever the file holds.
        ("crates/shop/tests/all/sandbox.rs", ""),
    ] {
        at.put(file, text)?;
    }
    at.lock()?;
    let commit = at.commit_all("a shop").parse()?;
    let told = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()?;
    let toolchain =
        PathBuf::from(String::from_utf8(told.stdout)?.trim()).canonicalize()?;
    let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
    packed.write_all(b"#!/bin/sh\necho reads\n")?;
    let folder = tempfile::tempdir()?;
    let scripts = tempfile::tempdir()?;
    let making = Making {
        clone: at,
        commit: &commit,
        folder: &folder.path().join("tests"),
        compiler: Compiler::SERVES,
        toolchain: &toolchain,
        bounds: Bounds::default(),
        runner: &System::default(),
    };
    let suites = making.suites(&packed.finish()?)?;
    let results = making.lay(suites)?.run(Outside {
        compiler: &toolchain.join("bin"),
        scripts: scripts.path(),
        runner: &System::default(),
    })?;
    assert!(results.said.contains("1 passed"), "{}", results.said);
    assert!(results.red.is_empty(), "{}", results.said);
    let compiled = folder.path().join("tests/aside/debug");
    assert!(compiled.join("build").exists());
    assert!(!compiled.join("incremental").exists());
    Ok(())
}
