//! Who hears that a done row does not work.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    Body,
    Found,
    LookEnded,
    LookOpened,
    LookTaken,
    TakeSaid,
    Taken,
};
use co_fixtures::{
    pr,
    tasks::{
        pull,
        session,
    },
};
use co_messages::members::KeptStaff;
use co_watch::{
    duty::{
        Duty as _,
        Passed,
    },
    looktells::{
        LookTells,
        LookTold,
    },
};

use crate::{
    duties::Desk,
    leftrows::Line,
};

const TASK: &str = "T-0001";
const LEAD: &str = "local_team-lead";
const MANAGER: &str = "local_manager";
const FREE: Line = ("Menu: the page", "free (developer)", "open");

/// The desk with the row Menu, at 10:00 of the 17th.
fn planned(row: Line) -> Desk {
    let desk = Desk::planned(&[row]);
    desk.clocked("2026-12-17T10:00:00Z");
    desk
}

impl Desk {
    /// The desk and its log at `now`.
    fn clocked(&self, now: &str) {
        self.tasks.clock().set(now.parse().expect("a time"));
        self.at(now);
    }

    fn says(&self, body: impl Into<Body>) {
        let written =
            self.tasks
                .append(TASK, &session("local_developer"), body.into(), None);
        written.expect("the line");
    }

    /// A member says that the row does not work.
    fn fails(&self, saw: &str) {
        self.says(LookOpened {
            row: "Menu".to_owned(),
            requests: BTreeSet::from([pull(pr!(1)).into()]).into(),
        });
        self.says(LookTaken {
            row: "Menu".to_owned(),
            name: "dry-peer".to_owned(),
        });
        self.says(LookEnded {
            row: "Menu".to_owned(),
            found: Found::Fails(saw.to_owned()),
            shown: Vec::new(),
            unsaid: Vec::new(),
        });
    }

    fn look_tells(&self) -> LookTells {
        let reading = self.store.reading();
        LookTells {
            staff: Arc::new(KeptStaff::of(Arc::clone(reading))),
            sends: self.duties.sends.clone(),
            store: Arc::clone(reading),
        }
    }

    /// What a turn at `now` tells: to whom, whether it wakes them, and the words.
    fn hears(&self, now: &str) -> Vec<(String, bool, String)> {
        self.at(now);
        let turn = self.duties.turn(&mut self.look_tells());
        let Passed::Told(ids) = turn else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.prompts(), sent.text.clone()))
            .collect()
    }
}

/// Breaks: tell the lead or the manager alone; wake the manager, who has nothing to do; leave out what was seen or who takes the row; tell it at each pass; or no
/// second failure of the same row.
#[test]
fn a_row_that_does_not_work_is_told_to_the_lead_and_the_manager_once() {
    let desk = planned(FREE);
    assert_eq!(desk.hears("2026-12-17T10:01:00Z"), []);
    desk.fails("the second dish is missing");
    let told = desk.hears("2026-12-17T10:02:00Z");
    let to: Vec<_> = told.iter().map(|(to, wakes, _)| (&**to, *wakes)).collect();
    assert_eq!(to, [(LEAD, true), (MANAGER, false)]);
    for (_, _, text) in &told {
        for part in [
            "**T-0001/Menu** does not work, as dry-peer saw",
            "the second dish is missing",
            "for: free (developer).",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }
    assert_eq!(desk.hears("2026-12-17T10:03:00Z"), []);

    desk.clocked("2026-12-17T11:00:00Z");
    desk.fails("it is missing still");
    assert_eq!(desk.hears("2026-12-17T11:01:00Z").len(), 2);
}

/// Break: tell the managers beside the question, and one who leads the task in place of its lead reads the failure twice.
#[test]
fn a_failed_row_of_a_task_without_a_lead_is_told_once() {
    let desk = planned(FREE);
    desk.leaderless();
    desk.fails("the second dish is missing");
    let told = desk.hears("2026-12-17T10:02:00Z");
    let [(to, true, text)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(to, "local_manager-2");
    assert!(text.contains("the second dish is missing"), "{text}");
}

/// Breaks: say that a done row is free, or that nobody has one that somebody took.
#[test]
fn the_word_on_a_failed_row_says_who_takes_it() {
    let done = ("Menu: the page", "free (developer)", "done");
    let taken = (
        "Menu: the page",
        "dry-peer (took; was free (developer))",
        "open",
    );
    for (row, says) in [
        (done, "The row stands as done."),
        (taken, "dry-peer has the row."),
    ] {
        let desk = planned(row);
        desk.fails("the second dish is missing");
        if row == taken {
            desk.says(Taken {
                role: "developer".to_owned(),
                member: "local_peer".to_owned(),
                name: "dry-peer".to_owned(),
                row: "Menu".to_owned(),
                repos: Vec::new(),
                word: None,
                goes_on: false,
                leaves: None,
                said: TakeSaid::default(),
            });
        }
        let told = desk.hears("2026-12-17T10:02:00Z");
        assert_eq!(told.len(), 2, "{says}");
        assert!(told[0].2.contains(says), "{told:?}");
    }
}

/// Breaks: ask a lead how a row goes on that was given up since.
#[test]
fn nobody_hears_of_a_failed_row_that_was_given_up() {
    let desk = planned(("Menu: the page", "free (developer)", "dropped"));
    desk.fails("the second dish is missing");
    assert_eq!(desk.hears("2026-12-17T10:02:00Z"), []);
}

/// Logs of an earlier version hold looks that are open for weeks, and some that saw no part of a row. Break: tell of either.
#[test]
fn nobody_hears_of_a_look_that_is_open_or_saw_the_row_work() {
    let desk = planned(("Menu: the page", "free (developer)", "done"));
    desk.says(LookOpened {
        row: "Menu".to_owned(),
        requests: BTreeSet::from([pull(pr!(1)).into()]).into(),
    });
    assert_eq!(desk.hears("2026-12-31T10:00:00Z"), []);
    desk.says(LookEnded {
        row: "Menu".to_owned(),
        found: Found::Works("the page is there".to_owned()),
        shown: Vec::new(),
        unsaid: vec!["It prints.".to_owned()],
    });
    assert_eq!(desk.hears("2026-12-31T10:01:00Z"), []);
}

/// Break: tell each failure anew that the version before told already, whose record also names who got a list of old looks.
#[test]
fn what_an_earlier_version_told_is_not_told_again() {
    let desk = planned(FREE);
    desk.fails("the second dish is missing");
    let line = r#"{"failed":{"T-0001/Menu":"2026-12-17T10:00:00+00:00"},"listed":{"dry-lead":"2026-12-17T10:00:00Z"}}"#;
    let mut told: LookTold = serde_json::from_str(line).expect("a record");
    let now = "2026-12-17T10:02:00Z".parse().expect("a time");
    let tells = desk.look_tells().pass(&mut told, now).expect("a pass");
    assert!(tells.is_empty(), "{tells:?}");
}
