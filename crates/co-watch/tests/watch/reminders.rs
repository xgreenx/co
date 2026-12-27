//! The due reminders: which pass tells of one, and what the notice says.

use std::{
    sync::Arc,
    time::Duration,
};

use co_ledger::{
    Reminders,
    reminders::{
        Line,
        Look,
    },
};
use co_watch::{
    duty::{
        Duty,
        Passed,
    },
    reminders::DueReminders,
};
use jiff::Timestamp;

use crate::duties::Desk;

const FIRST: &str = "2026-12-22T09:00:00Z";
const NEXT: &str = "2026-12-23T00:00:00Z";
const SET: &str = "2026-12-01T10:00:00Z";
/// The notice's first line.
const ENDS: &str = "Reminders due. End each with `co remind done <id>` or `co remind move <id> <day>`:\n";

impl Desk {
    /// Writes one line of the reminders log, as `co remind` does.
    fn remind(&self, line: impl Fn(&Reminders, Timestamp) -> Line) {
        self.store
            .write(|write| {
                let open = Reminders::of(write).unwrap();
                write.add_rows(&[line(&open, SET.parse().unwrap())], "reminder")
            })
            .unwrap();
    }

    fn reminder(&self, due: &str, text: &str, link: &str) {
        self.remind(|open, now| {
            open.add(due.parse().unwrap(), text, Some(link), now.into())
                .unwrap()
                .1
        });
    }

    /// What a turn at `now` told the manager, without the notice's first line.
    fn reminded(&self, now: &str) -> Option<String> {
        self.at(now);
        let duty = &mut DueReminders {
            store: Arc::clone(self.store.reading()),
        };
        let Passed::Told(ids) = self.duties.turn(duty) else {
            panic!("the turn did not run")
        };
        assert!(ids.len() <= 1, "one list a pass");
        let sent = self.room.logged(*ids.first()?);
        assert!(sent.notice, "a reminder asks no answer");
        assert_eq!(sent.to, ["local_manager"]);
        Some(
            sent.text
                .strip_prefix(ENDS)
                .expect("the first line")
                .to_owned(),
        )
    }
}

fn desk() -> Desk {
    let desk = Desk::new();
    desk.hire("local_manager", "boss", "manager");
    desk
}

/// Break: tell the first pass's own day alone, and the overdue ones are never told; tell every open one that is due,
/// and each comes again every day.
#[test]
fn the_first_pass_lists_the_overdue_ones_and_each_later_one_its_own_day() {
    let desk = desk();
    desk.reminder("2026-12-23", "count the repeats", "");
    desk.reminder(
        "2026-12-11",
        "is the parser public",
        "https://github.com/acme-labs/Engine/issues/7",
    );
    desk.reminder("2026-12-22", "rotate the key", "");
    let overdue = "- R-0002, due 2026-12-11, set by you on 2026-12-01: is the parser public \
                   (https://github.com/acme-labs/Engine/issues/7)\n\
                   - R-0003, due 2026-12-22, set by you on 2026-12-01: rotate the key";
    assert_eq!(desk.reminded(FIRST).as_deref(), Some(overdue));
    assert_eq!(desk.reminded("2026-12-22T09:05:00Z"), None);
    let today = "- R-0001, due 2026-12-23, set by you on 2026-12-01: count the repeats";
    assert_eq!(desk.reminded(NEXT).as_deref(), Some(today));
    assert_eq!(desk.reminded("2026-12-24T00:00:00Z"), None);
}

/// Break: skip the days a daemon was down, and a reminder of such a day is never told.
#[test]
fn a_late_pass_tells_the_days_it_missed() {
    let desk = desk();
    desk.reminder("2026-12-24", "ask again", "");
    assert_eq!(desk.reminded(FIRST), None);
    let missed = "- R-0001, due 2026-12-24, set by you on 2026-12-01: ask again";
    assert_eq!(
        desk.reminded("2026-12-28T08:00:00Z").as_deref(),
        Some(missed)
    );
}

/// Break: keep the ids told, not the day, and a postponed reminder is silent on its new day.
#[test]
fn a_postponed_reminder_comes_again_on_its_new_day_and_a_done_one_never() {
    let desk = desk();
    desk.reminder("2026-12-20", "ask again", "");
    desk.reminder("2026-12-23", "settled", "");
    assert!(desk.reminded(FIRST).is_some());
    let id = |number: &str| number.parse().unwrap();
    let day = "2026-12-23".parse().unwrap();
    desk.remind(|open, now| open.postpone(id("R-0001"), day, now.into()).unwrap().1);
    desk.remind(|open, now| open.close(id("R-0002"), None, now.into()).unwrap().1);
    let moved =
        "- R-0001, due 2026-12-23, set by you on 2026-12-01, postponed 1: ask again";
    assert_eq!(desk.reminded(NEXT).as_deref(), Some(moved));
}

#[test]
fn the_next_pass_is_as_the_next_day_starts() {
    let duty = DueReminders {
        store: Arc::clone(desk().store.reading()),
    };
    let minute = "2026-12-22T23:59:00Z".parse().unwrap();
    assert_eq!(duty.every(minute), Duration::from_secs(60));
}

/// Breaks: tell the manager of a member's later look; tell it before its day; tell it once and not each day until it ends;
/// tell it again as the daemon starts again; or keep asking a member who is gone or was put to rest.
#[test]
fn a_later_look_asks_its_member_each_day_from_its_day_on() {
    let desk = desk();
    desk.hire("local_ada", "ada", "developer");
    desk.hire("local_bob", "bob", "developer");
    let look = Look {
        row: "T-0001/Oven".parse().unwrap(),
        by: "ada".to_owned(),
        role: "developer".to_owned(),
    };
    let due = "2026-12-23".parse().unwrap();
    desk.remind(|open, now| {
        open.add_look(due, "loaves a day, 40 before", look.clone(), now.into())
            .unwrap()
            .1
    });
    let asked = |now: &str| {
        desk.at(now);
        let duty = &mut DueReminders {
            store: Arc::clone(desk.store.reading()),
        };
        let Passed::Told(ids) = desk.duties.turn(duty) else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text))
            .collect::<Vec<_>>()
    };

    assert_eq!(asked(FIRST), []);
    let first = asked(NEXT);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].0, "local_ada");
    assert!(
        first[0].1.starts_with(
            "The later look at T-0001/Oven is due, R-0001: loaves a day, 40 before\n"
        ),
        "{first:?}"
    );
    assert_eq!(asked("2026-12-23T09:00:00Z"), []);
    assert_eq!(asked("2026-12-24T00:00:00Z").len(), 1);
    desk.fire("ada");
    assert_eq!(asked("2026-12-24T00:00:00Z").len(), 1);
    desk.rests("ada");
    assert_eq!(asked("2026-12-24T12:00:00Z"), []);
    assert_eq!(asked("2026-12-25T00:00:00Z"), [], "put to rest");
    desk.fire("ada");
    assert_eq!(asked("2026-12-26T00:00:00Z")[0].0, "local_bob");
}
