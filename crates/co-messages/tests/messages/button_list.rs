//! The order of a pressed list: one item at a time, a stop at the first that is not done, and how it goes on.

use std::collections::BTreeMap;

use co_core::At;
use co_messages::button::{
    Act,
    Press,
    Ready,
    Shown,
    Stand,
    list::{
        ListStand,
        News,
        NotNow,
        Pick,
        PressedList,
    },
};

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const LINK: &str = "https://github.com/acme/site/actions/runs/7";

/// The moment `minute` of an hour.
fn at(minute: u8) -> At {
    format!("2026-05-04T10:{minute:02}:00+00:00")
        .parse()
        .expect("a time")
}

/// The start of the release for `network`.
fn start(network: &str) -> Act {
    Act::StartWorkflow {
        repo: "acme/site".parse().expect("a repository"),
        workflow: "release.yml".parse().expect("a workflow's file"),
        branch: "main".to_owned(),
        head: HEAD.parse().expect("a sha"),
        inputs: BTreeMap::from([("network".to_owned(), network.to_owned())]),
    }
}

/// What the owner reads of it.
fn shown(network: &str) -> Shown {
    Shown::of(start(network), Vec::new(), None, Vec::new())
}

/// Its button as GitHub shows it.
fn ready(network: &str) -> Stand {
    let shown = Box::new(shown(network));
    let mark = shown.mark().expect("a mark");
    Stand::Ready(Ready { shown, mark })
}

/// The press on `item`, read as the start for `network`.
fn press(item: u32, network: &str) -> Press {
    let mark = shown(network).mark().expect("a mark");
    Press {
        item,
        mark,
        again: false,
    }
}

/// A list of the test network, a side network and the main one, as the items 4, 9 and 2.
fn pressed() -> PressedList {
    let items = [(4, "test"), (9, "side"), (2, "main")];
    let items = items.map(|(item, network)| {
        let mark = shown(network).mark().expect("a mark");
        (Pick { item, mark }, start(network))
    });
    PressedList::of(1, at(0), items)
}

/// What a list says of its items.
trait ItsItems {
    /// The item whose turn it is.
    fn turn_item(&self) -> Option<u32>;

    /// Where `item` stands.
    fn stand_of(&self, item: u32) -> &Stand;
}

impl ItsItems for PressedList {
    fn turn_item(&self) -> Option<u32> {
        self.turn().map(|listed| listed.item)
    }

    fn stand_of(&self, item: u32) -> &Stand {
        &self
            .items
            .iter()
            .find(|listed| listed.item == item)
            .expect("an item of the list")
            .stand
    }
}

fn done() -> News {
    News::Done {
        link: LINK.to_owned(),
    }
}

fn failed() -> News {
    News::Failed {
        why: "the run failed".to_owned(),
        link: Some(LINK.to_owned()),
        next: None,
    }
}

/// A list whose first item was started and came to `news`.
fn first(news: News) -> PressedList {
    let mut list = pressed();
    assert_eq!(list.start(4, ready("test"), at(1)), Ok(Some(start("test"))));
    list.news(4, news, at(2)).expect("it runs");
    list
}

/// Break: go to the next item before the news of the first, and the main network starts beside the test network.
#[test]
fn the_items_run_one_after_the_other_as_pressed() {
    let mut list = pressed();
    for (item, network) in [(4, "test"), (9, "side"), (2, "main")] {
        assert_eq!(list.turn_item(), Some(item));
        assert_eq!(
            list.start(item, ready(network), at(1)),
            Ok(Some(start(network)))
        );
        assert_eq!(
            list.start(item, ready(network), at(1)),
            Err(NotNow::NotItsTurn(item))
        );
        let link = LINK.to_owned();
        list.news(item, News::Runs { link }, at(2))
            .expect("it runs");
        assert_eq!(list.turn_item(), Some(item));
        list.news(item, done(), at(3)).expect("it runs");
    }
    assert_eq!(list.stand, ListStand::Ended { at: at(3) });
}

/// Break: let the list go on after any end, and the main network starts after a failed test network.
#[test]
fn a_list_stops_at_the_first_item_that_is_not_done() {
    let link = || LINK.to_owned();
    for news in [
        failed(),
        News::Unanswered { link: link() },
        News::Waits { link: link() },
    ] {
        let list = first(news);
        assert_eq!(list.stand, ListStand::Stopped { at: at(2), item: 4 });
        assert_eq!(list.turn_item(), None);
        assert_eq!(list.stand_of(9), &Stand::Listed { list: 1 });
    }
}

/// Break: compare no mark at the turn, and an item runs that the owner did not read.
#[test]
fn an_item_that_changed_since_the_press_does_not_run() {
    let gone = Stand::Stopped {
        why: vec!["the branch is gone".to_owned()],
    };
    for now in [ready("main"), gone] {
        let mut list = pressed();
        assert_eq!(list.start(4, now.clone(), at(1)), Ok(None));
        assert_eq!(list.stand, ListStand::Stopped { at: at(1), item: 4 });
        assert_eq!(list.stand_of(4), &now);
    }
}

/// Break: take the press without its mark, and the item runs as nobody read it.
#[test]
fn going_on_runs_the_item_it_stopped_at_as_the_owner_reads_it_now() {
    let mut list = first(failed());
    let go =
        |list: &mut PressedList, press: Press, now: Stand| list.go_on(&press, now, at(3));
    assert_eq!(
        go(&mut list, press(9, "side"), ready("side")),
        Err(NotNow::NotStoppedAt(9))
    );
    assert_eq!(
        go(&mut list, press(4, "test"), ready("main")),
        Err(NotNow::Changed(4))
    );
    assert_eq!(list.stand, ListStand::Stopped { at: at(2), item: 4 });
    assert_eq!(
        go(&mut list, press(4, "main"), ready("main")),
        Ok(start("main"))
    );
    list.news(4, done(), at(4)).expect("it runs");
    assert_eq!(list.turn_item(), Some(9));
}

/// Break: start again whatever the list stopped at, and an act that may have run runs twice.
#[test]
fn an_item_that_may_have_run_is_not_started_again() {
    let link = || LINK.to_owned();
    for news in [
        News::Unanswered { link: link() },
        News::Waits { link: link() },
    ] {
        let mut list = first(news);
        assert_eq!(
            list.go_on(&press(4, "test"), ready("test"), at(3)),
            Err(NotNow::Started(4))
        );
        list.skip(4, at(3)).expect("it stopped there");
        assert_eq!(list.turn_item(), Some(9));
    }
}

/// Break: wait for the owner after the approval too, and the list stands still though its run succeeded.
#[test]
fn a_list_goes_on_once_the_approval_it_waited_for_is_given() {
    let waits = || News::Waits {
        link: LINK.to_owned(),
    };
    let mut list = first(waits());
    list.news(4, waits(), at(3)).expect("it runs");
    assert_eq!(list.stand, ListStand::Stopped { at: at(2), item: 4 });
    list.news(
        4,
        News::Runs {
            link: LINK.to_owned(),
        },
        at(4),
    )
    .expect("it runs");
    assert_eq!(list.turn_item(), Some(4));
    let mut list = first(waits());
    list.news(4, done(), at(4)).expect("it runs");
    assert_eq!(list.turn_item(), Some(9));
}

/// Break: take no news of an unanswered item, and the list stands still at an act that was done after all.
#[test]
fn an_unanswered_item_takes_the_answer_that_comes_late() {
    let unanswered = || News::Unanswered {
        link: LINK.to_owned(),
    };
    let mut list = first(unanswered());
    list.news(4, done(), at(3)).expect("it was done");
    assert_eq!(list.turn_item(), Some(9));
    let mut list = first(unanswered());
    list.news(4, failed(), at(3)).expect("it was not done");
    assert_eq!(list.turn_item(), None);
    let again = list.go_on(&press(4, "test"), ready("test"), at(4));
    assert_eq!(again, Ok(start("test")));
}

/// Break: stop at whatever is not ready, and the list waits for the owner at an item that somebody has done.
#[test]
fn an_item_done_before_its_turn_lets_the_list_go_on() {
    let mut list = pressed();
    let now = Stand::Done {
        at: at(1),
        link: LINK.to_owned(),
    };
    assert_eq!(list.start(4, now.clone(), at(2)), Ok(None));
    assert_eq!(list.stand_of(4), &now);
    assert_eq!(list.turn_item(), Some(9));
}

/// Break: let the news of a skipped item move the list, and two items run at once.
#[test]
fn a_skipped_item_no_longer_moves_the_list() {
    let mut list = first(News::Waits {
        link: LINK.to_owned(),
    });
    assert_eq!(list.skip(9, at(3)), Err(NotNow::NotStoppedAt(9)));
    list.skip(4, at(3)).expect("it stopped there");
    list.start(9, ready("side"), at(4)).expect("its turn");
    list.news(4, done(), at(5)).expect("it runs");
    assert_eq!(list.stand, ListStand::Runs { item: 9 });
    assert!(matches!(list.stand_of(4), Stand::Done { .. }));
}

/// Break: go to the next item at the end of the one that ran, and an ended list starts another.
#[test]
fn an_ended_list_starts_nothing_more() {
    let mut list = pressed();
    list.start(4, ready("test"), at(1)).expect("its turn");
    assert!(list.holds(9));
    list.end(at(2)).expect("it runs");
    list.news(4, done(), at(3)).expect("it runs");
    assert_eq!(list.stand, ListStand::Ended { at: at(2) });
    assert!(matches!(list.stand_of(4), Stand::Done { .. }));
    assert_eq!(
        list.start(9, ready("side"), at(4)),
        Err(NotNow::NotItsTurn(9))
    );
    assert_eq!(list.end(at(4)), Err(NotNow::Ended));
    assert!(!list.holds(9));
}
