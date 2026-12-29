//! A change of a clone, from the command to the sandbox and back. A sandbox starts in no other, so on a member's Mac these
//! tests run outside of any: only a test that starts a sandbox belongs in this module.

use std::{
    fs,
    iter,
    os::unix::fs::symlink,
    process::{
        self,
        Command,
    },
};

use co_callers::Compiler;
use co_core::{
    Home,
    daemon::Restart,
};
use co_fixtures::github::Repo as _;

use super::{
    DEADLINE,
    Lab,
};
use crate::{
    compiler::sandbox::TESTED,
    done::Done,
};

/// A daemon, which ends with the test.
struct Serving(process::Child);

impl Drop for Serving {
    fn drop(&mut self) {
        self.0.kill().expect("the daemon stops");
        self.0.wait().expect("its end");
    }
}

/// The build runs in `sandbox-exec`, which macOS starts in no other sandbox.
///
/// Breaks: have the daemon need more of the clone than the files of the two commits; run its duty past what a command handed
/// over; or make no list of the tests of the commit that the change starts from.
#[test]
fn a_clone_that_nobody_named_is_compiled_in_the_fence_and_answered() {
    let lab = Lab::open();
    let home = Home::at(lab.home.path());
    let version = Compiler::SERVES.version();
    // The one that compiled this test: a machine has it with `rustup` or alone.
    let rustc = |asked: &[&str]| {
        let told = Command::new("rustc").args(asked).output();
        String::from_utf8(told.expect("a compiler").stdout).expect("text")
    };
    let is = rustc(&["--version"]);
    assert!(is.contains(version), "{is}");
    let sysroot = rustc(&["--print", "sysroot"]);
    let toolchains = home.work().join("co-update/toolchains");
    fs::create_dir_all(&toolchains).expect("a folder");
    symlink(sysroot.trim(), toolchains.join(version)).expect("the compiler that serves");

    let clone = lab.company.path().join("station");
    fs::create_dir_all(clone.join("src")).expect("a folder");
    clone.init("main");
    let package = "name = \"station\"\nversion = \"0.1.0\"\n";
    let manifest = format!("[package]\n{package}edition = \"2024\"\n");
    fs::write(clone.join("Cargo.toml"), manifest).expect("the package");
    let lock = format!("version = 4\n\n[[package]]\n{package}");
    fs::write(clone.join("Cargo.lock"), lock).expect("its lock");
    let code = |speed| {
        format!(
            "fn depart() -> u8 {{\n    {speed}\n}}\n\nfn main() {{\n    depart();\n}}\n\n#[test]\nfn it_departs() {{\n    \
             depart();\n}}\n\n#[test]\nfn it_waits() {{}}\n"
        )
    };
    clone.commit_all("what neither end holds");
    fs::write(clone.join("src/main.rs"), code(1)).expect("the code");
    let base = clone.commit_all("a train");
    fs::write(clone.join("src/main.rs"), code(2)).expect("the code");
    let head = clone.commit_all("a faster train");
    let url = "https://github.com/nobody/station.git";
    clone.run(&["remote", "add", "origin", url]);
    clone.holds_origins("main", &base);

    let co = || {
        let mut co = Command::new(env!("CARGO_BIN_EXE_co"));
        co.env("HOME", lab.home.path())
            .env("CO_STORE", lab.copy.root())
            .env("CO_CLIPPY", TESTED)
            .current_dir(&clone);
        co
    };
    let daemon = lab.rehearsing(lab.copy.root(), lab.home.path());
    let records = daemon
        .expect("a rehearsal")
        .folder()
        .with_file_name("watch-told");
    fs::create_dir_all(&records).expect("the records' folder");
    let mut kept = Restart::of(&records, DEADLINE).expect("a watch on it");
    let serving = co()
        .args(["daemon", "--rehearse", "--tasks"])
        .arg(lab.copy.root())
        .spawn();
    let _serving = Serving(serving.expect("a daemon"));
    let record = records.join("callers-index.json");
    while !record.exists() && kept.wait() {}
    assert!(record.exists(), "the duty had no pass within {DEADLINE:?}");

    let told = iter::repeat_with(|| {
        let asked = co().args(["callers", "of"]).output();
        Done::of(asked.expect("co runs")).expect("texts")
    })
    .take(5)
    .find(|told| !told.stderr.contains("the daemon builds it now"))
    .expect("a build within eight minutes");
    let index = format!("By the index of {}.", &head[..7]);
    assert!(told.stdout.contains(&index), "{told}");
    assert!(told.stdout.contains("depart"), "{told}");

    let asked = co().args(["callers", "tests"]).output();
    let told = Done::of(asked.expect("co runs")).expect("texts");
    assert!(told.stdout.contains("it_departs"), "{told}");
    assert!(!told.stdout.contains("it_waits"), "{told}");
}
