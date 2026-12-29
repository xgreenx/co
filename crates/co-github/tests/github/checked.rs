//! Which commit of main a program is built of, by how the checks of each stand.

use co_core::Sha;
use co_github::Checked;

/// The commit whose hash repeats `letter`.
fn sha(letter: char) -> Sha {
    letter.to_string().repeat(40).parse().expect("a commit")
}

/// Main holds `d`, the newest, down to `a`. Breaks: wait for checks that go on; build one that waits behind another, which
/// GitHub drops at the next push; build one whose checks failed or never began.
#[test]
fn a_build_takes_the_commit_that_is_checked_now_else_the_newest_that_passed() {
    let later = ['d', 'c', 'b', 'a'].map(sha);
    for (passed, under_way, fell, builds) in [
        ("", "d", "", Some('d')),
        ("a", "dc", "b", Some('c')),
        ("ca", "b", "d", Some('c')),
        ("b", "", "dc", Some('b')),
        ("", "", "cb", None),
    ] {
        let all = |letters: &str| letters.chars().map(sha).collect();
        let checked = Checked {
            passed: all(passed),
            under_way: all(under_way),
            fell: all(fell),
        };
        assert_eq!(
            checked.to_build(&later).cloned(),
            builds.map(sha),
            "passed {passed}, under way {under_way}, failed {fell}"
        );
    }
}

/// Break: take a commit for a failed one that passed, or that is checked again.
#[test]
fn a_commit_failed_where_no_other_run_of_it_passed_or_goes_on() {
    let all = |letters: &str| letters.chars().map(sha).collect();
    let checked = Checked {
        passed: all("a"),
        under_way: all("b"),
        fell: all("abc"),
    };
    let failed = ['a', 'b', 'c', 'd'].map(|one| checked.failed(&sha(one)));
    assert_eq!(failed, [false, false, true, false]);
}
