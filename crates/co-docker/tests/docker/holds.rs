//! Who holds the machine, and what a moment asks for.

use co_docker::{
    Because,
    DockerRules,
    Due,
    HoldError,
    Holder,
    Holds,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

fn rules() -> DockerRules {
    toml::from_str(
        "cores = 4\nmemory_gib = 8\nlongest = \"30m\"\nremind = \"5m\"\ngrace = \"5m\"",
    )
    .expect("the rules")
}

/// The moment `minutes` after the first.
fn at(minutes: i64) -> Timestamp {
    Timestamp::UNIX_EPOCH + SignedDuration::from_mins(minutes)
}

fn mins(minutes: i64) -> SignedDuration {
    SignedDuration::from_mins(minutes)
}

fn ada() -> Holder {
    Holder::Member {
        name: "ada".parse().expect("a name"),
        task: "T-0001".parse().expect("a task"),
    }
}

/// Ada's hold of 30 minutes, from the first moment on.
fn held() -> Holds {
    let mut holds = Holds::default();
    let because = Because::try_from("the migration's test".to_owned()).expect("a reason");
    let until = holds.hold(ada(), Some(because), mins(30), (at(0), &rules()));
    assert_eq!(until, Ok(at(30)));
    holds
}

/// Breaks: end a hold only on `done`; count the grace from the moment that is looked at, not from the end; or keep that
/// end in memory alone.
#[test]
fn the_machine_goes_off_the_grace_after_the_last_hold_ended() {
    let mut holds = held();
    holds
        .hold(Holder::Owner, None, mins(10), (at(0), &rules()))
        .expect("a hold");
    assert_eq!(holds.due(true, at(10), &rules()).off_at, None);
    let ended = holds.due(true, at(32), &rules());
    assert_eq!(
        (ended.off, ended.off_at, ended.next),
        (false, Some(at(35)), Some(at(35)))
    );
    let kept = serde_json::to_string(&holds).expect("the holds");
    let mut again: Holds = serde_json::from_str(&kept).expect("the holds");
    assert!(!again.due(true, at(34), &rules()).off);
    assert!(again.due(true, at(35), &rules()).off);
    assert_eq!(again.due(false, at(36), &rules()), Due::default());
}

/// Break: move the end alone, and everybody reads the reason of an hour ago.
#[test]
fn a_second_hold_says_anew_what_it_is_for() {
    let mut holds = held();
    let because = Because::try_from("the page's test".to_owned()).expect("a reason");
    let until = holds.hold(ada(), Some(because.clone()), mins(30), (at(5), &rules()));
    assert_eq!(until, Ok(at(35)));
    let [hold] = holds.all() else {
        panic!("{holds:?}")
    };
    assert_eq!(hold.because, Some(because));
}

/// Breaks: remind at every look; remind of an end that was moved; or not of the new one.
#[test]
fn a_holder_is_reminded_once_for_each_end() {
    let mut holds = held();
    assert_eq!(holds.due(true, at(24), &rules()).next, Some(at(25)));
    assert_eq!(holds.due(true, at(25), &rules()).remind.len(), 1);
    assert_eq!(holds.due(true, at(26), &rules()).remind, []);
    assert_eq!(
        holds.extend(&ada(), mins(30), (at(27), &rules())),
        Ok(at(57))
    );
    let after = holds.due(true, at(30), &rules());
    assert_eq!((after.remind.len(), after.next), (0, Some(at(52))));
    assert_eq!(holds.due(true, at(52), &rules()).remind.len(), 1);
}

/// Breaks: drop a check; or let a shorter time move the end back.
#[test]
fn a_hold_ends_within_the_longest_time_and_never_earlier_than_it_did() {
    let mut holds = held();
    let longest = HoldError::TooLong { longest: mins(30) };
    assert_eq!(
        holds.extend(&ada(), mins(31), (at(1), &rules())),
        Err(longest)
    );
    assert_eq!(
        holds.extend(&ada(), mins(0), (at(1), &rules())),
        Err(HoldError::NoTime)
    );
    assert_eq!(
        holds.extend(&Holder::Owner, mins(5), (at(1), &rules())),
        Err(HoldError::NotHeld)
    );
    assert_eq!(holds.extend(&ada(), mins(5), (at(1), &rules())), Ok(at(30)));
    assert_eq!(
        holds.hold(ada(), None, mins(5), (at(1), &rules())),
        Ok(at(30))
    );
    assert_eq!(holds.all().len(), 1);
    assert!(holds.done(&ada()));
    assert!(!holds.done(&ada()));
}

/// Break: take a text that a terminal or a second line could make something else of.
#[test]
fn a_reason_is_one_short_line() {
    for text in [
        "",
        "  ",
        "two\nlines",
        "a \u{1b}[31mcolour",
        &"x".repeat(201),
    ] {
        assert!(Because::try_from(text.to_owned()).is_err(), "{text:?}");
    }
}
