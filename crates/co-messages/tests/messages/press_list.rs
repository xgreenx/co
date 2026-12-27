//! A press on several buttons of the owner's list: they run one after the other, a stop waits for the owner, and what
//! was started is never started again.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        VecDeque,
    },
    fs,
    path::Path,
    sync::{
        Arc,
        Condvar,
        LazyLock,
        Mutex,
        atomic::{
            AtomicBool,
            Ordering,
        },
    },
};

use co_core::{
    Acts,
    Clock,
    Doer,
    PullRequestRef,
    Refusal,
    Sha,
};
use co_fixtures::{
    github::nothing_before,
    staff::{
        held,
        lifted,
    },
};
use co_github::{
    Act,
    ActError,
    Acting,
    Before,
    HeldBack,
    MergeMethod,
    Seen,
};
use co_messages::{
    button::{
        Grade,
        Mark,
        Meaning,
        Press,
        Shown,
        Stand,
        fixed::Look,
        list::{
            ListPress,
            ListStand,
            NotNow,
            Pick,
            PressedList,
        },
    },
    door::Browser,
    doubles::Password,
    messages::{
        lists::ListLine,
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            Awaited,
            AwaitedDone,
            AwaitedEdited,
            Ending,
            Record,
        },
        room::Room,
    },
    msg::{
        press::{
            Busy,
            Looks,
            NotPressed,
            Pressing,
            Waiting,
        },
        requests::{
            Asked,
            KeptRequests,
            Stood,
        },
    },
};
use co_store::store::ReadStore;
use jiff::Timestamp;
use tempfile::TempDir;

use crate::press::{
    Crew,
    Noon,
    done,
    hold,
    not_done,
    warned,
};

/// An hour after [`Noon`].
struct Hour;

impl Clock for Hour {
    fn now(&self) -> Timestamp {
        "2026-05-04T13:00:00Z".parse().expect("a time")
    }
}

/// A door that no browser was signed out at.
pub(crate) fn signed_in(_: &Browser) -> Result<bool, Refusal> {
    Ok(true)
}

/// The browser that presses.
pub(crate) fn laptop() -> Browser {
    Browser {
        name: "the laptop".parse().expect("a name"),
        since: Noon.now().into(),
    }
}

const BOSS: &str = "local_boss";
/// The owner's stop of all work an hour before [`Noon`], and half an hour after it.
static STOP_BEFORE: LazyLock<String> =
    LazyLock::new(|| held("2026-05-04T11:00:00+00:00", "u-1", "stop all"));
pub(crate) static STOP_AFTER: LazyLock<String> =
    LazyLock::new(|| held("2026-05-04T12:30:00+00:00", "u-1", "stop all"));
/// The end of [`STOP_AFTER`], ten minutes later.
pub(crate) static GO_ON: LazyLock<String> =
    LazyLock::new(|| lifted("2026-05-04T12:40:00+00:00", "u-2", "go on"));
const RUN: &str = "https://github.com/acme/site/actions/runs/7";

/// The page of the pull request that the button of `item` merges.
fn page(item: u32) -> String {
    format!("https://github.com/acme/site/pull/{item}")
}

/// What the button of `item` does.
fn merge(item: u32) -> Act {
    merge_at("5c", item)
}

/// The same at the commit whose sha repeats `byte`.
fn merge_at(byte: &str, item: u32) -> Act {
    Act::Merge {
        pr: page(item).parse().expect("a pull request"),
        head: byte.repeat(20).parse().expect("a commit"),
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves: false,
    }
}

pub(crate) fn runs(waits: bool) -> Seen {
    Seen::Runs {
        link: RUN.to_owned(),
        waits,
    }
}

fn unknown() -> Seen {
    Seen::Unknown {
        why: "GitHub does not say.".to_owned(),
        until: None,
    }
}

/// GitHub: what stops each pull request, which ones a click alone merges, and what each start and each later read of it shows. A start without an answer
/// of its own is done.
#[derive(Default)]
pub(crate) struct World {
    stops: Mutex<BTreeMap<String, String>>,
    clicks: Mutex<BTreeSet<String>>,
    /// Whether a look writes into the act it shows.
    writes: AtomicBool,
    starts: Mutex<BTreeMap<String, VecDeque<Seen>>>,
    reads: Mutex<BTreeMap<String, Seen>>,
    started: Mutex<Vec<String>>,
    begins: Condvar,
    during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    reading: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl World {
    /// The items whose acts were started, once they are as many as `many`.
    pub(crate) fn await_started(&self, many: usize) -> Vec<String> {
        let started = self.started.lock().expect("the starts");
        let few = |started: &mut Vec<String>| started.len() < many;
        self.begins
            .wait_while(started, few)
            .expect("the starts")
            .clone()
    }

    /// `happens` while the next act starts.
    pub(crate) fn during(&self, happens: impl FnOnce() + Send + 'static) {
        *self.during.lock().expect("what happens") = Some(Box::new(happens));
    }

    /// `happens` while GitHub is read for the next act.
    pub(crate) fn while_read(&self, happens: impl FnOnce() + Send + 'static) {
        *self.reading.lock().expect("what happens") = Some(Box::new(happens));
    }

    fn look_at(&self, act: &Act) -> Look {
        match self.stops.lock().expect("the stops").get(&act.page()) {
            Some(why) => Look::Stopped(vec![why.clone()]),
            None => {
                let click = self
                    .clicks
                    .lock()
                    .expect("the clicks")
                    .contains(&act.page());
                let meaning = click.then(|| Meaning {
                    says: "The site gets it.".to_owned(),
                    passkey: false,
                });
                let mut shown = Shown::of(act.clone(), Vec::new(), meaning, Vec::new());
                if let Act::Merge { approves, .. } = &mut shown.act {
                    *approves |= self.writes.load(Ordering::SeqCst);
                }
                Look::Ready(Box::new(shown))
            }
        }
    }
}

impl Looks for World {
    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        Ok(self.look_at(act))
    }

    fn mended(&self, _: &Act) -> Result<Option<Sha>, Refusal> {
        Ok(None)
    }
}

impl KeptRequests for World {
    fn stood(&self, _: &PullRequestRef) -> Option<Stood> {
        None
    }

    fn look(&self, _: &Act) -> Result<Option<Look>, Refusal> {
        Ok(None)
    }

    fn ask(&self, _: &PullRequestRef) {}

    fn moves(&self) -> u64 {
        0
    }
}

impl Acting for World {
    fn before(&self, _: &Act, _: &Doer, pressed: bool) -> Result<Before, ActError> {
        assert!(pressed, "the owner pressed it");
        if let Some(happens) = self.reading.lock().expect("what happens").take() {
            happens();
        }
        Ok(nothing_before(Noon.now().into()))
    }

    fn start(&self, act: &Act, _: &Doer, _: &Before) -> Seen {
        self.started.lock().expect("the starts").push(act.page());
        self.begins.notify_all();
        if let Some(happens) = self.during.lock().expect("what happens").take() {
            happens();
        }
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

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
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
        let mailroom = Mailroom::start(&folder.path().join("messages"), &history, at)
            .expect("a start");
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
        let acts =
            Acts::read(&folder.path().join("none"), false).expect("the owner does each");
        Pressing {
            room: Arc::new(room),
            staff: Arc::new(Crew),
            store: Arc::new(ReadStore::folder(folder.path().join("store"))),
            clock: Arc::new(Noon),
            acts: Arc::new(acts),
            looks: world.clone(),
            requests: world.clone(),
            asked: Asked::default(),
            acting: world.clone(),
            secrets: Arc::new(Password),
            busy: Busy::default(),
            waiting: Waiting::open(folder.path().join(Waiting::FILE)),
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
        let mailroom =
            Mailroom::open(&folder.path().join("messages")).expect("the log reads");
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
        self.world
            .reads
            .lock()
            .expect("the answers")
            .insert(page(item), seen);
    }

    /// The settings say what `item` does, and that it takes no passkey.
    pub(crate) fn is_a_click(&self, item: u32) {
        self.world
            .clicks
            .lock()
            .expect("the clicks")
            .insert(page(item));
    }

    fn stops(&self, item: u32, why: &str) {
        let mut stops = self.world.stops.lock().expect("the stops");
        stops.insert(page(item), why.to_owned());
    }

    /// The press on `items`, each as the owner reads it now.
    pub(crate) fn press(&self, items: &[u32]) -> ListPress {
        let picks = items.iter().map(|&item| Pick {
            item,
            mark: self.mark(item),
        });
        ListPress {
            items: picks.collect(),
        }
    }

    /// Presses `items` as the owner reads them now.
    fn takes(&self, items: &[u32]) {
        let taken = self
            .pressing
            .press_list(&self.press(items), &laptop(), Grade::Full);
        taken.expect("a press");
    }

    /// Runs each list that has not ended as far as it goes.
    fn runs(&self) {
        let open = |mailroom: &Mailroom| -> Vec<u32> {
            let open = mailroom.lists().filter(|kept| !kept.list.is_ended());
            open.map(|kept| kept.list.list).collect()
        };
        for list in self.pressing.room.read(open) {
            self.pressing.run_list(list, || true);
        }
    }

    /// Presses `items` as the owner reads them now, and runs the list as far as it goes.
    fn pressed(&self, items: &[u32]) {
        self.takes(items);
        self.runs();
    }

    /// The list pressed last.
    pub(crate) fn list(&self) -> PressedList {
        let kept = self
            .pressing
            .room
            .read(|mailroom| mailroom.lists().last().cloned());
        kept.expect("a pressed list").list
    }

    /// The manager writes `item` anew, with a button that does `act`.
    fn is_edited(&self, item: u32, act: Act) {
        let edited = AwaitedEdited {
            n: item,
            by: BOSS.to_owned(),
            at: Noon.now().into(),
            what: "Merge what was found since".to_owned(),
            recommend: "yes".parse().expect("an answer"),
            details: warned(),
            button: Some(act),
        };
        let records = vec![Record::AwaitedEdited(edited)];
        self.pressing.room.add(records).expect("the edit");
    }

    /// A member holds what the button of `item` merges.
    fn is_held(&self, item: u32) {
        self.pressing
            .room
            .add(vec![hold(&page(item))])
            .expect("the hold");
    }

    /// The roster's log holds `lines`.
    fn roster(&self, lines: &[&str]) {
        Page::roster_in(self.folder.path(), lines);
    }

    /// The same for the page whose files lie in `folder`.
    pub(crate) fn roster_in(folder: &Path, lines: &[&str]) {
        let staff = folder.join("store").join("staff");
        fs::create_dir_all(&staff).expect("a folder");
        let log: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(staff.join("events.jsonl"), log).expect("the roster");
    }

    /// Where the item stands in the list.
    fn in_list(&self, item: u32) -> Stand {
        self.list()
            .item(item)
            .expect("it is in the list")
            .stand
            .clone()
    }

    fn is_stopped_at(&self, item: u32) -> bool {
        matches!(self.list().stand, ListStand::Stopped { item: here, .. } if here == item)
    }

    /// Where its button stands on the owner's list.
    pub(crate) fn stand(&self, item: u32) -> Stand {
        let read = |mailroom: &Mailroom| mailroom.items().find(|listed| listed.n == item);
        let item = self.pressing.room.read(read).expect("it is on the list");
        let stand = self.pressing.stand(&item).expect("GitHub answers");
        stand.expect("it has a button")
    }

    /// The press on `item` alone, as the owner reads it now.
    pub(crate) fn alone(&self, item: u32) -> Press {
        Press {
            item,
            mark: self.mark(item),
            again: false,
        }
    }

    /// The mark that the button of `item` has now.
    fn mark(&self, item: u32) -> Mark {
        let (Stand::Ready(ready)
        | Stand::Failed {
            next: Some(ready), ..
        }) = self.stand(item)
        else {
            panic!("item {item} can't be pressed: {:?}", self.stand(item));
        };
        ready.mark
    }

    /// The items whose acts were started, in their order.
    pub(crate) fn started(&self) -> Vec<String> {
        self.world.started.lock().expect("the starts").clone()
    }

    /// What the manager was told, oldest first.
    fn told(&self) -> Vec<String> {
        self.pressing.room.texts(BOSS).expect("the log reads")
    }

    /// The manager takes `item` off the list.
    fn leaves(&self, item: u32) {
        let off = AwaitedDone {
            n: item,
            at: Noon.now().into(),
            ending: Ending::Removed(BOSS.to_owned()),
        };
        self.pressing
            .room
            .add(vec![Record::AwaitedDone(off)])
            .expect("the end");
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
    assert!(
        told[0].contains("the laptop")
            && told[0].contains("item 2: Merge part 2\nitem 4: Merge part 4\nitem 3:")
    );
    assert!(told[1].contains("list 1 ended") && told[1].contains(&page(3)));
}

/// The mark and what starts are the button's own act, whatever a look writes into the one it shows. Break: leave the
/// look's act in what is shown.
#[test]
fn a_look_that_writes_into_its_act_changes_no_press() {
    let page = Page::new();
    page.world.writes.store(true, Ordering::SeqCst);
    page.pressed(&[1, 2]);
    assert_eq!(page.started(), pages(&[1, 2]));
    let Stand::Ready(ready) = page.stand(3) else {
        panic!("a button to press");
    };
    assert_eq!(ready.shown.act, merge(3));
    let begun = page.pressing.press(&page.alone(3), &laptop(), Grade::Full);
    begun.expect("a press").finish();
    assert_eq!(page.started(), pages(&[1, 2, 3]));
}

/// Break: compare the marks at each item's turn alone, and the first item merges before the owner hears that the second
/// is another one by now.
#[test]
fn one_button_that_changed_refuses_the_whole_list() {
    let list = Page::new();
    let press = list.press(&[1, 2]);
    list.is_edited(2, merge_at("5d", 2));
    let refused = list.pressing.press_list(&press, &laptop(), Grade::Full);
    assert!(
        matches!(refused, Err(NotPressed::Changed(2))),
        "{refused:?}"
    );
    list.runs();
    assert_eq!((list.started(), list.told()), (Vec::new(), Vec::new()));
}

/// Break: let one list run at a time, and the owner's second press waits for the first; or let an item stand in two, and
/// it runs twice.
#[test]
fn a_second_list_runs_beside_the_first_with_items_of_its_own() {
    let list = Page::new();
    let (mixed, one) = (list.press(&[3, 2]), list.alone(2));
    list.starts(1, runs(false));
    list.pressed(&[1, 2]);
    let again = list.pressing.press_list(&mixed, &laptop(), Grade::Full);
    assert!(matches!(again, Err(NotPressed::InList(2))), "{again:?}");
    assert!(matches!(list.stand(2), Stand::Listed { list: 1 }));
    assert!(matches!(
        list.pressing.press(&one, &laptop(), Grade::Full),
        Err(NotPressed::InList(2))
    ));
    list.pressed(&[3, 4]);
    assert_eq!(list.started(), pages(&[1, 3, 4]));
    assert!(matches!(list.list().stand, ListStand::Ended { .. }));
    list.reads(1, done());
    list.pressing.read_again(signed_in);
    list.runs();
    assert_eq!(list.started(), pages(&[1, 3, 4, 2]));
}

/// Breaks, each in turn: look for no hold at the press, and a held request merges; or look again at an item's turn, and
/// a press that came before the hold is taken back.
#[test]
fn a_hold_refuses_a_list_pressed_after_it_and_stops_none_pressed_before() {
    let list = Page::new();
    let press = list.press(&[1, 2]);
    list.is_held(2);
    let refused = list.pressing.press_list(&press, &laptop(), Grade::Full);
    assert!(
        matches!(refused, Err(NotPressed::OnHold(2, _))),
        "{refused:?}"
    );

    let list = Page::new();
    list.starts(1, runs(false));
    list.pressed(&[1, 2]);
    list.is_held(2);
    list.reads(1, done());
    list.pressing.read_again(signed_in);
    list.runs();
    assert_eq!(list.started(), pages(&[1, 2]));
}

/// Break: take the press on the item a list stopped at for a turn of that list, and it merges past a hold that came
/// before the press.
#[test]
fn a_hold_refuses_the_item_a_list_stopped_at() {
    let list = Page::new();
    list.starts(1, not_done("A check is red."));
    list.pressed(&[1, 2]);
    let next = list.alone(1);
    list.is_held(1);
    let refused = list.pressing.go_on(1, &next, &laptop(), Grade::Full).err();
    assert!(
        matches!(refused, Some(NotPressed::OnHold(1, _))),
        "{refused:?}"
    );
    assert_eq!(list.started(), pages(&[1]));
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
    assert!(
        told[1].contains("stopped at item 1")
            && told[1].contains("failed: A check is red.")
    );

    let refused = list.pressing.go_on(1, &first, &laptop(), Grade::Full).err();
    assert!(
        matches!(refused, Some(NotPressed::NotNow(NotNow::Changed(1)))),
        "{refused:?}"
    );
    let next = list.alone(1);
    list.pressing
        .go_on(1, &next, &laptop(), Grade::Full)
        .expect("a press")
        .finish();
    list.runs();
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
    assert!(
        matches!(list.in_list(1), Stand::Pressed { link: Some(link), .. } if link == RUN)
    );
    list.reads(1, done());
    list.pressing.read_again(signed_in);
    list.runs();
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
    list.pressing.read_again(signed_in);
    list.runs();
    assert!(list.is_stopped_at(1));
    assert_eq!(list.started(), pages(&[1]));
    let told = list.told();
    assert!(
        told.len() == 3 && told[2].contains("failed: It was refused."),
        "{told:?}"
    );
}

/// Break: start each item as it was read at the press, and a merge runs of a commit that its button no longer names.
#[test]
fn an_item_is_read_anew_at_its_turn() {
    let list = Page::new();
    list.takes(&[1, 2, 3, 4]);
    list.is_edited(1, merge_at("5d", 1));
    list.stops(2, "It is closed.");
    list.runs();
    assert!(list.is_stopped_at(1) && matches!(list.in_list(1), Stand::Ready(_)));
    list.pressing.skip(1, 1).expect("it stopped there");
    list.runs();
    assert!(
        list.is_stopped_at(2)
            && matches!(list.in_list(2), Stand::Stopped { why } if why == ["It is closed."])
    );
    list.leaves(3);
    list.pressing.skip(1, 2).expect("it stopped there");
    list.runs();
    assert!(
        list.is_stopped_at(3),
        "an item off the owner's list is not started"
    );
    list.pressing.skip(1, 3).expect("it stopped there");
    list.runs();
    assert_eq!(list.started(), pages(&[4]));
}

/// Break: take every item that left the owner's list for a done one, and a merge of another commit counts as his.
#[test]
fn a_merge_that_somebody_else_did_counts_only_as_the_owner_read_it() {
    let list = Page::new();
    list.takes(&[1, 2, 3]);
    list.leaves(1);
    list.leaves(2);
    list.reads(1, done());
    list.reads(2, not_done("it was merged otherwise"));
    list.runs();
    assert!(matches!(list.in_list(1), Stand::Done { .. }));
    assert!(list.is_stopped_at(2) && matches!(list.in_list(2), Stand::Stopped { .. }));
    assert_eq!(list.started(), pages(&[]));
}

/// Break: keep the list in memory alone, and a restart of the daemon forgets what the owner pressed.
#[test]
fn a_list_goes_on_after_a_restart() {
    let list = Page::new();
    list.takes(&[1, 2]);
    let list = list.restarts();
    list.pressing.read_again(signed_in);
    list.runs();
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
    list.pressing.read_again(signed_in);
    list.runs();
    assert!(list.is_stopped_at(1) && matches!(list.in_list(1), Stand::Unanswered { .. }));
    let press = Press {
        item: 1,
        mark: list.list().item(1).expect("it is in the list").mark.clone(),
        again: true,
    };
    assert!(
        list.pressing
            .go_on(1, &press, &laptop(), Grade::Full)
            .is_err()
    );
    list.pressing.skip(1, 1).expect("it stopped there");
    list.runs();
    assert_eq!(list.started(), pages(&[1, 2]));
}

/// Break: let the end stop nothing, or forget the item that still runs, whose failure then nobody hears of.
#[test]
fn an_ended_list_starts_no_more_and_still_tells_of_what_runs() {
    let list = Page::new();
    list.starts(1, runs(false));
    list.pressed(&[1, 2]);
    list.pressing.end_list(1).expect("it runs");
    list.runs();
    assert!(matches!(
        list.pressing.end_list(1),
        Err(NotPressed::NotNow(NotNow::Ended))
    ));
    list.reads(1, not_done("It was cancelled."));
    list.pressing.read_again(signed_in);
    list.runs();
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
        .press(&list.alone(2), &laptop(), Grade::Full)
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
        .press(&list.alone(3), &laptop(), Grade::Full)
        .expect("a press")
        .finish();
    assert_eq!(
        list.pressing.room.read(|mailroom| mailroom.lists().count()),
        0
    );
}

/// Break: take a step for whichever list there is, and a page left open ends a list its owner never meant.
#[test]
fn a_step_on_an_older_list_leaves_the_one_that_runs() {
    let list = Page::new();
    list.pressed(&[1]);
    list.starts(2, not_done("A check is red."));
    list.pressed(&[2, 3]);
    let press = list.alone(2);
    let ended = |step: Result<(), NotPressed>| {
        matches!(step, Err(NotPressed::NotNow(NotNow::Ended)))
    };
    assert!(ended(list.pressing.end_list(1)));
    assert!(ended(list.pressing.skip(1, 2)));
    assert!(ended(
        list.pressing
            .go_on(1, &press, &laptop(), Grade::Full)
            .map(drop)
    ));
    assert!(list.is_stopped_at(2));
}

/// Breaks: read the stop only when the list is pressed, and the rest of it runs though the owner said stop; ask only for
/// the stop that stands, and one that he lifted before the next turn ends nothing; or count the stop after he let the
/// list go on, and his newer word does nothing.
#[test]
fn a_stop_of_all_work_ends_the_turns_of_a_list_pressed_before_it() {
    for words in [
        &[STOP_AFTER.as_str()][..],
        &[STOP_AFTER.as_str(), GO_ON.as_str()],
    ] {
        let list = Page::new();
        list.starts(1, runs(true));
        list.pressed(&[1, 2, 3]);
        list.roster(words);
        list.reads(1, done());
        list.pressing.read_again(signed_in);
        list.runs();
        assert_eq!(list.started(), pages(&[1]));
        assert!(list.is_stopped_at(2));
        assert!(
            matches!(list.in_list(2), Stand::Stopped { why } if why == ["all work was stopped"])
        );

        let later = Pressing {
            clock: Arc::new(Hour),
            ..list.pressing.clone()
        };
        let begun = later
            .go_on(1, &list.alone(2), &laptop(), Grade::Full)
            .expect("a press");
        begun.finish();
        later.run_list(1, || true);
        assert_eq!(list.started(), pages(&[1, 2, 3]));
    }
}

/// Break: ask for the stop only before GitHub is read, and the item whose turn it was merges after it.
#[test]
fn a_stop_of_all_work_while_github_is_read_starts_nothing_more() {
    let list = Page::new();
    let folder = list.folder.path().to_owned();
    list.world
        .while_read(move || Page::roster_in(&folder, &[&STOP_AFTER]));
    list.pressed(&[1, 2]);
    assert_eq!(list.started(), pages(&[]));
    assert!(list.is_stopped_at(1));
    assert!(
        matches!(list.in_list(1), Stand::Stopped { why } if why == ["all work was stopped"])
    );
}

/// Breaks, each in turn: ask whether the list may run only before GitHub is read, and its next item starts; or stop the
/// list for the no, and it waits for a press where it would go on by itself.
#[test]
fn a_list_that_may_run_no_longer_once_github_is_read_keeps_its_turn() {
    let list = Page::new();
    list.takes(&[1, 2]);
    let may = Arc::new(AtomicBool::new(true));
    let read = Arc::clone(&may);
    list.world
        .while_read(move || read.store(false, Ordering::SeqCst));
    list.pressing.run_list(1, || may.load(Ordering::SeqCst));
    assert_eq!(list.started(), pages(&[]));
    list.runs();
    assert_eq!(list.started(), pages(&[1, 2]));
}

/// Break: stop at any stop of all work, and the owner's press while one stands does nothing.
#[test]
fn a_list_pressed_while_all_work_is_stopped_runs() {
    let list = Page::new();
    list.roster(&[&STOP_BEFORE]);
    list.pressed(&[1, 2]);
    assert_eq!(list.started(), pages(&[1, 2]));
}

/// Break: take a stop that can't be read for none, and the list runs on whatever the owner has said.
#[test]
fn no_item_starts_when_the_stop_of_all_work_cannot_be_read() {
    let list = Page::new();
    list.roster(&["not a line of the roster"]);
    list.pressed(&[1, 2]);
    assert_eq!(list.started(), pages(&[]));
    assert!(list.is_stopped_at(1));
}

/// Break: refuse the line, and a daemon one release back can't open its own log.
#[test]
fn a_list_of_a_later_release_reads_as_none() {
    let line = r#"{"kind":"pressed_list","n":3,"at":"2026-05-04T12:00:00+00:00","kept":{"list":"in another shape"}}"#;
    let read: Record = serde_json::from_str(line).expect("the line reads");
    assert!(
        matches!(
            read,
            Record::PressedList(ListLine {
                n: 3,
                kept: None,
                ..
            })
        ),
        "{read:?}"
    );
}
