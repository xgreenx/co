//! `co lint` over a checkout: which places it tells, and what `--since` leaves out.

use std::fs;
use std::path::Path;
use std::process::Command;

use co_fixtures::github::Repo as _;
use tempfile::TempDir;

use crate::ran::Ran;

/// Types for a member and a commit, each the value of its name in eight fields.
fn types() -> String {
    let held = |n: u8| format!("struct S{n} {{ member: Member, sha: Sha }}\n");
    let types = "pub struct Member(String);\npub struct Sha(String);\n".to_owned();
    types + &(0..8).map(held).collect::<String>()
}

/// A checkout with one commit, in which `old` takes a member and a commit as texts.
fn checkout() -> TempDir {
    let checkout = TempDir::new().expect("a folder");
    let root = checkout.path();
    root.init("main");
    fs::create_dir(root.join("src")).expect("its source");
    fs::write(root.join("src/types.rs"), types()).expect("the types");
    fs::write(root.join("src/lib.rs"), "fn old(member: &str, sha: &str) {}\n").expect("the code");
    root.run(&["add", "src"]);
    root.run(&["commit", "-m", "first"]);
    checkout
}

fn lint(root: &Path, args: &[&str]) -> Ran {
    Ran::of(
        Command::new(env!("CARGO_BIN_EXE_co"))
            .arg("lint")
            .args(args)
            .current_dir(root),
    )
}

/// The function each line of `ran` tells of, with its place.
fn told(ran: &Ran) -> Vec<&str> {
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "it stops nothing");
    ran.out.lines().filter_map(|line| line.split('(').next()).collect()
}

/// Breaks: tell an old place that only moved in its file; leave out a file the commit has not; learn the types from the
/// named file alone.
#[test]
fn since_a_commit_only_the_new_places_are_told() {
    let checkout = checkout();
    let root = checkout.path();
    assert_eq!(told(&lint(root, &[])), ["src/lib.rs:1: `old"]);
    assert!(told(&lint(root, &["--since", "HEAD"])).is_empty());

    let more = "\nfn old(member: &str, sha: &str) {}\nfn new(sha: &str, member: &str) {}\n";
    fs::write(root.join("src/lib.rs"), more).expect("the code");
    fs::write(root.join("src/fresh.rs"), "fn fresh(member: &str, sha: &str) {}\n").expect("a new file");
    let since = lint(root, &["--since", "HEAD"]);
    assert_eq!(told(&since), ["src/fresh.rs:1: `fresh", "src/lib.rs:3: `new"]);
    let one = lint(root, &["src/lib.rs", "--since", "HEAD"]);
    assert_eq!(told(&one), ["src/lib.rs:3: `new"]);
}

/// Break: take a commit nobody knows for one without files, and every place is new.
#[test]
fn a_commit_the_checkout_does_not_have_is_refused() {
    let ran = lint(checkout().path(), &["--since", "nosuch"]);
    assert_eq!((ran.code, ran.out.as_str()), (Some(1), ""));
}
