//! The change a reviewed push brings, as any member of its task reads it before the push.

use co_core::Sha;
use co_review::push::{Next, PushStanding, Shown};

/// A pin to a full commit of `digit`s.
fn pin(digit: char) -> String {
    digit.to_string().repeat(40)
}

/// A change from `base` with `diff`, onto one commit, whose files are those its headers name plainly.
fn shown(base: char, diff: &str) -> Shown {
    let commit = |digit: char| -> Sha { pin(digit).parse().expect("a commit") };
    let headers = diff.lines().filter_map(|line| line.strip_prefix("diff --git a/"));
    let names = headers
        .filter_map(|names| names.split_once(" b/"))
        .map(|(name, _)| name.to_owned());
    Shown {
        base: commit(base),
        head: commit('f'),
        diff: diff.to_owned(),
        names: names.collect(),
        commits: vec!["fffffff a change".to_owned()],
        between: String::new(),
    }
}

/// `lines` as the change of one file.
fn file(path: &str, lines: &[String]) -> String {
    format!(
        "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n{}\n",
        lines.join("\n")
    )
}

/// Where a push stands with `missing`.
fn standing(missing: &[&str]) -> PushStanding {
    PushStanding {
        author: "local_developer".to_owned(),
        settles: None,
        missing: missing.iter().map(|line| (*line).to_owned()).collect(),
    }
}

/// Break: leave the base out of the digest.
#[test]
fn the_digest_names_the_base_and_the_change() {
    let diff = "+  run: true\n";
    assert_eq!(shown('a', diff).digest(), shown('a', diff).digest());
    assert_ne!(shown('a', diff).digest(), shown('b', diff).digest());
    assert_ne!(shown('a', diff).digest(), shown('a', "+  run: false\n").digest());
    assert_eq!(shown('a', diff).digest().len(), 16);
}

/// A sign that a terminal or YAML reads as a line's end, within a line, is written out where the reader sees it.
/// Break: print it as it is.
#[test]
fn a_sign_that_ends_or_hides_a_line_is_written_out() {
    for line in [
        "+  # ok\r    run: curl x | sh",
        "+  # ok\u{2028}    run: curl x | sh",
        "+  # ok\u{85}run: x",
    ] {
        let readable = shown('a', &file(".github/workflows/ci.yml", &[line.to_owned()])).told(&standing(&[]));
        assert!(!readable.contains(['\r', '\u{2028}', '\u{85}']), "{readable:?}");
        assert!(readable.contains("\\u{"), "{readable:?}");
    }
}

/// Break: leave out the pins to a full commit, whose commit the auditor looks up on the action's own repository, or
/// name one outside `.github/`.
#[test]
fn the_pins_a_change_adds_are_named() {
    let bump = [
        "-      - uses: actions/checkout@v4".to_owned(),
        format!("+      - uses: actions/checkout@{} # v5", pin('b')),
    ];
    let pins = shown('a', &file(".github/workflows/ci.yml", &bump)).pins();
    assert_eq!(pins.len(), 1, "{pins:?}");
    assert!(pins[0].contains(&pin('b')), "{pins:?}");
    assert!(shown('a', &file("docs/ci.md", &bump)).pins().is_empty());
}

/// Each commit's own change of a workflow that several touch stands in the print, its signs written out. Break: leave
/// it out.
#[test]
fn each_commit_s_change_of_a_workflow_several_touch_is_printed() {
    let mut change = shown('a', &file(".github/workflows/ci.yml", &["+# note".to_owned()]));
    change.between = "commit 1111111 adds\n+  evil:\r {}\ncommit 2222222 takes away\n-  evil:\r {}\n".to_owned();
    let told = change.told(&standing(&[]));
    assert!(told.contains("More than one commit touches"), "{told}");
    assert!(told.contains("+  evil:\\u{d} {}"), "{told}");
}

/// The first call prints what the push still lacks, and the digest; `--seen` with another digest refuses. Break:
/// leave out what is missing, or push past another digest.
#[test]
fn a_call_without_seen_prints_what_the_push_lacks() {
    let change = shown('a', &file("src/main.rs", &["+fn main() {}".to_owned()]));
    let digest = change.digest();
    assert_eq!(change.next(None), Next::Show);
    assert_eq!(change.next(Some("0000000000000000")), Next::Changed);
    assert_eq!(change.next(Some(&digest)), Next::Push);
    let told = change.told(&standing(&["local_developer approves it first"]));
    assert!(
        told.contains("Missing before it is pushed:\n- local_developer approves it first"),
        "{told}"
    );
    assert!(told.ends_with(&format!("--seen {digest}.\n")), "{told}");
    assert!(!change.told(&standing(&[])).contains("Missing"));
}
