//! Members whose wait for somebody else is over: when each hears of its next piece, and how often.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::Refusal;
use co_ledger::times::WaitsEnd;
use co_watch::{
    duty::{
        Duty as _,
        Passed,
        RETRY,
    },
    waitends::{
        Staying,
        WaitEnds,
    },
};
use jiff::Timestamp;

use crate::duties::Desk;

const BEFORE: &str = "2026-12-17T10:00:00Z";
const END: &str = "2026-12-17T10:15:00Z";
const AFTER: &str = "2026-12-17T10:16:00Z";

/// Members that stay until the moments a test says, read at its `at`.
struct Until {
    at: Timestamp,
    ends: BTreeSet<(Timestamp, String)>,
    /// What each hears then; one that is not named here does not read.
    hears: BTreeMap<String, Option<String>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Staying for Until {
    fn ends(&self) -> Result<WaitsEnd, Refusal> {
        let ends = self.ends.iter().filter(|(end, _)| *end > self.at);
        Ok(WaitsEnd {
            at: self.at,
            ends: ends.cloned().collect(),
        })
    }

    fn after(&self, member: &str, _: Timestamp) -> Result<Option<String>, Refusal> {
        self.asked.lock().expect("the asks").push(member.to_owned());
        let hears = self.hears.get(member).cloned();
        hears.ok_or_else(|| Refusal::new("it does not read".to_owned()))
    }
}

impl Desk {
    /// One turn at `now`, over the members that stay until `ends` and hear `hears`: the texts told, whose next piece was
    /// asked for, and how long the duty then sleeps.
    fn wait_ends(
        &self,
        now: &str,
        ends: &[(&str, &str)],
        hears: &[(&str, Option<&str>)],
    ) -> (Vec<String>, Vec<String>, Duration) {
        self.at(now);
        let at: Timestamp = now.parse().expect("a moment");
        let end = |(end, member): &(&str, &str)| {
            (end.parse().expect("an end"), (*member).to_owned())
        };
        let hears = hears
            .iter()
            .map(|(member, text)| ((*member).to_owned(), text.map(str::to_owned)));
        let asked = Arc::default();
        let mut duty = WaitEnds {
            staying: Until {
                at,
                ends: ends.iter().map(end).collect(),
                hears: hears.collect(),
                asked: Arc::clone(&asked),
            },
            room: Arc::clone(&self.room),
            next: None,
        };
        let Passed::Told(ids) = self.duties.turn(&mut duty) else {
            panic!("the turn did not run")
        };
        let told = ids.into_iter().map(|id| self.room.logged(id).text);
        let asked = asked.lock().expect("the asks").clone();
        (told.collect(), asked, duty.every(at))
    }
}

/// Breaks: look only at the pace, and the member hears of its next piece hours later; tell before the end, or at each
/// pass after it; or tell a member twice whose two waits ended together.
#[test]
fn a_member_hears_of_its_next_piece_once_as_its_wait_ends() {
    let desk = Desk::planned(&[]);
    let member = "local_developer";
    let ends = [(END, member), ("2026-12-17T10:15:30Z", member)];
    let hears = [(member, Some("Your next piece: B"))];
    let (told, asked, sleeps) = desk.wait_ends(BEFORE, &ends, &hears);
    assert_eq!((told.len(), asked.len()), (0, 0));
    assert_eq!(sleeps, Duration::from_secs(15 * 60));

    let (told, asked, _) = desk.wait_ends(AFTER, &ends, &hears);
    assert_eq!(told, ["Your next piece: B"]);
    assert_eq!(asked, [member]);

    let (told, asked, _) = desk.wait_ends("2026-12-17T10:17:00Z", &ends, &hears);
    assert_eq!((told.len(), asked.len()), (0, 0));
}

/// Break: forget a member whose next piece did not read, or keep the others from hearing of theirs.
#[test]
fn a_member_whose_piece_does_not_read_is_looked_at_again() {
    let desk = Desk::planned(&[]);
    let (failing, other) = ("local_developer", "local_manager");
    let ends = [(END, failing), (END, other)];
    desk.wait_ends(BEFORE, &ends, &[]);
    let (told, _, sleeps) = desk.wait_ends(AFTER, &ends, &[(other, Some("Yours: C"))]);
    assert_eq!(told, ["Yours: C"]);
    assert_eq!(sleeps, RETRY);
    let hears = [(failing, Some("Yours: B")), (other, Some("Yours: C"))];
    let (told, ..) = desk.wait_ends("2026-12-17T10:21:00Z", &ends, &hears);
    assert_eq!(told, ["Yours: B"]);
}
