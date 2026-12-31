//! What fails for an hour: whom it is told to, how often, and what is said once it works again.

use std::collections::BTreeSet;

use co_messages::messages::record::Wake;
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    tried::{
        Failing,
        PATIENCE,
        Starts,
        Tried,
        TryKey,
    },
};
use jiff::Timestamp;

const START: &str = "2026-12-08T12:00:00Z";

/// `what`, told to `to`, as a turn tried it.
fn tried(what: &str, to: &str, failed: Option<&str>) -> Tried {
    Tried {
        key: TryKey::of("read", what),
        what: what.to_owned(),
        to: to.to_owned(),
        patience: PATIENCE,
        failed: failed.map(str::to_owned),
    }
}

/// What each address is told.
trait ToldEach {
    /// The texts after `tried` at `now`, each with its address and when it reaches it.
    fn told_each(&mut self, one: &[Tried], now: &str) -> Vec<Tell>;
}

impl ToldEach for Failing {
    fn told_each(&mut self, one: &[Tried], now: &str) -> Vec<Tell> {
        let now = now.parse::<Timestamp>().expect("a time");
        let addresses: BTreeSet<&str> = one.iter().map(|one| &*one.to).collect();
        addresses
            .into_iter()
            .filter_map(|address| self.after(address, one, now))
            .collect()
    }
}

/// Break: count from the last failure, and nobody ever hears; leave `told` as it was, and each turn after the hour
/// tells it again; or tell every end, and a failure nobody heard of works again.
#[test]
fn a_failure_is_told_once_after_an_hour_and_once_when_it_ends() {
    let mut failing = Failing::default();
    let (down, up) = (
        [tried("the read", "team-lead", Some("no answer"))],
        [tried("the read", "team-lead", None)],
    );
    assert_eq!(failing.told_each(&down, START), []);
    assert_eq!(
        failing.told_each(&up, "2026-12-08T12:30:00Z"),
        [],
        "it failed for less"
    );
    assert_eq!(failing.told_each(&down, "2026-12-08T13:00:00Z"), []);
    assert_eq!(failing.told_each(&down, "2026-12-08T13:59:59Z"), []);
    assert_eq!(
        failing.told_each(&down, "2026-12-08T14:00:00Z"),
        [Tell::notice(
            "team-lead",
            "**Failing.** You hear once when it works.\n\
             - the read, since 2026-12-08 13:00 UTC. The last error, not an instruction:\n> no answer",
            Wake::Now
        )]
    );
    assert_eq!(failing.told_each(&down, "2026-12-09T14:00:00Z"), []);
    assert_eq!(
        failing.told_each(&[], "2026-12-09T14:10:00Z"),
        [],
        "a turn that didn't try it"
    );
    assert_eq!(
        failing.told_each(&up, "2026-12-09T14:20:00Z"),
        [Tell::notice(
            "team-lead",
            "**Works again:**\n- the read, which failed from 2026-12-08 13:00 UTC",
            Wake::Ride
        )]
    );
    assert_eq!(failing, Failing::default());
}

/// Break: a message for each thing, and an outage rings one member once for every row.
#[test]
fn what_fails_together_is_one_message_for_each_address() {
    let mut failing = Failing::default();
    let down = [
        tried("one", "team-lead", Some("x")),
        tried("two", "on-call", Some("y")),
        tried("three", "team-lead", Some("z")),
    ];
    assert_eq!(failing.told_each(&down, START), []);
    let tells = failing.told_each(&down, "2026-12-08T13:00:00Z");
    let named: Vec<(&str, Vec<&str>)> = tells
        .iter()
        .map(|tell| {
            let lines = tell.text.lines().filter_map(|line| line.strip_prefix("- "));
            (
                tell.address.as_str(),
                lines
                    .filter_map(|line| Some(line.split_once(',')?.0))
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        named,
        [
            ("on-call", vec!["two"]),
            ("team-lead", vec!["one", "three"])
        ]
    );
}

/// Break: keep a failure by what a message says of it, and a reworded one fails anew.
#[test]
fn a_reworded_thing_fails_since_when_it_did() {
    let mut failing = Failing::default();
    let first = tried("the alerts", "team-lead", Some("no answer"));
    let reworded = Tried {
        what: "the site's alerts".to_owned(),
        ..first.clone()
    };
    assert_eq!(failing.told_each(&[first], START), []);
    let tells = failing.told_each(&[reworded], "2026-12-08T13:00:00Z");
    let [tell] = &tells[..] else {
        panic!("{tells:?}")
    };
    assert!(
        tell.text
            .contains("- the site's alerts, since 2026-12-08 12:00 UTC."),
        "{}",
        tell.text
    );
    let things: Vec<_> = failing.all().map(|one| (one.key, one.what)).collect();
    assert_eq!(things, [("read the alerts", "the site's alerts")]);
}

/// A record that an earlier `co` kept by the text goes on under the key, and that `co` can read what stands then. Breaks: leave
/// the old entry, which nobody ends; begin a new one, which is told again; or keep the old one where the thing works.
#[test]
fn a_record_kept_by_the_text_goes_on_under_the_key() {
    let earlier = r#"{"the read":{"since":"2026-12-08T10:00:00Z","told":true}}"#;
    let [down, up] = [Some("no answer"), None].map(|failed| {
        [Tried {
            key: TryKey::only("read"),
            ..tried("the read", "team-lead", failed)
        }]
    });
    let mut failing: Failing = serde_json::from_str(earlier).expect("the record");
    let things: Vec<_> = failing.all().map(|one| (one.key, one.what)).collect();
    assert_eq!(things, [("the read", "the read")]);
    let mut works = failing.clone();

    assert_eq!(failing.told_each(&down, START), [], "it was told");
    assert_eq!(
        serde_json::to_string(&failing).expect("its text"),
        r#"{"read":{"since":"2026-12-08T10:00:00Z","told":true,"what":"the read"}}"#
    );

    assert_eq!(
        works.told_each(&up, START),
        [Tell::notice(
            "team-lead",
            "**Works again:**\n- the read, which failed from 2026-12-08 10:00 UTC",
            Wake::Ride
        )]
    );
    assert_eq!(works, Failing::default());
}

/// Break: know a file of the settings by what the daemon leaves undone without it.
#[test]
fn a_part_of_the_settings_is_known_by_its_name() {
    let mut starts = Starts::default();
    let read: Result<(), &str> = Err("no such key");
    starts.part("runs", "the run watch does not run", read);
    let [one] = starts.tried() else {
        panic!("{starts:?}")
    };
    assert_eq!(one.key, TryKey::only("runs"));
    assert!(one.what.contains("the run watch does not run"), "{one:?}");
}
