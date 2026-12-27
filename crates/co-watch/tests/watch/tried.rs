//! What fails for an hour: whom it is told to, how often, and what is said once it works again.

use std::collections::BTreeSet;

use co_messages::messages::record::Wake;
use co_watch::{
    duty::Tell,
    tried::{
        Failing,
        Tried,
    },
};
use jiff::Timestamp;

const START: &str = "2026-12-08T12:00:00Z";

/// `what`, told to `to`, as a turn tried it.
fn tried(what: &str, to: &str, failed: Option<&str>) -> Tried {
    Tried {
        what: what.to_owned(),
        to: to.to_owned(),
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
            "**Failing for an hour.** You hear once when it works.\n\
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
