//! Which commit of main a program is built of, by how the checks of each stand.

use co_core::Sha;
use co_github::{
    Checked,
    Standing::{
        self,
        Dropped,
        Failed,
        Passed,
        UnderWay,
    },
};

/// The commit whose hash repeats `letter`.
fn sha(letter: char) -> Sha {
    letter.to_string().repeat(40).parse().expect("a commit")
}

/// The commits of `runs`, by their letters.
fn checked(runs: &[(char, Standing)]) -> Checked {
    runs.iter()
        .map(|(one, stands)| (sha(*one), *stands))
        .collect()
}

/// Main holds `d`, the newest, down to `a`. Breaks: wait for checks that go on; build one that waits behind another, which
/// GitHub drops at the next push; build one whose checks failed or never began; build after a red commit before the
/// newest that passed; take one that GitHub dropped for a red one.
#[test]
fn a_build_takes_the_commit_that_is_checked_now_else_the_newest_that_passed() {
    let later = ['d', 'c', 'b', 'a'].map(sha);
    for (runs, builds) in [
        (vec![('d', UnderWay)], Some('d')),
        (
            vec![
                ('d', UnderWay),
                ('c', UnderWay),
                ('b', Dropped),
                ('a', Passed),
            ],
            Some('c'),
        ),
        (
            vec![('d', UnderWay), ('c', Failed), ('a', Passed)],
            Some('a'),
        ),
        (vec![('d', UnderWay), ('c', Failed)], Some('d')),
        (
            vec![('d', Failed), ('c', Passed), ('b', UnderWay)],
            Some('c'),
        ),
        (vec![('d', Dropped), ('b', Passed)], Some('b')),
        (vec![('c', Failed), ('b', Dropped)], None),
    ] {
        let next = checked(&runs).to_build(&later).cloned();
        assert_eq!(next, builds.map(sha), "{runs:?}");
    }
}

/// Break: take a commit for a failed one that passed, or that is checked again.
#[test]
fn a_run_that_passed_or_goes_on_tells_before_one_that_failed() {
    let runs = [
        ('a', Failed),
        ('a', Passed),
        ('b', UnderWay),
        ('b', Failed),
        ('c', Dropped),
        ('c', Failed),
    ];
    let checked = checked(&runs);
    let stands = ['a', 'b', 'c', 'd'].map(|one| checked.of(&sha(one)));
    assert_eq!(stands, [Some(Passed), Some(UnderWay), Some(Failed), None]);
}
