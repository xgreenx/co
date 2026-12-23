//! A press on several buttons of the owner's list: they run one after the other, a stop waits for the owner, and what
//! was started is never started again.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::sync::{Arc, Condvar, Mutex};

use co_core::{Acts, Clock, Doer, Refusal};
use co_github::{Act, ActError, Acting, Before, MergeMethod, Seen};
use co_messages::awaited::Item;
use co_messages::button::fixed::Look;
use co_messages::button::list::{ListPress, ListStand, NotNow, PressedList};
use co_messages::button::{Press, Shown, Stand};
use co_messages::door::Browser;
use co_messages::messages::lists::ListLine;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::record::{Awaited, AwaitedDone, AwaitedEdited, Ending, Record};
use co_messages::messages::room::Room;
use co_messages::msg::press::{Busy, Looks, NotPressed, Pressing};
use co_store::store::Store;
use tempfile::TempDir;

use crate::press::{Noon, Password, warned};

/// The browser that presses.
fn laptop() -> Browser {
    Browser {
        name: "the laptop".parse().expect("a name"),
        since: Noon.now().into(),
    }
}

const BOSS: &str = "local_boss";
const RUN: &str = "https://github.com/acme/site/actions/runs/7";

const HOLD: &str =
    r#"{"v": 1, "kind": "held", "at": "2026-05-04T11:00:00+00:00", "entry": "u-1", "words": "stop all"}"#;
const LIFT: &str = r#"{"v": 1, "kind": "lifted", "at": "2026-05-04T11:30:00+00:00", "entry": "u-2", "words": "go on"}"#;

/// The page of the pull request that the button of `item` merges.
fn page(item: u32) -> String {
    format!("https://github.com/acme/site/pull/{item}")
}

/// What the button of `item` does.
fn merge(item: u32) -> Act {
    Act::Merge {
        pr: page(item).parse().expect("a pull request"),
        head: "5c".repeat(20).parse().expect("a commit"),
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves: false,
    }
}

pub(crate) fn done() -> Seen {
    Seen::Done { link: None, by: None }
}

pub(crate) fn runs(waits: bool) -> Seen {
    Seen::Runs {
        link: RUN.to_owned(),
        waits,
    }
}

fn not_done(why: &str) -> Seen {
    Seen::NotDone { why: why.to_owned() }
}

fn unknown() -> Seen {
    Seen::Unknown {
        why: "GitHub does not say.".to_owned(),
        until: None,
    }
}

/// GitHub: what stops each pull request, and what each start and each later read of it shows. A start without an answer
/// of its own is done.
#[derive(Default)]
pub(crate) struct World {
    stops: Mutex<BTreeMap<String, String>>,
    /// The stops of an earlier look, kept until they are forgotten.
    kept: Mutex<Option<BTreeMap<String, String>>>,
    starts: Mutex<BTreeMap<String, VecDeque<Seen>>>,
    reads: Mutex<BTreeMap<String, Seen>>,
    started: Mutex<Vec<String>>,
    begins: Condvar,
}

impl World {
    /// The items whose acts were started, once they are as many as `many`.
    pub(crate) fn await_started(&self, many: usize) -> Vec<String> {
        let started = self.started.lock().expect("the starts");
        let few = |started: &mut Vec<String>| started.len() < many;
        self.begins.wait_while(started, few).expect("the starts").clone()
    }

    fn look_at(&self, act: &Act) -> Look {
        let stops = || self.stops.lock().expect("the stops").clone();
        let mut kept = self.kept.lock().expect("the kept stops");
        match kept.get_or_insert_with(stops).get(&act.page()) {
            Some(why) => Look::Stopped(vec![why.clone()]),
            None => Look::Ready(Box::new(Shown::of(act.clone(), Vec::new(), Vec::new(), None))),
        }
    }
}

impl Looks for World {
    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        Ok(self.look_at(act))
    }

    fn forget(&self) {
        *self.kept.lock().expect("the kept stops") = None;
    }

    fn after_a_step(&self, act: &Act) -> Result<Look, Refusal> {
        self.forget();
        Ok(self.look_at(act))
    }
}

impl Acting for World {
    fn before(&self, _: &Act, _: &Doer) -> Result<Before, ActError> {
        Ok(Before {
            at: Noon.now().into(),
            by: None,
            program: false,
            newest: None,
            approvals: Vec::new(),
            base: None,
        })
    }

    fn start(&self, act: &Act, _: &Doer, _: &Before) -> Seen {
        self.started.lock().expect("the starts").push(act.page());
        self.begins.notify_all();
        let mut starts = self.starts.lock().expect("the answers");
        starts
            .get_mut(&act.page())
            .and_then(VecDeque::pop_front)
            .unwrap_or_else(done)
    }

    fn seen(&self, act: &Act, _: &Before, _: Option<&str>) -> Seen {
        let reads = self.reads.lock().expect("the answers");
        reads
            .get(&act.page())
            .cloned()
            .unwrap_or_else(|| not_done("It is open."))
    }
}

/// A company whose owner's list holds the items 1 to 4, each with a button.
pub(crate) struct Page {
    pub(crate) world: Arc<World>,
    pub(crate) pressing: Pressing,
    folder: TempDir,
}

impl Page {
    pub(crate) fn new() -> Page {
        let folder = tempfile::tempdir().expect("a folder");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let at = Noon.now().into();
        let mailroom = Mailroom::start(&folder.path().join("messages"), &history, at).expect("a start");
        let items = (1..=4).map(|n| {
            Record::from(Awaited {
                n,
                by: BOSS.to_owned(),
                at,
                what: format!("Merge part {n}"),
                recommend: "yes".parse().expect("an answer"),
                link: Some(page(n).parse().expect("a pull request")),
                run: None,
                details: None,
                button: Some(merge(n)),
            })
        });
        let room = Room::of(mailroom);
        room.add(items.collect()).expect("the items");
        let world = Arc::new(World::default());
        Page {
            pressing: Page::pressing(&folder, room, &world),
            world,
            folder,
        }
    }

    fn pressing(folder: &TempDir, room: Room, world: &Arc<World>) -> Pressing {
        let acts = Acts::read(&folder.path().join("none"), false).expect("the owner does each");
        Pressing {
            room: Arc::new(room),
            store: Arc::new(Store::folder(folder.path().join("store"))),
            clock: Arc::new(Noon),
            acts: Arc::new(acts),
            looks: world.clone(),
            acting: world.clone(),
            secrets: Arc::new(Password),
            busy: Busy::default(),
        }
    }

    /// The daemon stops and starts again on the same log.
    fn restarts(self) -> Page {
        let Page {
            world,
            pressing,
            folder,
        } = self;
        drop(pressing);
        let mailroom = Mailroom::open(&folder.path().join("messages")).expect("the log reads");
        Page {
            pressing: Page::pressing(&folder, Room::of(mailroom), &world),
            world,
            folder,
        }
    }

    /// The first start of `item` shows `seen`.
    pub(crate) fn starts(&self, item: u32, seen: Seen) {
        let mut starts = self.world.starts.lock().expect("the answers");
        starts.entry(page(item)).or_default().push_back(seen);
    }

    /// A later read of `item` shows `seen`.
    pub(crate) fn reads(&self, item: u32, seen: Seen) {
        self.world.reads.lock().expect("the answers").insert(page(item), seen);
    }

    fn stops(&self, item: u32, why: &str) {
        let mut stops = self.world.stops.lock().expect("the stops");
        stops.insert(page(item), why.to_owned());
    }

    pub(crate) fn press(&self, items: &[u32]) -> ListPress {
        ListPress {
            items: items.to_vec(),
            mark: self.pressing.read_list(items).expect("they take a press").mark,
        }
    }

    /// Presses `items` as the owner reads them now, and runs the list as far as it goes.
    fn pressed(&self, items: &[u32]) {
        self.pressing
            .press_list(&self.press(items), &laptop())
            .expect("a press");
        self.pressing.run_list();
    }

    pub(crate) fn list(&self) -> PressedList {
        let kept = self.pressing.room.read(|mailroom| mailroom.list().cloned());
        kept.expect("a pressed list").list
    }

    /// The roster's log holds `lines`.
    fn roster(&self, lines: &[&str]) {
        let staff = self.folder.path().join("store").join("staff");
        fs::create_dir_all(&staff).expect("a folder");
        let log: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(staff.join("events.jsonl"), log).expect("the roster");
    }

    /// Where the item stands in the list.
    fn in_list(&self, item: u32) -> Stand {
        self.list().item(item).expect("it is in the list").stand.clone()
    }

    fn is_stopped_at(&self, item: u32) -> bool {
        matches!(self.list().stand, ListStand::Stopped { item: here, .. } if here == item)
    }

    /// Where its button stands on the owner's list.
    pub(crate) fn stand(&self, item: u32) -> Stand {
        let read = |mailroom: &Mailroom| mailroom.awaited_items().find(|listed| listed.n == item).map(Item::from);
        let item = self.pressing.room.read(read).expect("it is on the list");
        let stand = self.pressing.stand(&item).expect("GitHub answers");
        stand.expect("it has a button")
    }

    /// The press on `item` alone, as the owner reads it now.
    pub(crate) fn alone(&self, item: u32) -> Press {
        let (Stand::Ready(ready) | Stand::Failed { next: Some(ready), .. }) = self.stand(item) else {
            panic!("item {item} can't be pressed: {:?}", self.stand(item));
        };
        Press {
            item,
            mark: ready.mark,
            again: false,
        }
    }

    /// The items whose acts were started, in their order.
    pub(crate) fn started(&self) -> Vec<String> {
        self.world.started.lock().expect("the starts").clone()
    }

    /// What the manager was told, oldest first.
    fn told(&self) -> Vec<String> {
        let written = self.pressing.room.read(Mailroom::written);
        let messages = written.messages(BOSS).expect("the log reads");
        messages.into_iter().map(|message| message.text).collect()
    }

    /// The manager takes `item` off the list.
    fn leaves(&self, item: u32) {
        let off = AwaitedDone {
            n: item,
            at: Noon.now().into(),
            ending: Ending::Removed(BOSS.to_owned()),
        };
        self.pressing.room.add(vec![Record::AwaitedDone(off)]).expect("the end");
    }
}

pub(crate) fn pages(items: &[u32]) -> Vec<String> {
    items.iter().copied().map(page).collect()
}

/// Break: tell of each item of a list as of a press on it alone, and the manager is told six times.
#[test]
fn a_list_runs_in_its_order_and_its_manager_hears_of_it_twice() {
    let list = Page::new();
    list.pressed(&[2, 4, 3]);
    assert_eq!(list.started(), pages(&[2, 4, 3]));
    assert!(matches!(list.list().stand, ListStand::Ended { .. }));
    let told = list.told();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].contains("the laptop") && told[0].contains("item 2: Merge part 2\nitem 4: Merge part 4\nitem 3:"));
    assert!(told[1].contains("list 1 ended") && told[1].contains(&page(3)));
}

/// Break: compare no mark, and the owner's yes to one order runs another.
#[test]
fn a_press_on_another_list_than_the_one_read_starts_nothing() {
    let list = Page::new();
    let mut press = list.press(&[2, 3]);
    press.items.reverse();
    let refused = list.pressing.press_list(&press, &laptop());
    assert!(matches!(refused, Err(NotPressed::ListChanged)), "{refused:?}");
    list.pressing.run_list();
    assert_eq!(list.started(), pages(&[]));
    assert_eq!(list.told(), Vec::<String>::new());
}

/// Break: let a second list or a press on one of its items through, and two acts run at once, or one runs twice.
#[test]
fn while_a_list_has_not_ended_its_items_take_no_other_press() {
    let list = Page::new();
    let (second, one, other) = (list.press(&[3, 4]), list.alone(2), list.alone(4));
    list.starts(1, runs(false));
    list.pressed(&[1, 2]);
    let again = list.pressing.press_list(&second, &laptop());
    assert!(matches!(again, Err(NotPressed::ListRuns)), "{again:?}");
    assert!(matches!(list.stand(2), Stand::Listed { list: 1 }));
    assert!(matches!(
        list.pressing.press(&one, "the laptop"),
        Err(NotPressed::InList(2))
    ));
    list.pressing
        .press(&other, "the laptop")
        .expect("it is in no list")
        .finish();
    assert_eq!(list.started(), pages(&[1, 4]));
}

/// Break: keep the mark of the press that failed, and that press, sent twice, starts the act again unasked.
#[test]
fn a_failure_stops_the_list_until_the_owner_presses_it_again() {
    let list = Page::new();
    let first = list.alone(1);
    list.starts(1, not_done("A check is red."));
    list.pressed(&[1, 2]);
    assert!(list.is_stopped_at(1));
    assert_eq!(list.started(), pages(&[1]));
    let told = list.told();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[1].contains("stopped at item 1") && told[1].contains("failed: A check is red."));

    let refused = list.pressing.go_on(1, &first, &laptop()).err();
    assert!(
        matches!(refused, Some(NotPressed::NotNow(NotNow::Changed(1)))),
        "{refused:?}"
    );
    let next = list.alone(1);
    list.pressing.go_on(1, &next, &laptop()).expect("a press").finish();
    list.pressing.run_list();
    assert_eq!(list.started(), pages(&[1, 1, 2]));
    assert!(matches!(list.list().stand, ListStand::Ended { .. }));
}

/// Break: leave the list stopped once the approved run is done, and the rest waits for a press nobody knows of.
#[test]
fn a_run_that_waits_for_an_approval_stops_the_list_until_it_is_done() {
    let list = Page::new();
    list.starts(1, runs(true));
    list.pressed(&[1, 2]);
    assert!(list.is_stopped_at(1));
    assert!(matches!(list.in_list(1), Stand::Pressed { link: Some(link), .. } if link == RUN));
    list.reads(1, done());
    list.pressing.read_again();
    list.pressing.run_list();
    assert_eq!(list.started(), pages(&[1, 2]));
    assert_eq!(list.told().len(), 3);
}

/// Break: tell only of a stop at another item, and nobody hears that the run which waited was refused.
#[test]
fn a_run_that_fails_while_the_list_waits_for_it_is_told() {
    let list = Page::new();
    list.starts(1, runs(true));
    list.pressed(&[1, 2]);
    list.reads(1, not_done("It was refused."));
    list.pressing.read_again();
    list.pressing.run_list();
    assert!(list.is_stopped_at(1));
    assert_eq!(list.started(), pages(&[1]));
    let told = list.told();
    assert!(
        told.len() == 3 && told[2].contains("failed: It was refused."),
        "{told:?}"
    );
}

/// Break: start each item as it was read at the press, and a merge runs that the manager now advises against.
#[test]
fn an_item_is_read_anew_at_its_turn() {
    let list = Page::new();
    list.pressing
        .press_list(&list.press(&[1, 2, 3, 4]), &laptop())
        .expect("a press");
    let edited = AwaitedEdited {
        n: 1,
        by: BOSS.to_owned(),
        at: Noon.now().into(),
        what: "Don't merge: a problem was found".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        details: warned(),
        button: Some(merge(1)),
    };
    let records = vec![Record::AwaitedEdited(edited)];
    list.pressing.room.add(records).expect("the edit");
    list.stops(2, "It is a draft.");
    list.pressing.run_list();
    assert!(list.is_stopped_at(1) && matches!(list.in_list(1), Stand::Ready(_)));
    list.pressing.skip(1, 1).expect("it stopped there");
    list.pressing.run_list();
    assert!(list.is_stopped_at(2) && matches!(list.in_list(2), Stand::Stopped { why } if why == ["It is a draft."]));
    list.leaves(3);
    list.pressing.skip(1, 2).expect("it stopped there");
    list.pressing.run_list();
    assert!(list.is_stopped_at(3), "an item off the owner's list is not started");
    list.pressing.skip(1, 3).expect("it stopped there");
    list.pressing.run_list();
    assert_eq!(list.started(), pages(&[4]));
}

/// Break: take every item that left the owner's list for a done one, and a merge of another commit counts as his.
#[test]
fn a_merge_that_somebody_else_did_counts_only_as_the_owner_read_it() {
    let list = Page::new();
    list.pressing
        .press_list(&list.press(&[1, 2, 3]), &laptop())
        .expect("a press");
    list.leaves(1);
    list.leaves(2);
    list.reads(1, done());
    list.reads(2, not_done("it was merged otherwise"));
    list.pressing.run_list();
    assert!(matches!(list.in_list(1), Stand::Done { .. }));
    assert!(list.is_stopped_at(2) && matches!(list.in_list(2), Stand::Stopped { .. }));
    assert_eq!(list.started(), pages(&[]));
}

/// Break: keep the list in memory alone, and a restart of the daemon forgets what the owner pressed.
#[test]
fn a_list_goes_on_after_a_restart() {
    let list = Page::new();
    list.pressing
        .press_list(&list.press(&[1, 2]), &laptop())
        .expect("a press");
    let list = list.restarts();
    list.pressing.read_again();
    list.pressing.run_list();
    assert_eq!(list.started(), pages(&[1, 2]));
}

/// The daemon stops between the log and the act's answer. Break: start the item again, or call it failed, and an act
/// that ran runs twice.
#[test]
fn an_item_nobody_can_tell_the_end_of_is_never_started_again() {
    let list = Page::new();
    list.starts(1, runs(false));
    list.pressed(&[1, 2]);
    list.reads(1, unknown());
    let list = list.restarts();
    list.pressing.read_again();
    list.pressing.run_list();
    assert!(list.is_stopped_at(1) && matches!(list.in_list(1), Stand::Unanswered { .. }));
    let press = Press {
        item: 1,
        mark: list.list().item(1).expect("it is in the list").mark.clone(),
        again: true,
    };
    assert!(list.pressing.go_on(1, &press, &laptop()).is_err());
    list.pressing.skip(1, 1).expect("it stopped there");
    list.pressing.run_list();
    assert_eq!(list.started(), pages(&[1, 2]));
}

/// Break: let the end stop nothing, or forget the item that still runs, whose failure then nobody hears of.
#[test]
fn an_ended_list_starts_no_more_and_still_tells_of_what_runs() {
    let list = Page::new();
    list.starts(1, runs(false));
    list.pressed(&[1, 2]);
    list.pressing.end_list(1).expect("it runs");
    list.pressing.run_list();
    assert!(matches!(
        list.pressing.end_list(1),
        Err(NotPressed::NotNow(NotNow::Ended))
    ));
    list.reads(1, not_done("It was cancelled."));
    list.pressing.read_again();
    list.pressing.run_list();
    assert_eq!(list.started(), pages(&[1]));
    let told = list.told();
    assert!(
        told.last()
            .is_some_and(|text| text.contains("item 1 failed: It was cancelled.")),
        "{told:?}"
    );
    assert!(matches!(list.stand(2), Stand::Ready(_)));
}

/// Break: keep an ended list for good, and the page shows an old failure beside the item's new press.
#[test]
fn an_ended_list_goes_once_one_of_its_items_is_pressed_alone() {
    let list = Page::new();
    list.pressed(&[1]);
    list.pressing
        .press(&list.alone(2), "the laptop")
        .expect("a press")
        .finish();
    assert!(
        matches!(list.list().stand, ListStand::Ended { .. }),
        "item 2 was not in it"
    );
    list.starts(3, not_done("A check is red."));
    list.pressed(&[3]);
    list.pressing.end_list(2).expect("it stopped");
    list.pressing
        .press(&list.alone(3), "the laptop")
        .expect("a press")
        .finish();
    assert_eq!(list.pressing.room.read(|mailroom| mailroom.list().cloned()), None);
}

/// Break: take a step for whichever list there is, and a page left open ends a list its owner never meant.
#[test]
fn a_step_on_an_older_list_leaves_the_one_that_runs() {
    let list = Page::new();
    list.pressed(&[1]);
    list.starts(2, not_done("A check is red."));
    list.pressed(&[2, 3]);
    let press = list.alone(2);
    let ended = |step: Result<(), NotPressed>| matches!(step, Err(NotPressed::NotNow(NotNow::Ended)));
    assert!(ended(list.pressing.end_list(1)));
    assert!(ended(list.pressing.skip(1, 2)));
    assert!(ended(list.pressing.go_on(1, &press, &laptop()).map(drop)));
    assert!(list.is_stopped_at(2));
}

/// Break: read the stop only when the list is pressed, and the rest of the list runs while all work stands still.
#[test]
fn no_item_starts_while_the_owner_has_stopped_all_work() {
    let list = Page::new();
    list.starts(1, runs(true));
    list.pressed(&[1, 2]);
    list.roster(&[HOLD]);
    list.reads(1, done());
    list.pressing.read_again();
    list.pressing.run_list();
    assert_eq!(list.started(), pages(&[1]));
    assert!(list.is_stopped_at(2));
    assert!(matches!(list.in_list(2), Stand::Stopped { why } if why == ["all work is stopped"]));

    list.roster(&[HOLD, LIFT]);
    list.pressing
        .go_on(1, &list.alone(2), &laptop())
        .expect("a press")
        .finish();
    list.pressing.run_list();
    assert_eq!(list.started(), pages(&[1, 2]));
}

/// Break: take a stop that can't be read for none, and the list runs on whatever the owner has said.
#[test]
fn no_item_starts_when_the_stop_of_all_work_cannot_be_read() {
    let list = Page::new();
    list.roster(&["not a line of the roster"]);
    list.pressed(&[1, 2]);
    assert!(list.started().is_empty());
    assert!(list.is_stopped_at(1));
}

/// Break: refuse the line, and a daemon one release back can't open its own log.
#[test]
fn a_list_of_a_later_release_reads_as_none() {
    let line = r#"{"kind":"pressed_list","n":3,"at":"2026-05-04T12:00:00+00:00","kept":{"list":"in another shape"}}"#;
    let read: Record = serde_json::from_str(line).expect("the line reads");
    assert!(
        matches!(read, Record::PressedList(ListLine { n: 3, kept: None, .. })),
        "{read:?}"
    );
}
