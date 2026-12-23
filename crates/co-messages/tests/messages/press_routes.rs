//! A press as the daemon takes it: whose pass starts something, and what a browser that is taken out leaves behind.

use std::time::{Duration, Instant};

use co_core::daemon::Serves as _;
use co_messages::answer::Answer as _;
use co_messages::button::list::ListStand;
use co_messages::button::{Sent, Stand};
use co_messages::door::Pass;
use co_messages::messages::mailroom::Mailroom;
use co_messages::msg::press::routes::{Became, FromBrowser, Presses};

use crate::door::{BOSS, Desk, asking, label};
use crate::press_list::{Page, done, pages, runs};

/// How long a list has to end.
const PATIENCE: Duration = Duration::from_secs(10);

/// The owner's list, and the door before it.
struct Office {
    page: Page,
    desk: Desk,
}

impl Office {
    fn new() -> Office {
        Office {
            page: Page::new(),
            desk: Desk::new(),
        }
    }

    fn presses(&self) -> Presses {
        Presses {
            door: self.desk.door.clone(),
            pressing: self.page.pressing.clone(),
        }
    }

    /// What the daemon answers a browser that holds `pass` and sends `sent`.
    fn takes(&self, pass: &Pass, sent: Sent) -> Option<Became> {
        let ask = FromBrowser {
            pass: pass.clone(),
            sent,
        };
        self.presses().serve(ask).expect("an answer")
    }

    /// The browser that presses with `pass` presses the items 1 and 2 together.
    fn presses_two(&self, pass: &Pass) {
        let became = self.takes(pass, Sent::PressList(self.page.press(&[1, 2])));
        assert!(
            matches!(&became, Some(Became::List(list)) if list.items.len() == 2),
            "{became:?}"
        );
        assert_eq!(self.page.world.await_started(1), pages(&[1]));
    }

    fn has_ended(&self) -> bool {
        matches!(self.page.list().stand, ListStand::Ended { .. })
    }
}

/// Break: take the pass that the browser looks with, and whoever reads its cookie presses for the owner.
#[test]
fn only_the_pass_for_presses_starts_an_act() {
    let office = Office::new();
    let (look, press, knock) = office.desk.inside("Safari");
    let made_up = "a".repeat(64).try_into().expect("a pass");
    for pass in [look, knock, made_up] {
        assert_eq!(office.takes(&pass, Sent::Press(office.page.alone(1))), None);
        let list = Sent::PressList(office.page.press(&[1, 2]));
        assert_eq!(office.takes(&pass, list), None);
    }
    assert!(matches!(office.page.stand(1), Stand::Ready(_)));
    assert_eq!(office.page.started(), pages(&[]));

    let became = office.takes(&press, Sent::Press(office.page.alone(1)));
    assert!(matches!(became, Some(Became::One(Stand::Pressed { .. }))), "{became:?}");
    assert_eq!(office.page.world.await_started(1), pages(&[1]));
}

/// Break: tell browsers apart by their names alone, and one let in later under the same name keeps the list going.
#[test]
fn a_browser_that_is_taken_out_starts_no_more_of_its_list() {
    let office = Office::new();
    let (_, press, _) = office.desk.inside("Safari");
    office.page.starts(1, runs(false));
    office.presses_two(&press);
    let other = office.desk.inside("Firefox");
    office
        .presses()
        .answer(&asking(BOSS), label("Firefox"))
        .expect("it is out");
    assert!(!office.has_ended(), "another browser pressed it: {other:?}");

    office
        .presses()
        .answer(&asking(BOSS), label("Safari"))
        .expect("it is out");
    assert!(office.has_ended());
    office.desk.inside("Safari");
    office.page.reads(1, done());
    office.presses().tend();
    assert_eq!(office.page.started(), pages(&[1]));
}

/// Breaks, each in turn: go on at once after a restart, and a list outlives its browser where the daemon stopped between
/// the two; or skip an act whose start still runs, and the news of its end is lost.
#[test]
fn a_daemon_that_starts_runs_the_list_of_a_browser_that_is_still_in() {
    for out in [false, true] {
        let office = Office::new();
        let (_, press, _) = office.desk.inside("Safari");
        office.page.starts(1, runs(false));
        office.presses_two(&press);
        if out {
            let door = &office.desk.door;
            door.put_out(&asking(BOSS), &label("Safari")).expect("it is out");
        }
        office.page.reads(1, done());
        office.presses().tend();
        let deadline = Instant::now() + PATIENCE;
        let ends = |mailroom: &Mailroom| mailroom.lists().all(|kept| kept.list.is_ended()).then_some(());
        office.page.pressing.room.wait(deadline, ends).expect("the list ends");
        let started: &[u32] = if out { &[1] } else { &[1, 2] };
        assert_eq!(office.page.started(), pages(started), "out: {out}");
    }
}

/// Break: answer the daemon's refusal in place of the reason, and the owner reads that nothing answered.
#[test]
fn a_press_that_is_not_taken_says_why() {
    let office = Office::new();
    let (_, press, _) = office.desk.inside("Safari");
    let mut old = office.page.alone(1);
    old.mark = office.page.alone(2).mark;
    let became = office.takes(&press, Sent::Press(old)).expect("the pass is good");
    let wire = serde_json::to_string(&became).expect("its JSON");
    assert_eq!(wire, r#"{"refused":"item 1 has changed since it was read"}"#);
    assert_eq!(serde_json::from_str::<Became>(&wire).expect("it reads"), became);
    assert_eq!(office.page.started(), pages(&[]));
}
