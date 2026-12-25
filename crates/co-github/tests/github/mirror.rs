//! What git alone says of a merge, and the commits of a base.

use std::env;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use co_core::PullRequestRef;
use co_fixtures::Suite;
use co_fixtures::github::{Answer, Repo as _, ScriptedGh};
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
    let conflict = merge(&theirs).expect("a merge");
    assert!(
        matches!(&conflict, Merging::Conflicts { files, .. } if files == &["a.txt"]),
        "{conflict:?}"
    );
    assert!(merge(&"f".repeat(40)).is_err(), "no such commit");
}

/// The request's own repository, as GitHub names a branch's.
const SITE: &str = r#"{"full_name":"Acme/Site"}"#;

/// The request changes `a.txt`, and so does the base, twice. Breaks, each in turn: compare no tree, and a line hidden in a
/// merge is covered; look at the newest step alone, and one hidden below it is; ask nothing of the second parent, and any
/// branch comes in; or cover a fork's, and a stranger writes what merges.
#[test]
fn a_head_that_only_takes_the_base_brings_nothing_of_its_own() {
    let suite = Suite::open().expect("a folder");
    let at = suite.root().join("work");
    at.init("main");
    let commit = |files: &[(&str, &str)]| {
        for (file, text) in files {
            fs::write(at.join(file), text).expect("a file");
        }
        at.run(&["add", "-A"]);
        at.run(&["commit", "-q", "-m", "a step"]);
        at.run(&["rev-parse", "HEAD"])
    };
    // A merge of `theirs` into `ours` that leaves `files` so.
    let merged = |ours: &str, theirs: &str, files: &[(&str, &str)]| {
        at.run(&["checkout", "-q", "--detach", ours]);
        at.run(&["merge", "-q", "--no-commit", "--no-ff", "-s", "ours", theirs]);
        commit(files)
    };
    commit(&[("a.txt", "one\n"), ("b.txt", "b\n")]);
    at.run(&["checkout", "-q", "-b", "request"]);
    let pressed = commit(&[("a.txt", "request\n")]);
    at.run(&["checkout", "-q", "main"]);
    let base = commit(&[("a.txt", "base\n"), ("c.txt", "c\n")]);
    let tip = commit(&[("d.txt", "d\n")]);

    let mended = [("a.txt", "both\n"), ("c.txt", "c\n")];
    let once = merged(&pressed, &base, &mended);
    let twice = merged(&once, &tip, &[("d.txt", "d\n")]);
    let hidden = merged(&pressed, &base, &[mended[0], mended[1], ("b.txt", "more\n")]);
    let above_it = merged(&hidden, &tip, &[("d.txt", "d\n")]);
    let clean_and_more = merged(&once, &tip, &[("d.txt", "d\n"), ("a.txt", "more\n")]);
    at.run(&["checkout", "-q", "--detach", &once]);
    let plain = commit(&[("a.txt", "again\n")]);
    at.run(&["checkout", "-q", "--detach", &base]);
    let beside = commit(&[("e.txt", "e\n")]);
    let foreign = merged(&pressed, &beside, &[mended[0], mended[1], ("e.txt", "e\n")]);

    let origin = suite.root().join("acme/site.git");
    fs::create_dir_all(&origin).expect("a folder");
    at.run(&["clone", "-q", "--bare", ".", &origin.display().to_string()]);
    let mirrors = Mirrors {
        folder: suite.root().join("mirrors"),
        source: Source {
            address: format!("file://{}/", suite.root().display()),
            protocol: "file",
            login: FetchLogin::Nobody,
        },
    };
    let cases = [
        ("the pressed commit", &pressed, "open", SITE, false),
        ("one merge", &once, "open", SITE, true),
        (
            "one merge in a fork",
            &once,
            "open",
            r#"{"full_name":"eve/site"}"#,
            false,
        ),
        ("one merge in a fork that is gone", &once, "open", "null", false),
        ("one merge of a closed one", &once, "closed", SITE, false),
        ("two merges", &twice, "open", SITE, true),
        ("a line more in another file", &hidden, "open", SITE, false),
        ("the same below a clean merge", &above_it, "open", SITE, false),
        ("a line more in a clean merge", &clean_and_more, "open", SITE, false),
        ("a plain commit", &plain, "open", SITE, false),
        ("a branch that is not the base", &foreign, "open", SITE, false),
    ];
    for (why, head, state, repo, covered) in cases {
        let to = format!("+{head}:refs/pull/12/head");
        at.run(&["push", "-q", &origin.display().to_string(), &to]);
        let script = ScriptedGh::new(&[Answer::ok(format!(
            r#"{{"state":"{state}","merged":false,"merged_by":null,"head":{{"sha":"{head}","repo":{repo}}},"base":{{"ref":"main"}},
                "mergeable_state":"clean","draft":false,"node_id":"PR_12"}}"#
        ))]);
        let request = "https://github.com/acme/site/pull/12".parse().expect("a pull request");
        let found = mirrors.mended(&script.gh(), &request, &sha(&pressed), "main");
        assert_eq!(found.expect("git answers"), covered.then(|| sha(head)), "{why}");
    }
}

/// Breaks, each in turn: compare the files that differ and not what is in them; try the revert on the merge's own commit,
/// not on the base as it stands; or take a request for merged that isn't.
#[test]
fn a_request_takes_a_merge_back_where_it_leaves_what_git_would() {
    let suite = Suite::open().expect("a folder");
    let at = suite.root().join("work");
    at.init("main");
    let commit = |files: &[(&str, &str)]| {
        for (file, text) in files {
            fs::write(at.join(file), text).expect("a file");
        }
        at.run(&["add", "-A"]);
        at.run(&["commit", "-q", "-m", "a step"]);
        at.run(&["rev-parse", "HEAD"])
    };
    let on = |start: &str| at.run(&["checkout", "-q", "--detach", start]);
    let start = commit(&[("a.txt", "a\n"), ("b.txt", "b\n"), ("d.txt", "d\n")]);
    let squashed = commit(&[("a.txt", "bad\n"), ("b.txt", "bad\n")]);
    commit(&[("c.txt", "c\n")]);
    on(&start);
    let side = commit(&[("d.txt", "bad\n")]);
    at.run(&["checkout", "-q", "main"]);
    at.run(&["merge", "-q", "--no-ff", "-m", "a merge", &side]);
    let joined = at.run(&["rev-parse", "HEAD"]);
    let tip = commit(&[("c.txt", "more\n")]);

    let whole = commit(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let more = commit(&[("c.txt", "hidden\n")]);
    on(&tip);
    let part = commit(&[("a.txt", "a\n")]);
    on(&tip);
    let otherwise = commit(&[("a.txt", "a\n"), ("b.txt", "else\n")]);
    on(&squashed);
    let from_below = commit(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
    on(&tip);
    let of_the_joined = commit(&[("d.txt", "d\n")]);
    at.run(&["branch", "-f", "main", &tip]);

    let origin = suite.root().join("acme/site.git");
    fs::create_dir_all(&origin).expect("a folder");
    at.run(&["clone", "-q", "--bare", ".", &origin.display().to_string()]);
    let mirrors = Mirrors {
        folder: suite.root().join("mirrors"),
        source: Source {
            address: format!("file://{}/", suite.root().display()),
            protocol: "file",
            login: FetchLogin::Nobody,
        },
    };
    let request: PullRequestRef = "https://github.com/acme/site/pull/12".parse().expect("a pull request");
    let undone = "https://github.com/acme/site/pull/11";
    let elsewhere = "https://github.com/acme/other/pull/11";
    let cases = [
        ("the whole of it", &whole, undone, &squashed, true, true),
        ("from an older base", &from_below, undone, &squashed, true, true),
        ("of a merge commit", &of_the_joined, undone, &joined, true, true),
        ("a line more", &more, undone, &squashed, true, false),
        ("a part of it", &part, undone, &squashed, true, false),
        (
            "other lines in the same files",
            &otherwise,
            undone,
            &squashed,
            true,
            false,
        ),
        ("another merge", &whole, undone, &joined, true, false),
        ("an open one", &whole, undone, &squashed, false, false),
        ("a commit beside the base", &whole, undone, &more, true, false),
        ("another repository's", &whole, elsewhere, &squashed, true, false),
    ];
    for (why, head, undone, landed, merged, takes_back) in cases {
        let to = format!("+{head}:refs/pull/12/head");
        at.run(&["push", "-q", &origin.display().to_string(), &to]);
        let state = if merged { "closed" } else { "open" };
        let script = ScriptedGh::new(&[Answer::ok(format!(
            r#"{{"state":"{state}","merged":{merged},"merged_by":null,"merge_commit_sha":"{landed}",
                "head":{{"sha":"{side}","repo":{SITE}}},"base":{{"ref":"main"}},"mergeable_state":"unknown","draft":false,
                "node_id":"PR_11"}}"#
        ))]);
        let undone = undone.parse().expect("a pull request");
        let found = mirrors.takes_back(&script.gh(), (&request, &sha(head)), "main", &undone);
        let found = found.expect("git answers");
        assert_eq!(found.is_none(), takes_back, "{why}: {found:?}");
    }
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
