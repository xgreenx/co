//! The change a reviewed push brings, as its manager reads it before the push.

use co_core::Sha;
use co_review::push::Shown;

/// A change from `base` with `diff`, onto one commit.
fn shown(base: char, diff: &str) -> Shown {
    let commit = |digit: char| -> Sha { digit.to_string().repeat(40).parse().expect("a commit") };
    Shown {
        base: commit(base),
        head: commit('f'),
        diff: diff.to_owned(),
    }
}

/// Break: read the removed lines too, or keep quotes and runs of spaces.
#[test]
fn a_push_names_each_risky_word_a_line_it_adds_holds() {
    let diff =
        "+++ b/.github/workflows/ci.yml\n+    environment: prod\n+  id-token:   'write'\n-  token: ${{ secrets.X }}\n";
    assert_eq!(shown('a', diff).risky(), ["environment:", "id-token: write"]);
    assert_eq!(shown('a', "+  contents: read\n").risky(), Vec::<&str>::new());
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
