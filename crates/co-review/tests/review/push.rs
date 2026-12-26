//! The change a reviewed push brings, as its manager reads it before the push. A change is judged by all its lines.

use co_core::Sha;
use co_review::push::Shown;

/// A pin to a full commit of `digit`s.
fn pin(digit: char) -> String {
    digit.to_string().repeat(40)
}

/// A change from `base` with `diff`, onto one commit.
fn shown(base: char, diff: &str) -> Shown {
    let commit = |digit: char| -> Sha { pin(digit).parse().expect("a commit") };
    Shown {
        base: commit(base),
        head: commit('f'),
        diff: diff.to_owned(),
    }
}

/// `lines` as the change of one file.
fn file(path: &str, lines: &[String]) -> String {
    format!(
        "diff --git a/{path} b/{path}\nindex 1..2 100644\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n{}\n",
        lines.join("\n")
    )
}

/// Break: let one more kind of line through, or judge a file outside `.github/`.
#[test]
fn only_a_blank_line_a_comment_or_a_plain_name_passes_under_github() {
    let plain = ["+", "+  # checks", "-  - name: build", "+  - name: Build", "+name: CI"].map(String::from);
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
