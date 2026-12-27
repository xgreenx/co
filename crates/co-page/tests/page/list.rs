//! `page.waits`: what it says of buttons that were pressed at once.

use co_messages::{
    button::{
        Grade,
        Mark,
        Stand,
        list::{
            ListItem,
            ListStand,
            PressedList,
        },
    },
    door::Browser,
    messages::{
        lists::{
            KeptList,
            ListLine,
        },
        record::{
            Awaited,
            Record,
        },
    },
};
use co_page::waits::{
    OnOwner,
    button::WaitingStand,
};

use crate::{
    button::{
        Told,
        button,
        ready,
    },
    day::{
        Page,
        at,
    },
};

const PAGE: &str = "https://github.com/acme/shop/pull/8";

/// A list of the items 1 to 3 that stopped at 2: the first is done, the last waits.
fn stopped(why: &str) -> Vec<Record> {
    let act = button().button.expect("a button");
    let mark = Mark::of(&act).expect("a mark");
    let stands = [
        Stand::Done {
            at: at(5),
            link: PAGE.to_owned(),
        },
        Stand::Stopped {
            why: vec![why.to_owned()],
        },
        Stand::Listed { list: 4 },
    ];
    let items = (1..).zip(stands).map(|(item, stand)| ListItem {
        item,
        words: "Approve".to_owned(),
        mark: mark.clone(),
        stand,
    });
    let list = PressedList {
        list: 4,
        at: at(4),
        stand: ListStand::Stopped { at: at(6), item: 2 },
        items: items.collect(),
    };
    let kept = KeptList {
        list,
        browser: Browser {
            name: "the laptop".parse().expect("a name"),
            since: at(0),
        },
        grade: Grade::Full,
        went_on: None,
        by: vec!["local_manager".to_owned()],
        acts: vec![act; 3],
    };
    let line = Record::PressedList(ListLine {
        n: 4,
        at: at(6),
        kept: Some(kept),
    });
    let on_list = |n| Record::from(Awaited { n, ..button() });
    vec![on_list(2), on_list(3), line]
}

/// Where the list and its items stand, with what GitHub tells now.
fn stands(told: Told) -> Vec<WaitingStand> {
    let waits = Page::open().waits_with(stopped("A check is red."), Some(told));
    let [list] = waits.lists.as_slice() else {
        panic!("one list: {waits:?}");
    };
    assert_eq!(
        (list.list, list.at, list.stand),
        (4, at(4), ListStand::Stopped { at: at(6), item: 2 })
    );
    list.items.iter().map(|turn| turn.stand.clone()).collect()
}

/// Break: show the item a list stopped at as the list keeps it, and the page offers no way to go on with it.
#[test]
fn a_stopped_list_says_what_going_on_does_now() {
    let stands = stands(ready(&[], &[]));
    let [
        WaitingStand::Done { .. },
        WaitingStand::Ready(now),
        WaitingStand::Listed { list: 4 },
    ] = stands.as_slice()
    else {
        panic!("done, ready, listed: {stands:?}");
    };
    assert_eq!(now.shown.words.as_str(), "Approve");
}

/// Break: show an item GitHub was not asked of yet as unread, and the page loses why the list stopped.
#[test]
fn a_stopped_list_keeps_its_reason_until_github_is_read() {
    let stands = stands(Told::Nothing);
    let WaitingStand::Stopped { why } = &stands[1] else {
        panic!("stopped: {stands:?}");
    };
    assert_eq!(why[0].as_str(), "A check is red.");
}

/// Break: leave out the item alone, and the page shows a list that ran less than it did.
#[test]
fn a_list_that_names_what_stays_out_is_counted_alone() {
    let waits =
        Page::open().waits_with(stopped("T-0008 is not merged."), Some(Told::Nothing));
    assert_eq!((waits.lists.len(), waits.hidden), (0, 1));
}

/// Break: say `unread` where no press is taken, and the page waits for a button that never comes.
#[test]
fn a_daemon_that_takes_no_press_shows_no_button() {
    let OnOwner { items, lists, .. } =
        Page::open().waits_with(stopped("A check is red."), None);
    assert!(lists.is_empty());
    assert_eq!(
        items
            .iter()
            .map(|item| item.stand.as_ref())
            .collect::<Vec<_>>(),
        [None, None]
    );
}
