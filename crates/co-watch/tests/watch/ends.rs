//! The wait of a restart for the builds that go on.

use std::{
    thread,
    time::Duration,
};

use co_watch::ends::{
    Builds,
    Waited,
    Whose,
};

/// Far longer than any wait here takes.
const LONG: Duration = Duration::from_secs(60);

/// Breaks: look for the word to go at once only as a wait begins; name one of the builds alone; or leave a part of a longer
/// name behind the next one.
#[test]
fn a_wait_for_two_builds_ends_with_them_or_at_the_word_to_go_at_once() {
    let state = tempfile::tempdir().expect("a folder");
    let builds = Builds::of(state.path());
    let commit = "a".repeat(40);
    let begin = |whose, repo: &str| {
        let what = (
            &repo.parse().expect("a repository"),
            &commit.parse().expect("a commit"),
        );
        let begun = builds.begin(whose, what).expect("the lock");
        begun.expect("no restart waits")
    };
    drop(begin(Whose::Ours, "acme/station-of-the-north"));
    let ours = begin(Whose::Ours, "acme/station");
    let theirs = begin(Whose::Strangers, "acme/yard");
    let halted = builds.halt().expect("the lock");
    assert_eq!(
        halted.under_way().expect("their names"),
        [
            format!("acme/station at {commit}"),
            format!("acme/yard at {commit}")
        ]
    );

    let at_once = thread::scope(|scope| {
        let waiting = scope.spawn(|| halted.ended_within(LONG));
        let at_once = builds.at_once().expect("the lock");
        let waited = waiting.join().expect("the wait").expect("the locks");
        assert_eq!(waited, Waited::AtOnce);
        at_once
    });
    drop(at_once);

    let waited = thread::scope(|scope| {
        let waiting = scope.spawn(|| halted.ended_within(LONG));
        drop((ours, theirs));
        waiting.join().expect("the wait").expect("the locks")
    });
    assert_eq!(waited, Waited::Ended);
}
