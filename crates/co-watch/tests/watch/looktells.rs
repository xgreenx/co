//! Who hears of the looks that failed, and of those that are open for long.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    Body,
    Found,
    LookEnded,
    LookOpened,
    LookWaits,
    PartSeen,
    SeenOnce,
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
    duty::Passed,
    looktells::LookTells,
};

use crate::{
    duties::Desk,
    leftrows::Line,
};

const TASK: &str = "T-0001";
const LEAD: &str = "local_team-lead";
const MANAGER: &str = "local_manager";
const FREE: Line = ("Menu: the page", "free (developer)", "open");

/// The desk whose row Menu has an open look since 10:00 of the 17th.
fn looked(row: Line) -> Desk {
    let desk = Desk::planned(&[row]);
    desk.clocked("2026-12-17T10:00:00Z");
    desk.says(LookOpened {
        row: "Menu".to_owned(),
        requests: BTreeSet::from([pull(pr!(1)).into()]).into(),
    });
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

    /// The look saw that the row does not work.
    fn fails(&self, saw: &str) {
        self.says(LookEnded {
            row: "Menu".to_owned(),
            found: Found::Fails(saw.to_owned()),
            shown: Vec::new(),
            unsaid: Vec::new(),
        });
    }

    /// What a turn at `now` tells: to whom, whether as a notice, and the words.
    fn hears(&self, now: &str) -> Vec<(String, bool, String)> {
        self.at(now);
        let reading = self.store.reading();
        let turn = self.duties.turn(&mut LookTells {
            staff: Arc::new(KeptStaff::of(Arc::clone(reading))),
            sends: self.duties.sends.clone(),
            store: Arc::clone(reading),
        });
        let Passed::Told(ids) = turn else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.notice, sent.text.clone()))
            .collect()
    }
}

/// Breaks: tell the lead or the manager alone; leave out what was seen or who takes the row; tell it at each pass; or no
/// second failure of the same row.
#[test]
fn a_failed_look_is_told_to_the_lead_and_the_manager_once() {
    let desk = looked(FREE);
    assert_eq!(desk.hears("2026-12-17T10:01:00Z"), []);
    desk.fails("the second dish is missing");
    let told = desk.hears("2026-12-17T10:02:00Z");
    let to: Vec<_> = told
        .iter()
        .map(|(to, notice, _)| (&**to, *notice))
        .collect();
    assert_eq!(to, [(LEAD, false), (MANAGER, true)]);
    for (_, _, text) in &told {
        for part in [
            "**T-0001/Menu**",
            "the second dish is missing",
            "for: free (developer).",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }
    assert_eq!(desk.hears("2026-12-17T10:03:00Z"), []);

    desk.clocked("2026-12-17T11:00:00Z");
    desk.says(LookOpened {
        row: "Menu".to_owned(),
        requests: BTreeSet::from([pull(pr!(2)).into()]).into(),
    });
    desk.fails("it is missing still");
    assert_eq!(desk.hears("2026-12-17T11:01:00Z").len(), 2);
}

/// Break: tell the managers beside the question, and one who leads the task in place of its lead reads the failure twice.
#[test]
fn a_failed_look_of_a_task_without_a_lead_is_told_once() {
    let desk = looked(FREE);
    desk.leaderless();
    desk.fails("the second dish is missing");
    let told = desk.hears("2026-12-17T10:02:00Z");
    let [(to, false, text)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(to, "local_manager-2");
    assert!(text.contains("the second dish is missing"), "{text}");
}

/// Breaks: say that a done row is free or how it is looked at once more, or that nobody has one that somebody took.
#[test]
fn a_failed_look_says_who_takes_the_row() {
    let done = ("Menu: the page", "free (developer)", "done");
    let taken = (
        "Menu: the page",
        "dry-peer (took; was free (developer))",
        "open",
    );
    for (row, says) in [
        (done, "`bin/co look again T-0001 Menu`"),
        (taken, "dry-peer has the row."),
    ] {
        let desk = looked(row);
        desk.fails("the second dish is missing");
        if row == taken {
            desk.says(Taken {
                role: "developer".to_owned(),
                member: "local_peer".to_owned(),
                name: "dry-peer".to_owned(),
                row: "Menu".to_owned(),
                repos: Vec::new(),
                word: None,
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
fn a_failed_look_at_a_row_that_was_given_up_tells_nobody() {
    let desk = looked(("Menu: the page", "free (developer)", "dropped"));
    desk.fails("the second dish is missing");
    assert_eq!(desk.hears("2026-12-17T10:02:00Z"), []);
}

/// Breaks: tell nobody of the part, or the managers beside; leave out what was seen of the others; or tell of a look that
/// saw each.
#[test]
fn a_part_that_nothing_was_said_of_goes_to_the_lead() {
    let done = ("Menu: the page", "free (developer)", "done");
    for (unsaid, tells) in [(vec!["It prints.".to_owned()], 1), (Vec::new(), 0)] {
        let desk = looked(done);
        desk.says(LookEnded {
            row: "Menu".to_owned(),
            found: Found::Works("the page is there".to_owned()),
            shown: vec![PartSeen {
                says: "It opens.".to_owned(),
                saw: "in a second".to_owned(),
            }],
            unsaid,
        });
        let told = desk.hears("2026-12-17T10:02:00Z");
        assert_eq!(told.len(), tells, "{told:?}");
        for (to, notice, text) in told {
            assert_eq!((&*to, notice), (LEAD, false));
            for part in [
                "works, but was not seen whole",
                "\n  - It opens. Seen: in a second\n",
                "Nothing was said of: It prints.",
                "`bin/co look again T-0001 Menu`",
            ] {
                assert!(text.contains(part), "{part}: {text}");
            }
        }
    }
}

/// Breaks: tell of a look before its week is over, at each day after it, or never again; or leave out what it waits for.
#[test]
fn a_look_open_for_a_week_is_told_to_its_lead_each_week() {
    let desk = looked(FREE);
    desk.says(LookWaits {
        row: "Menu".to_owned(),
        on: "a guest".to_owned(),
        seen: Some(SeenOnce::Event("a guest comes".to_owned())),
        shown: Vec::new(),
    });
    for (now, tells) in [
        ("2026-12-24T09:59:00Z", false),
        ("2026-12-24T10:00:00Z", true),
        ("2026-12-25T10:00:00Z", false),
        ("2026-12-31T09:59:00Z", false),
        ("2026-12-31T10:00:00Z", true),
    ] {
        let told = desk.hears(now);
        assert_eq!(told.len(), usize::from(tells), "{now}: {told:?}");
        for (to, notice, text) in told {
            assert_eq!((&*to, notice), (LEAD, true));
            assert!(
                text.contains("- T-0001/Menu, open since 2026-12-17"),
                "{text}"
            );
            assert!(text.contains("waits for: a guest"), "{text}");
        }
    }
}

/// Break: forget that a lead had its list once no look is old, and the next one that comes of age brings a second list.
#[test]
fn a_lead_gets_one_list_a_week() {
    let door = ("Door: it opens", "free (developer)", "open");
    let desk = Desk::planned(&[FREE, door]);
    let opened = |row: &str| LookOpened {
        row: row.to_owned(),
        requests: BTreeSet::from([pull(pr!(1)).into()]).into(),
    };
    desk.clocked("2026-12-17T10:00:00Z");
    desk.says(opened("Menu"));
    desk.clocked("2026-12-18T10:00:00Z");
    desk.says(opened("Door"));
    assert_eq!(desk.hears("2026-12-24T10:00:00Z").len(), 1);
    desk.clocked("2026-12-24T11:00:00Z");
    desk.says(LookEnded {
        row: "Menu".to_owned(),
        found: Found::Works("both dishes show".to_owned()),
        shown: Vec::new(),
        unsaid: Vec::new(),
    });
    for (now, lists) in [
        ("2026-12-24T11:00:00Z", 0),
        ("2026-12-25T10:00:00Z", 0),
        ("2026-12-31T10:00:00Z", 1),
    ] {
        assert_eq!(desk.hears(now).len(), lists, "{now}");
    }
}
