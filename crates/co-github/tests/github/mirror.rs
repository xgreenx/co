//! What git alone says of a merge, and the commits of a base.

use std::env;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use co_fixtures::Suite;
use co_fixtures::github::Repo as _;
use co_github::{FetchLogin, Merging, Mirrors, Source};

use crate::{repo, sha};

/// Break: take every exit but zero for a conflict.
#[test]
fn a_merge_is_clean_or_conflicts_or_fails() {
    let suite = Suite::open().expect("a folder");
    let at = suite.root().join("work");
    at.init("main");
    let commit = |file: &str, text: &str| {
        fs::write(at.join(file), text).expect("a file");
        at.run(&["add", "-A"]);
        at.run(&["commit", "-q", "-m", file]);
        at.run(&["rev-parse", "HEAD"])
    };
    let start = commit("a.txt", "one\n");
    let ours = commit("a.txt", "ours\n");
    at.run(&["checkout", "-q", "--detach", &start]);
    let beside = commit("b.txt", "beside\n");
    let theirs = commit("a.txt", "theirs\n");
    let merge = |theirs: &str| Merging::of(&at.join(".git"), &ours, theirs);
    let Merging::Clean(tree) = merge(&beside).expect("a merge") else {
        panic!("the two merge")
    };
    assert_eq!(at.run(&["cat-file", "-t", &tree]), "tree");
    assert_eq!(
        merge(&theirs).expect("a merge"),
        Merging::Conflicts(vec!["a.txt".to_owned()])
    );
    assert!(merge(&"f".repeat(40)).is_err(), "no such commit");
}

/// Break: list what a merge brought in from its other side, or read any number for a request's.
#[test]
fn the_landings_are_the_base_s_own_commits_with_their_requests() {
    let suite = Suite::open().expect("a folder");
    let origin = suite.root().join("acme/site.git");
    fs::create_dir_all(&origin).expect("a folder");
    origin.run(&["init", "-q", "--bare", "-b", "main"]);
    let work = suite.root().join("work");
    work.init("main");
    let commit = |subject: &str| work.run(&["commit", "-q", "--allow-empty", "-m", subject]);
    commit("The start");
    let start = work.run(&["rev-parse", "HEAD"]);
    commit("Squashed (#10)");
    work.run(&["checkout", "-q", "-b", "side"]);
    commit("On the side (#99)");
    work.run(&["checkout", "-q", "main"]);
    work.run(&[
        "merge",
        "-q",
        "--no-ff",
        "-m",
        "Merge pull request #11 from acme/side",
        "side",
    ]);
    commit("By hand, see (#12) there");
    let push = |at: &Path| work.run(&["push", "-q", &at.display().to_string(), "main"]);
    push(&origin);
    let mirrors = Mirrors {
        folder: suite.root().join("mirrors"),
        source: Source {
            address: format!("file://{}/", suite.root().display()),
            protocol: "file",
            login: FetchLogin::Nobody,
        },
    };
    let mirror = mirrors.of(&repo("acme/site"));
    mirror.fetch(&["main".to_owned()].into(), &[].into()).expect("a fetch");
    let tip = mirror.base("main").expect("the base");
    let found = mirror.landings(&sha(&start), &tip).expect("the landings");
    let found: Vec<Option<u64>> = found.into_iter().map(|one| one.pr.map(|pr| pr.number)).collect();
    assert_eq!(found, [Some(10), Some(11), None]);
}

/// git reads the logins of the home folder's `.netrc` by itself. Breaks, each in turn: leave a fetch that nobody signs in
/// for the user's home; or take it from one that signs in with it.
#[test]
fn a_fetch_has_the_user_s_home_only_where_that_signs_in() {
    let suite = Suite::open().expect("a folder");
    let origin = suite.root().join("origin");
    origin.init("main");
    origin.run(&["commit", "-q", "--allow-empty", "-m", "The start"]);
    let (serves, seen) = (suite.root().join("serves"), suite.root().join("seen"));
    let script = format!(
        "#!/bin/sh\nprintf %s \"$HOME\" > '{}'\nexec git upload-pack '{}'\n",
        seen.display(),
        origin.display()
    );
    fs::write(&serves, script).expect("the server");
    fs::set_permissions(&serves, Permissions::from_mode(0o755)).expect("a program");
    let home_of = |login: FetchLogin| {
        let mirrors = Mirrors {
            folder: suite.root().join("mirrors"),
            source: Source {
                address: format!("ext::{} ", serves.display()),
                protocol: "ext",
                login,
            },
        };
        let mirror = mirrors.of(&repo("acme/site"));
        mirror.fetch(&["main".to_owned()].into(), &[].into()).expect("a fetch");
        let home = fs::read_to_string(&seen).expect("the home");
        (home, mirror.git_dir().display().to_string())
    };
    let (home, copy) = home_of(FetchLogin::Nobody);
    assert_eq!(home, copy);
    let (home, _) = home_of(FetchLogin::Home);
    assert_eq!(home, env::var("HOME").expect("the user's home"));
}
