//! The gripes duty: what the manager hears of them, and how often.

use std::sync::Arc;

use co_core::{
    Approvals,
    Build,
    Config,
};
use co_ledger::{
    Gripes,
    Signature,
    gripes::{
        End,
        Minutes,
        Named,
        Naming,
        Which,
    },
};
use co_messages::messages::record::Wake;
use co_watch::{
    duty::Passed,
    gripes::TopGripes,
};

use crate::duties::Desk;

const DAY: &str = "2026-12-22T09:00:00+00:00";

impl Desk {
    fn approvals(&self) -> Approvals {
        Config::load(&Build::compiled()).unwrap().approvals
    }

    /// A gripe that cost `minutes`, named in the subtask `row`.
    fn gripe(&self, text: &str, minutes: u32, row: Option<&str>) {
        let naming = Naming {
            at: DAY.parse().unwrap(),
            by: "bo".to_owned(),
            row: row.map(|row| row.parse().unwrap()),
            text: text.to_owned(),
            minutes: Some(Minutes(minutes)),
            counts: None,
        };
        self.store
            .write(|write| {
                let gripes = Gripes::of(write).unwrap();
                let named = gripes.name(
                    Which::New,
                    naming.clone(),
                    &self.approvals(),
                    |_| unreachable!(),
                );
                let Named::Recorded { line, .. } = named.unwrap() else {
                    panic!("a new gripe is recorded")
                };
                write.add_rows(&[line], "gripe")
            })
            .unwrap();
    }

    /// What a turn at `now` told the manager of the gripes.
    fn griped(&self, now: &str) -> Option<String> {
        self.at(now);
        let duty = &mut TopGripes {
            store: Arc::clone(self.store.reading()),
            build: Build::compiled(),
        };
        let Passed::Told(ids) = self.duties.turn(duty) else {
            panic!("the turn did not run")
        };
        let sent = self.room.logged(*ids.first()?);
        assert_eq!(
            (sent.to, sent.notice, sent.wake),
            (vec!["local_manager".into()], true, Some(Wake::Ride))
        );
        Some(sent.text)
    }
}

/// Break: tell at each pass, tell the ended ones, put the oldest first, or show one of a task that `notes.toml` closes.
#[test]
fn the_manager_hears_the_five_dearest_open_gripes_once_a_day() {
    let desk = Desk::new();
    desk.hire("local_manager", "boss", "manager");
    assert_eq!(desk.griped(DAY), None, "nobody named one");
    for (text, minutes) in [
        ("tea", 1),
        ("flour", 2),
        ("mixer", 3),
        ("oven", 4),
        ("door", 5),
        ("sink", 6),
        ("roof", 7),
    ] {
        desk.gripe(text, minutes, None);
    }
    desk.gripe("the safe", 9, Some("T-0008/Safe"));
    desk.store
        .write(|write| {
            let no = End::No {
                reason: "dry enough".to_owned(),
            };
            let by = Signature {
                by: "boss",
                at: DAY.parse().unwrap(),
            };
            let ended = Gripes::of(write).unwrap().end(
                "G-0007".parse().unwrap(),
                no,
                by,
                &desk.approvals(),
            );
            write.add_rows(&[ended.unwrap().1], "gripe ended")
        })
        .unwrap();
    assert_eq!(
        desk.griped("2026-12-22T18:00:00Z"),
        None,
        "a second pass of one day"
    );
    let told = desk.griped("2026-12-23T00:00:00Z").expect("the next day");
    let ids: Vec<&str> = told
        .lines()
        .filter_map(|line| line.split_once(": ").filter(|(id, _)| id.starts_with("G-")))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(ids, ["G-0006", "G-0005", "G-0004", "G-0003", "G-0002"]);
    assert!(told.contains("7 open"), "{told}");
    assert!(
        told.ends_with("1 more of tasks that stay with their members"),
        "{told}"
    );
    assert!(!told.contains("the safe"), "{told}");
}
