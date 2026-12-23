//! `page.follow`: what ends its wait, and whom it answers.

use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use co_core::{At, Event};
use co_messages::answer::{Answer as _, Asking};
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::room::{Part, Room};
use co_page::follow::{Follow, FollowRoute, Followed, Follows, Marks};
use co_store::store::{CURRENT, Store};
use tempfile::TempDir;

use crate::day::{assigned, at, created};

/// The parts that change outside the mailroom.
const PARTS: [Part; 4] = [Part::Store, Part::Staff, Part::Prs, Part::Unnamed];

/// A company of a manager and a developer, and the route over its room.
struct Page {
    _home: TempDir,
    room: Arc<Room>,
    follows: Follows,
}

impl Page {
    fn open() -> Page {
        let home = tempfile::tempdir().expect("a folder");
        let task = home.path().join("tasks/T-0001");
        fs::create_dir_all(&task).expect("a task");
        let staff = [
            created(),
            assigned("manager", "local_manager", "manager"),
            assigned("developer", "local_dev", "dev-1"),
        ];
        let lines = staff.map(|body| {
            let event = Event {
                at: at(0),
                session: "local_manager".into(),
                body,
            };
            event.to_json().expect("a line") + "\n"
        });
        fs::write(task.join(CURRENT), lines.concat()).expect("the task's log");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let mailroom = Mailroom::start(&home.path().join("messages"), &history, at(0)).expect("a start");
        let room = Arc::new(Room::of(mailroom));
        let staff = Arc::new(KeptStaff::of(Arc::new(Store::folder(home.path().join("tasks")))));
        Page {
            follows: Follows::of(staff, Arc::clone(&room), at(0)),
            room,
            _home: home,
        }
    }

    fn asked_by(&self, session: &str, known: Option<Marks>, poll: Duration) -> Result<Followed, String> {
        let asking = Asking {
            name: "somebody".parse().expect("a name"),
            member: session.parse().expect("a session"),
            session: session.parse().expect("a session"),
        };
        self.follows
            .answer(&asking, Follow { known, poll })
            .map_err(|refusal| refusal.to_string())
    }

    /// The marks the manager gets while it holds `known`.
    fn marks(&self, known: Option<Marks>) -> Marks {
        match self.asked_by("local_manager", known, FollowRoute::POLL) {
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
        Part::Unnamed => moved.unnamed += 1,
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
        page.asked_by("local_manager", Some(held), Duration::ZERO),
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
fn a_member_who_is_no_manager_gets_no_marks() {
    let page = Page::open();
    let refused = page.asked_by("local_dev", None, Duration::ZERO);
    assert_eq!(refused, Err("the page's marks are a manager's to follow".to_owned()));
}

/// Nothing announces that an ask began to wait, so asks that do not wait look until every place is taken. A look holds a
/// place itself for a moment, so an ask it kept out asks again.
#[test]
fn an_ask_past_the_last_place_is_refused_until_one_ends() {
    let page = Page::open();
    let held = page.marks(None);
    let look = || page.asked_by("local_manager", Some(held), Duration::ZERO);
    thread::scope(|scope| {
        let waits: Vec<_> = (0..FollowRoute::WAITS)
            .map(|_| {
                scope.spawn(|| {
                    loop {
                        if let Ok(answered) = page.asked_by("local_manager", Some(held), FollowRoute::POLL) {
                            break answered;
                        }
                    }
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(10);
        while look().is_ok() {
            assert!(Instant::now() < until, "a further ask was let in");
            thread::yield_now();
        }
        page.room.moved(Part::Store);
        for wait in waits {
            let answered = wait.join().expect("an answer");
            assert_eq!(answered, Followed::Marks(moved(held, Part::Store)));
        }
    });
    assert!(look().is_ok(), "the places are free again");
}
