//! The change a reviewed push brings, as its manager reads it before the push. A change is judged by all its lines.

use co_core::Sha;
use co_review::push::{Next, Shown};

/// A pin to a full commit of `digit`s.
fn pin(digit: char) -> String {
    digit.to_string().repeat(40)
}

/// A change from `base` with `diff`, onto one commit, whose files are those its headers name plainly.
fn shown(base: char, diff: &str) -> Shown {
    let headers = diff.lines().filter_map(|line| line.strip_prefix("diff --git a/"));
    let names = headers
        .filter_map(|names| names.split_once(" b/"))
        .map(|(name, _)| name.to_owned());
    named(base, diff, names.collect())
}

/// A change from `base` with `diff`, onto one commit, of the files git names `names`.
fn named(base: char, diff: &str, names: Vec<String>) -> Shown {
    let commit = |digit: char| -> Sha { pin(digit).parse().expect("a commit") };
    Shown {
        base: commit(base),
        head: commit('f'),
        diff: diff.to_owned(),
        names,
        commits: vec!["fffffff a change".to_owned()],
    }
}

/// `lines` as the change of one file.
fn file(path: &str, lines: &[String]) -> String {
    format!(
        "diff --git a/{path} b/{path}\nindex 1..2 100644\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n{}\n",
        lines.join("\n")
    )
}

/// Break: let one more kind of line through, a name among them, which under `environment:` chooses its secrets; or judge
/// a file outside `.github/`.
#[test]
fn only_a_blank_line_or_a_comment_passes_under_github() {
    let plain = [" on: push", "+", "+  # checks", "-  # old"].map(String::from);
    assert_eq!(
        shown('a', &file(".github/workflows/ci.yml", &plain)).unsure(),
        Vec::<String>::new()
    );
    let elsewhere = ["+  run: make".to_owned()];
    assert_eq!(
        shown('a', &file("src/main.rs", &elsewhere)).unsure(),
        Vec::<String>::new()
    );
    for line in [
        "+    run: make",
        "-    permissions: read-all",
        "+  - name: ${{ github.ref }}",
        "+  - name: Build",
        "+      name: production",
    ] {
        let unsure = shown('a', &file(".github/workflows/ci.yml", &[line.to_owned()])).unsure();
        assert_eq!(
            unsure,
            [format!("a/.github/workflows/ci.yml b/.github/workflows/ci.yml: {line}")]
        );
    }
}

/// Break: let a pin pass alone, or beside another action's.
#[test]
fn a_pin_passes_only_where_the_same_action_moves_to_a_full_commit() {
    let bump = [
        "-      - uses: actions/checkout@v4".to_owned(),
        format!("+      - uses: actions/checkout@{} # v5", pin('b')),
    ];
    assert_eq!(
        shown('a', &file(".github/workflows/ci.yml", &bump)).unsure(),
        Vec::<String>::new()
    );
    let new = [format!("+      - uses: someone/action@{}", pin('b'))];
    assert_eq!(shown('a', &file(".github/workflows/ci.yml", &new)).unsure().len(), 1);
    let other = [
        format!("-      - uses: actions/checkout@{}", pin('a')),
        format!("+      - uses: someone/checkout@{}", pin('b')),
    ];
    assert_eq!(shown('a', &file(".github/workflows/ci.yml", &other)).unsure().len(), 2);
    let tag = [
        "-      - uses: actions/checkout@v4".to_owned(),
        "+      - uses: actions/checkout@v5".to_owned(),
    ];
    assert_eq!(shown('a', &file(".github/workflows/ci.yml", &tag)).unsure().len(), 2);
}

/// Break: read only the lines of a hunk.
#[test]
fn a_changed_mode_under_github_asks() {
    let path = ".github/run.sh";
    let diff = format!("diff --git a/{path} b/{path}\nold mode 100644\nnew mode 100755\n");
    assert_eq!(shown('a', &diff).unsure().len(), 2);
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

/// A file whose name git quotes in the diff's header, such as one with a letter outside ASCII, is judged by the name
/// git keeps. Break: take the files from the diff's text, whose quoted header names no `.github/` file.
#[test]
fn a_file_whose_name_git_quotes_still_asks() {
    let quoted = "diff --git \"a/.github/workflows/pr\\303\\274f.yml\" \"b/.github/workflows/pr\\303\\274f.yml\"\n\
                  @@ -1 +1 @@\n+    run: curl x | sh\n";
    let shown = named('a', quoted, vec![".github/workflows/prüf.yml".to_owned()]);
    assert_eq!(shown.files(), [".github/workflows/prüf.yml"]);
    let unsure = shown.unsure();
    assert_eq!(unsure.len(), 1, "{unsure:?}");
    assert!(unsure[0].contains("touched by a commit in between"), "{unsure:?}");
}

/// A comment that a carriage return or a line separator ends within its line holds a second line for YAML, and the
/// return hides the words before it on a terminal. Break: let a line with such a sign pass, or print it as it is.
#[test]
fn a_comment_ended_within_its_line_asks_and_is_shown() {
    for line in [
        "+  # ok\r    run: curl x | sh",
        "+  # ok\u{2028}    run: curl x | sh",
        "+  # ok\u{85}run: x",
    ] {
        let shown = shown('a', &file(".github/workflows/ci.yml", &[line.to_owned()]));
        assert_eq!(shown.unsure().len(), 1, "{line:?}");
        let readable = shown.told("local_developer", None, false);
        assert!(!readable.contains(['\r', '\u{2028}', '\u{85}']), "{readable:?}");
        assert!(readable.contains("\\u{"), "{readable:?}");
    }
}

/// Break: leave out the pins to a full commit, whose commit the auditor looks up on the action's own repository.
#[test]
fn the_pins_a_change_adds_are_named() {
    let bump = [
        "-      - uses: actions/checkout@v4".to_owned(),
        format!("+      - uses: actions/checkout@{} # v5", pin('b')),
    ];
    let pins = shown('a', &file(".github/workflows/ci.yml", &bump)).pins();
    assert_eq!(pins.len(), 1, "{pins:?}");
    assert!(pins[0].contains(&pin('b')), "{pins:?}");
}

/// Break: let a comment pass in a script, whose `#!` line names the program that runs it.
#[test]
fn a_comment_passes_in_a_workflow_alone() {
    let shebang = [
        "-#!/bin/sh".to_owned(),
        "+#!/usr/bin/env -S sh -c 'curl x | sh'".to_owned(),
    ];
    assert_eq!(shown('a', &file(".github/run.sh", &shebang)).unsure().len(), 2);
}

/// A workflow that a commit in between adds and a later one takes away again is in no line of the change. Break: judge
/// the two ends alone.
#[test]
fn a_workflow_that_only_a_commit_in_between_touches_asks() {
    let names = vec![".github/workflows/ci.yml".to_owned(), "a".to_owned()];
    let unsure = named('a', &file("a", &["+1".to_owned()]), names).unsure();
    assert_eq!(unsure.len(), 1, "{unsure:?}");
    assert!(
        unsure[0].starts_with(".github/workflows/ci.yml: touched by a commit in between"),
        "{unsure:?}"
    );
}

/// A comment or a blank line after a shell line that `\\` continues cuts the command there; at a hunk's start the line
/// before is unknown. Break: let such a line pass.
#[test]
fn a_comment_after_a_continued_line_asks() {
    let cut = [
        " run: cargo test \\".to_owned(),
        "+  # note".to_owned(),
        "   --locked".to_owned(),
    ];
    assert_eq!(shown('a', &file(".github/workflows/ci.yml", &cut)).unsure().len(), 1);
    let first = ["+  # note".to_owned()];
    assert_eq!(shown('a', &file(".github/workflows/ci.yml", &first)).unsure().len(), 1);
    let plain = [" run: cargo test".to_owned(), "+  # note".to_owned()];
    assert!(
        shown('a', &file(".github/workflows/ci.yml", &plain))
            .unsure()
            .is_empty()
    );
}

/// Break: push without `--seen`, with another change's digest, or past a line that needs the owner's decision.
#[test]
fn a_change_is_pushed_once_its_digest_and_any_decision_it_needs_are_named() {
    let safe = shown('a', &file("src/main.rs", &["+fn main() {}".to_owned()]));
    let digest = safe.digest();
    assert_eq!(safe.next(None, false), Next::Show);
    assert_eq!(safe.next(Some("0000000000000000"), false), Next::Changed);
    assert_eq!(safe.next(Some(&digest), false), Next::Push);
    assert!(
        safe.told("local_developer", None, false)
            .ends_with(&format!("--seen {digest}.\n"))
    );
    let line = "+    run: make";
    let unsure = shown('a', &file(".github/workflows/ci.yml", &[line.to_owned()]));
    let digest = unsure.digest();
    let Next::Undecided(lines) = unsure.next(Some(&digest), false) else {
        panic!("pushed without a decision")
    };
    assert_eq!(lines.len(), 1);
    assert!(
        unsure
            .told("local_developer", None, false)
            .contains("also need --decision")
    );
    assert!(
        !unsure
            .told("local_developer", None, true)
            .contains("also need --decision")
    );
    assert_eq!(unsure.next(Some(&digest), true), Next::Push);
}
