//! `page.follow`: what ends its wait, and how many wait at once.

use std::{
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    daemon::Serves as _,
};
use co_messages::messages::{
    mailroom::{
        History,
        Mailroom,
    },
    room::{
        Part,
        Room,
    },
};
use co_page::follow::{
    Follow,
    FollowRoute,
    Followed,
    Follows,
    Marks,
};
use tempfile::TempDir;

/// The parts that change outside the mailroom.
const PARTS: [Part; 10] = [
    Part::Store,
    Part::Staff,
    Part::Prs,
    Part::Buttons,
    Part::Conflicts,
    Part::Unnamed,
    Part::Quiet,
    Part::Disk,
    Part::Deploys,
    Part::Runs,
];

/// The route over a room.
struct Page {
    _home: TempDir,
    room: Arc<Room>,
    follows: Follows,
}

impl Page {
    fn open() -> Page {
        let home = tempfile::tempdir().expect("a folder");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started: At = "2026-12-18T09:00:00+00:00".parse().expect("a moment");
        let mailroom = Mailroom::start(&home.path().join("messages"), &history, started)
            .expect("a start");
        let room = Arc::new(Room::of(mailroom));
        Page {
            follows: Follows::of(Arc::clone(&room), started),
            room,
            _home: home,
        }
    }

    fn ask(&self, known: Option<Marks>, poll: Duration) -> Result<Followed, String> {
        self.follows
            .serve(Follow { known, poll })
            .map_err(|refusal| refusal.to_string())
    }

    /// The marks answered to a caller that holds `known`.
    fn marks(&self, known: Option<Marks>) -> Marks {
        match self.ask(known, FollowRoute::POLL) {
            Ok(Followed::Marks(marks)) => marks,
            other => panic!("no marks: {other:?}"),
        }
    }
}

/// `marks` with `part` moved once.
fn moved(marks: Marks, part: Part) -> Marks {
    let mut moved = marks;
    match part {
        Part::Store => moved.store += 1,
        Part::Staff => moved.staff += 1,
        Part::Prs => moved.prs += 1,
        Part::Buttons | Part::Conflicts | Part::Answers => moved.waits += 1,
        Part::Unnamed => moved.unnamed += 1,
        Part::Quiet => moved.quiet += 1,
        Part::Disk => moved.disk += 1,
        Part::Deploys => moved.deploys += 1,
        Part::Runs => moved.runs += 1,
        // The table alone shows a look at GitHub, a served merge, a seat and who waits for a place, by `page.stream`, and the page
        // nothing of a chat.
        Part::Looks
        | Part::Movers
        | Part::Served
        | Part::Line
        | Part::Seats
        | Part::Chat => {}
    }
    moved
}

#[test]
fn a_change_of_any_part_ends_the_wait_with_its_mark_moved_alone() {
    let page = Page::open();
    let mut held = page.marks(None);
    for part in PARTS {
        let marks = thread::scope(|scope| {
            let waiting = scope.spawn(|| page.marks(Some(held)));
            page.room.moved(part);
            waiting.join().expect("an answer")
        });
        assert_eq!(marks, moved(held, part), "{part:?}");
        held = marks;
    }
}

#[test]
fn a_poll_without_a_change_ends_unchanged() {
    let page = Page::open();
    let held = page.marks(None);
    assert_eq!(
        page.ask(Some(held), Duration::ZERO),
        Ok(Followed::Unchanged)
    );
}

/// Marks of a daemon that ran before are not this one's, even where every count agrees.
#[test]
fn the_marks_of_an_earlier_daemon_are_answered_at_once() {
    let page = Page::open();
    let here = page.marks(None);
    let earlier: At = "2026-12-17T09:00:00+00:00".parse().expect("a moment");
    assert_eq!(
        page.marks(Some(Marks {
            started: earlier,
            ..here
        })),
        here
    );
}

#[test]
fn an_ask_is_refused_once_the_changes_are_heard_no_more_a_waiting_one_too() {
    let page = Page::open();
    let held = page.marks(None);
    let waited = thread::scope(|scope| {
        let waiting = scope.spawn(|| page.ask(Some(held), FollowRoute::POLL));
        page.room.deafen();
        waiting.join().expect("an answer")
    });
    assert!(waited.is_err(), "{waited:?}");
    assert!(page.ask(None, Duration::ZERO).is_err(), "a first ask too");
}

/// While nothing moves, the refusal is the one answer that comes, and it says that every place is taken.
#[test]
fn an_ask_past_the_last_place_is_refused_until_one_ends() {
    let page = Page::open();
    let held = page.marks(None);
    let (answers, answered) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..=FollowRoute::WAITS {
            let answers = answers.clone();
            let page = &page;
            scope.spawn(move || {
                answers
                    .send(page.ask(Some(held), FollowRoute::POLL))
                    .expect("a listener")
            });
        }
        let first = answered.recv().expect("an answer");
        assert!(first.is_err(), "{first:?}");
        page.room.moved(Part::Store);
        for _ in 0..FollowRoute::WAITS {
            let marks = answered.recv().expect("an answer");
            assert_eq!(marks, Ok(Followed::Marks(moved(held, Part::Store))));
        }
    });
    assert!(
        page.ask(Some(held), Duration::ZERO).is_ok(),
        "the places are free again"
    );
}
