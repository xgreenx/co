//! Where the buttons of the owner's list stand between two reads of GitHub, and when GitHub is read again.

use std::{
    collections::BTreeMap,
    sync::Arc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Clock,
    Sha,
    Way,
    daemon::Serves as _,
    details::Details,
};
use co_fixtures::clock::Hands;
use co_messages::{
    awaited::Item,
    button::{
        Act,
        Grade,
        Mark,
        Press,
        Ready,
        Sent,
        Shown,
        Stand,
        list::{
            ListPress,
            Pick,
        },
    },
    door::{
        Browser,
        Through,
    },
    messages::{
        record::{
            Awaited,
            AwaitedEdited,
            Record,
        },
        room::{
            Mending,
            Part,
        },
    },
    msg::{
        buttons::KeptButtons,
        press::{
            Pressing,
            routes::{
                Became,
                FromBrowser,
                Presses,
            },
        },
        requests::Stood,
    },
    word::Worded,
};

use crate::{
    press::{
        HEAD,
        PART,
        PR,
        Page,
        hold,
        lifted,
        merge,
        runs,
    },
    press_routes::{
        Disk,
        Marked,
    },
    signed_in::Desk,
    traffic::Screened,
    word_mail::Post,
};

/// A commit no button is about.
const OTHER: &str = "6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d6d";

/// When GitHub told first of the pull requests, and when it did again.
const NOON: &str = "2026-05-04T12:00:00Z";
const LATER: &str = "2026-05-04T12:05:00Z";

/// A run that is started once more.
const RUN: &str = "https://github.com/acme/site/actions/runs/7";

/// The start of [`RUN`] once more, an act about no pull request.
fn rerun() -> Act {
    Act::Rerun {
        run: RUN.parse().expect("a run"),
        attempt: 1,
        head: HEAD.parse().expect("a commit"),
    }
}

/// The buttons kept of a page whose item 1 has one.
struct List {
    page: Page,
    clock: Arc<Hands>,
    buttons: Arc<KeptButtons>,
}

impl List {
    /// Item 1 merges a pull request, of which GitHub told at noon.
    fn open() -> List {
        let list = List::of(merge(false));
        list.told(NOON, NOON);
        list
    }

    /// Item 1 does `act`, and GitHub told of no pull request yet.
    fn of(act: Act) -> List {
        let page = Page::with(act, vec![runs()]);
        let clock = Arc::new(Hands::at("2026-05-04T12:00:00Z".parse().expect("a time")));
        let pressing = Pressing {
            clock: clock.clone(),
            ..page.pressing.clone()
        };
        let buttons = Arc::new(KeptButtons::of(pressing));
        List {
            page,
            clock,
            buttons,
        }
    }

    /// GitHub told that each pull request stands since `since` as it does, the last time at `read`.
    fn told(&self, since: &str, read: &str) {
        let at = |text: &str| text.parse().expect("a time");
        *self.page.world.stood.lock().expect("how it stood") = Some(Stood {
            since: at(since),
            read: at(read),
        });
    }

    /// Lets `time` pass, then reads what is due.
    fn after(&self, time: Duration) {
        self.clock.pass(time);
        self.buttons.read_due();
    }

    /// How often GitHub was asked.
    fn looked(&self) -> usize {
        *self.page.world.looked.lock().expect("the count")
    }

    /// How often the page heard that a button stands elsewhere.
    fn moves(&self) -> u64 {
        self.page.pressing.room.moves(Part::Buttons)
    }

    /// Item `n` as the list holds it.
    fn item(&self, n: u32) -> Item {
        let room = &self.page.pressing.room;
        let item = room.read(|mailroom| mailroom.items().find(|item| item.n == n));
        item.expect("the item is on the list")
    }

    /// Where the button of item `n` stands.
    fn stand(&self, n: u32) -> Stand {
        self.buttons
            .stand(&self.item(n))
            .expect("it has a button")
            .stand
    }

    /// What a press on item `n` does now.
    fn ready(&self, n: u32) -> Option<Ready> {
        match self.stand(n) {
            Stand::Ready(ready) => Some(ready),
            _ => None,
        }
    }

    fn mark(&self, n: u32) -> Mark {
        self.ready(n).expect("it can be pressed").mark
    }

    /// Whether item `n` can be pressed, and GitHub said so.
    fn is_ready(&self, n: u32) -> bool {
        self.ready(n).is_some() && !self.is_unread(n)
    }

    /// Whether item `n` can be pressed before GitHub said anything of it.
    fn is_unread(&self, n: u32) -> bool {
        let unread = self.item(n).button.map(Shown::unread);
        self.ready(n).map(|ready| *ready.shown) == unread
    }

    /// What stops the merge from now on.
    fn stops(&self, why: &str) {
        *self.page.world.stops.lock().expect("the stops") = vec![why.to_owned()];
    }

    fn silent(&self, silent: bool) {
        *self.page.world.silent.lock().expect("the silence") = silent;
    }

    /// An event on the commit `head`.
    fn event(&self, head: &str) {
        let head = head.parse().expect("a commit");
        self.buttons.hear(merge(false).repo(), Some(&head));
    }

    /// Puts item 2 on the list, whose button does `act`.
    fn add(&self, act: Act) {
        let item = Awaited {
            n: 2,
            by: "local_boss".to_owned(),
            at: self.clock.now().into(),
            what: "Merge the new till".to_owned(),
            recommend: "yes".parse().expect("an answer"),
            link: None,
            run: None,
            details: None,
            button: Some(act),
        };
        let room = &self.page.pressing.room;
        room.add(vec![Record::from(item)]).expect("the item");
    }
}

/// Break: read GitHub in `stand`, or count every read as a move, and each open page costs GitHub's limit or reads the
/// list again for nothing; give the button another mark before the read, and a press from then is refused.
#[test]
fn the_list_is_shown_from_the_last_read_and_only_another_stand_moves_it() {
    let list = List::of(rerun());
    assert!(list.is_unread(1));
    let unread = list.mark(1);
    list.after(Duration::ZERO);
    assert!(list.is_ready(1) && list.is_ready(1));
    assert_eq!(list.mark(1), unread, "a press from before the read counts");
    assert_eq!((list.looked(), list.moves()), (1, 1));

    list.after(KeptButtons::PERIOD - Duration::from_secs(1));
    assert_eq!(list.looked(), 1);
    list.after(Duration::from_secs(1));
    assert_eq!((list.looked(), list.moves()), (2, 1));
    list.stops("A check is red.");
    list.after(KeptButtons::PERIOD);
    let why = vec!["A check is red.".to_owned()];
    assert_eq!(list.stand(1), Stand::Stopped { why });
    assert_eq!((list.looked(), list.moves()), (3, 2));
}

/// Break: keep the stand of an item whose turn in a pressed list is still to come, and the page offers a second press on it.
#[test]
fn an_item_that_waits_in_a_pressed_list_says_so_at_once() {
    let list = List::open();
    list.after(Duration::ZERO);
    assert!(list.is_ready(1));
    let pressing = &list.page.pressing;
    let Stand::Ready(Ready { mark, .. }) = list.stand(1) else {
        panic!("it can be pressed");
    };
    let press = ListPress {
        items: vec![Pick { item: 1, mark }],
    };
    let laptop = Browser {
        name: "the laptop".parse().expect("a name"),
        since: list.clock.now().into(),
    };
    let looked = list.looked();
    pressing
        .press_list(&press, &laptop, Grade::Full)
        .expect("a press");
    assert_eq!(list.stand(1), Stand::Listed { list: 1 });
    list.after(KeptButtons::PERIOD);
    assert_eq!(
        list.looked(),
        looked,
        "neither the press nor the wait in the list reads GitHub"
    );
}

/// Break: keep a stand by the item's number alone, and new words stand beside the button read with the old ones. Read
/// every item at a change of the list, and each new item costs a read of all.
#[test]
fn an_edited_item_loses_its_stand_and_is_read_alone() {
    let list = List::open();
    list.add(merge(true));
    list.after(Duration::ZERO);
    assert!(list.is_ready(1) && list.is_ready(2));
    assert_eq!(list.looked(), 2);

    let item = list.item(1);
    let edited = AwaitedEdited {
        n: 1,
        by: "local_boss".to_owned(),
        at: list.clock.now().into(),
        what: "Merge the new shop and close the old one".to_owned(),
        recommend: item.recommend,
        details: Details {
            task: None,
            step: "Reviewed.".to_owned(),
            why: "The old one is slow.".to_owned(),
            act: vec!["Press Merge.".to_owned()],
            because: "It is quicker.".to_owned(),
            choices: Vec::new(),
            takes: "one press".to_owned(),
            by: None,
            undo: "Open the old one again.".to_owned(),
            holds: Vec::new(),
            his: None,
        },
        button: item.button,
    };
    let room = &list.page.pressing.room;
    room.add(vec![Record::AwaitedEdited(edited)])
        .expect("the edit");
    assert!(list.is_unread(1));
    assert!(list.is_ready(2));
    list.after(Duration::ZERO);
    assert!(list.is_ready(1));
    assert_eq!(list.looked(), 3);
}

/// Break: answer a pressed button from the last read, and it takes a second press on the page while its act runs.
#[test]
fn a_press_shows_at_once_and_asks_github_nothing() {
    let list = List::open();
    list.after(Duration::ZERO);
    list.page.press();
    let looked = list.looked();
    let stand = list.stand(1);
    assert!(
        matches!(stand, Stand::Pressed { link: Some(_), .. }),
        "{stand:?}"
    );
    list.after(KeptButtons::PERIOD);
    assert_eq!(list.looked(), looked);
}

/// Break: read at once at each event, and a run of many checks costs a read for each; take every event for one's own,
/// and each costs a read of the whole list.
#[test]
fn an_event_has_its_own_buttons_read_once_a_gap() {
    let list = List::of(rerun());
    list.after(Duration::ZERO);
    list.event(OTHER);
    list.after(KeptButtons::GAP);
    assert_eq!(list.looked(), 1);

    for _ in 0..3 {
        list.event(HEAD);
    }
    list.after(Duration::ZERO);
    assert_eq!(list.looked(), 2);
    list.event(HEAD);
    list.after(KeptButtons::GAP - Duration::from_secs(1));
    assert_eq!(list.looked(), 2);
    list.after(Duration::from_secs(1));
    assert_eq!(list.looked(), 3);
}

/// Break: tell the kept buttons nothing of a refused press, and the page offers the same press for minutes, refused each
/// time.
#[test]
fn a_refused_press_has_its_button_read_again_soon() {
    let list = List::open();
    let desk = Desk::with_two().0;
    let pass = desk.inside("Safari").press;
    let presses = Presses {
        door: Some(desk.page),
        pressing: list.page.pressing.clone(),
        buttons: list.buttons.clone(),
        words: Post::new().mail,
        seen: Arc::new(Marked),
        judges: Arc::new(Screened::sample()).judges(),
        disk: Arc::new(Disk),
        docker: None,
    };
    list.after(Duration::ZERO);
    let Stand::Ready(ready) = list.stand(1) else {
        panic!("it can be pressed");
    };
    list.stops("A check is red.");
    let sent = Sent::Press(Press {
        item: 1,
        mark: ready.mark,
        again: false,
    });
    let answer = presses.serve(Through {
        way: Way::Inside,
        ask: FromBrowser {
            pass,
            sent,
            signed: None,
        },
    });
    assert!(
        matches!(answer, Ok(Some(Became::Word(Worded::Refused(_))))),
        "{answer:?}"
    );
    assert!(list.is_ready(1));
    assert_eq!(
        *list.page.world.anew.lock().expect("the pull requests"),
        [PR.parse().expect("a pull request")]
    );
    list.told(NOON, LATER);
    list.after(Duration::ZERO);
    let why = vec!["A check is red.".to_owned()];
    assert_eq!(list.stand(1), Stand::Stopped { why });
}

/// Breaks: read it by a clock of its own, and GitHub is asked twice for the same; read it before GitHub told of its
/// pull request; pass over that it was told again, and a review that no state shows closes the button for good; or
/// never ask again after a read that failed.
#[test]
fn a_button_on_a_pull_request_is_read_when_that_moved_and_by_no_clock() {
    let list = List::of(merge(false));
    list.after(Duration::ZERO);
    assert!(list.is_unread(1));
    assert_eq!(list.looked(), 0);
    list.told(NOON, NOON);
    list.after(Duration::ZERO);
    assert!(list.is_ready(1));
    list.event(HEAD);
    list.after(KeptButtons::PERIOD);
    assert_eq!(list.looked(), 1);
    list.told(NOON, LATER);
    list.after(Duration::ZERO);
    assert_eq!(list.looked(), 2);
    list.silent(true);
    list.told(LATER, LATER);
    list.after(Duration::ZERO);
    list.after(KeptButtons::AGAIN - Duration::from_secs(1));
    assert_eq!(list.looked(), 3);
    list.silent(false);
    list.after(Duration::from_secs(1));
    list.after(KeptButtons::PERIOD);
    assert_eq!(list.looked(), 4);
    assert!(list.is_ready(1));
}

/// Break: put the next read a whole period after this one whatever came meanwhile, and what the event told of waits for
/// it.
#[test]
fn an_event_during_a_read_is_not_lost() {
    let list = List::of(rerun());
    let buttons = list.buttons.clone();
    let event =
        move || buttons.hear(merge(false).repo(), Some(&HEAD.parse().expect("a commit")));
    *list.page.world.meanwhile.lock().expect("what happens") = Some(Box::new(event));
    list.after(Duration::ZERO);
    assert_eq!(list.looked(), 1);
    list.after(KeptButtons::GAP);
    assert_eq!(list.looked(), 2);
}

/// Break: wait a whole period after a new stop, and a pull request GitHub was still working out stays closed to a press
/// for as long. Read a known stop as often, and each stopped item costs five times the reads.
#[test]
fn a_new_stop_is_read_again_soon_and_a_known_one_is_not() {
    let list = List::of(rerun());
    list.stops("GitHub is still working out whether it merges.");
    list.after(Duration::ZERO);
    list.after(KeptButtons::AGAIN);
    assert_eq!(list.looked(), 2);
    list.after(KeptButtons::AGAIN);
    assert_eq!(list.looked(), 2);
}

/// Break: keep the last stand for ever, and the owner reads as true what nobody has seen for hours; drop it at the first
/// read that fails, and one lost answer closes every button.
#[test]
fn a_stand_outlives_a_lost_answer_but_not_a_long_silence() {
    let list = List::of(rerun());
    list.after(Duration::ZERO);
    list.silent(true);
    list.after(KeptButtons::PERIOD);
    assert!(list.is_ready(1));
    assert_eq!(list.moves(), 1);
    list.after(KeptButtons::STALE - KeptButtons::PERIOD);
    assert!(list.is_unread(1));
    assert_eq!(list.moves(), 2);

    list.silent(false);
    list.after(KeptButtons::AGAIN);
    assert!(list.is_ready(1));
    assert_eq!(list.moves(), 3);
}

/// Break: wait for the next moment due alone, and a new item has no button for up to five minutes.
#[test]
fn a_new_item_wakes_the_reader() {
    let list = List::open();
    let buttons = list.buttons.clone();
    thread::spawn(move || buttons.follow());
    let room = &list.page.pressing.room;
    let moved = |moves: u64| {
        let deadline = Instant::now() + Duration::from_secs(30);
        room.wait(deadline, |_| {
            (room.moves(Part::Buttons) == moves).then_some(())
        })
    };
    assert!(moved(1).is_some());
    list.add(merge(true));
    assert!(moved(2).is_some());
    assert!(list.is_ready(2));
}

/// Breaks: close the button for a conflict, and the owner has to come back for it; count no change as the conflicts
/// change, and the button says nothing until GitHub is read again; or show the conflict of an older head, which its
/// author has mended.
#[test]
fn a_button_says_who_fixes_its_conflict_until_it_is_gone() {
    let list = List::open();
    let room = &list.page.pressing.room;
    list.after(Duration::ZERO);
    assert!(list.is_ready(1));
    let Act::Merge { pr, head, .. } = merge(false) else {
        panic!("a merge");
    };
    let mending = |head: Sha| {
        let by = "dev-2".to_owned();
        room.conflicts([(pr.clone(), Mending { head, by })].into());
        room.moves(Part::Conflicts)
    };
    let fixing = "Conflict, dev-2 is fixing it.";
    assert_eq!(mending(head.clone()), 1);
    assert_eq!(mending(head.clone()), 1, "the same again is no change");
    let Stand::Ready(ready) = list.stand(1) else {
        panic!("it can be pressed");
    };
    assert_eq!(ready.shown.notes.first().map(String::as_str), Some(fixing));
    list.stops("A check is red.");
    list.after(Duration::ZERO);
    let why = [fixing, "A check is red."].map(str::to_owned).to_vec();
    assert_eq!(list.stand(1), Stand::Stopped { why });
    room.add(vec![hold(PR)]).expect("the hold");
    let Stand::Held { why, .. } = list.stand(1) else {
        panic!("a member holds it");
    };
    assert_eq!(why, [fixing]);
    room.add(vec![lifted(PR)]).expect("the end of the hold");
    list.page.world.stops.lock().expect("the stops").clear();

    let older = "0".repeat(40).parse().expect("a commit");
    assert_eq!(mending(older), 2);
    assert!(list.ready(1).is_some());
    mending(head);
    room.conflicts(BTreeMap::new());
    assert!(list.ready(1).is_some());
    list.after(Duration::ZERO);
    assert!(list.is_ready(1));
}

/// Break: leave the holds out of what a stand was read for, or out of what counts as a change of the list, and a button
/// whose merge a member holds looks as if it could be pressed until GitHub is read again; keep there the holds of its own
/// request alone, and it stays closed after the hold of one it joins ended; tell of no hold at all, and a joint merge
/// is not asked which requests it joins.
#[test]
fn a_hold_closes_its_button_at_once_and_its_end_opens_it() {
    let list = List::open();
    let room = &list.page.pressing.room;
    let changes = || room.read(|mailroom| mailroom.list_changes());
    list.after(Duration::ZERO);
    assert!(list.is_ready(1));

    let before = changes();
    room.add(vec![hold(PR)]).expect("the hold");
    assert!(changes() > before);
    let held = |list: &List| {
        let Stand::Held { by, .. } = list.stand(1) else {
            panic!("a member holds it");
        };
        assert!(
            by[0].by == "lead-1" && by[0].reason.contains("The index is missing."),
            "{by:?}"
        );
    };
    held(&list);
    list.after(Duration::ZERO);
    held(&list);

    let before = changes();
    room.add(vec![lifted(PR)]).expect("the end of the hold");
    assert!(changes() > before);
    list.after(Duration::ZERO);
    assert!(list.is_ready(1));

    let looked = list.looked();
    room.add(vec![hold(PART)])
        .expect("the hold of a request it may join");
    assert!(room.holds_any());
    list.after(Duration::ZERO);
    assert_eq!(list.looked(), looked + 1);
    room.add(vec![lifted(PART)]).expect("the end of that hold");
    assert!(!room.holds_any());
    list.after(Duration::ZERO);
    assert_eq!(list.looked(), looked + 2);
}
