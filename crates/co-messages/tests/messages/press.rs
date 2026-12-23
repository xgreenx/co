//! A press on a button of the owner's list: what it checks, what stands in the log before its act starts, and what is
//! told of its end.

use std::sync::{Arc, Mutex};

use co_core::details::Details;
use co_core::{Acts, Clock, Doer, Refusal};
use co_github::{Act, ActError, Acting, Before, MergeMethod, Seen};
use co_messages::awaited::Item;
use co_messages::button::fixed::Look;
use co_messages::button::{Press, Ready, Shown, Stand};
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::record::{Awaited, AwaitedDone, AwaitedEdited, AwaitedLater, Ending, PressSeen, Record};
use co_messages::messages::room::Room;
use co_messages::msg::press::{Busy, Looks, NotPressed, Pressing};
use co_messages::send::Secrets;
use co_store::store::Store;
use jiff::{SignedDuration, Timestamp};
use tempfile::TempDir;

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const PR: &str = "https://github.com/acme/site/pull/12";
const RUN: &str = "https://github.com/acme/site/actions/runs/7";
const BROWSER: &str = "the laptop";
const BOSS: &str = "local_boss";

/// The merge of the pull request, with the owner's approval first or without.
fn merge(approves: bool) -> Act {
    Act::Merge {
        pr: PR.parse().expect("a pull request"),
        head: HEAD.parse().expect("a commit"),
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves,
    }
}

/// Its approval alone.
fn approval() -> Act {
    merge(true).steps().remove(0)
}

fn done() -> Seen {
    Seen::Done { link: None, by: None }
}

fn runs() -> Seen {
    Seen::Runs {
        link: RUN.to_owned(),
        waits: false,
    }
}

fn not_done(why: &str) -> Seen {
    Seen::NotDone { why: why.to_owned() }
}

/// The details of an item whose manager advises against it.
pub fn warned() -> Details {
    Details {
        task: None,
        step: "waits".to_owned(),
        why: "A problem was found.".to_owned(),
        act: vec!["Answer.".to_owned()],
        because: "It breaks the shop.".to_owned(),
        choices: Vec::new(),
        takes: "a minute".to_owned(),
        by: None,
        undo: "Merge it later.".to_owned(),
        holds: Vec::new(),
    }
}

/// A clock that stands still.
pub struct Noon;

impl Clock for Noon {
    fn now(&self) -> Timestamp {
        "2026-05-04T12:00:00Z".parse().expect("a time")
    }
}

/// A text with the word `password` holds a credential.
pub struct Password;

impl Secrets for Password {
    fn secret(&self, text: &str) -> Option<String> {
        text.contains("password").then(|| "pass…".to_owned())
    }
}

/// GitHub and the doers: what stops an act, what each start and each later read shows, and what was asked of them.
#[derive(Default)]
struct World {
    stops: Mutex<Vec<String>>,
    stops_next: Mutex<Vec<String>>,
    notes: Mutex<Vec<String>>,
    again: Mutex<Option<String>>,
    starts: Mutex<Vec<Seen>>,
    reads: Mutex<Vec<Seen>>,
    started: Mutex<Vec<(Act, bool)>>,
    room: Mutex<Option<Arc<Room>>>,
}

impl World {
    fn shown(&self, act: &Act, stops: &Mutex<Vec<String>>) -> Look {
        let stops = stops.lock().expect("the stops").clone();
        match stops.is_empty() {
            true => {
                let again = self.again.lock().expect("the question").clone();
                let notes = self.notes.lock().expect("the notes").clone();
                Look::Ready(Box::new(Shown::of(act.clone(), Vec::new(), notes, again)))
            }
            false => Look::Stopped(stops),
        }
    }
}

impl Looks for World {
    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        Ok(self.shown(act, &self.stops))
    }

    fn after_a_step(&self, act: &Act) -> Result<Look, Refusal> {
        Ok(self.shown(act, &self.stops_next))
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
        let room = self.room.lock().expect("the room").clone().expect("the room");
        let written = room.read(|mailroom| mailroom.open_presses().any(|press| press.act().as_ref() == Some(act)));
        self.started.lock().expect("the starts").push((act.clone(), written));
        self.starts.lock().expect("the answers").remove(0)
    }

    fn seen(&self, _: &Act, _: &Before, _: Option<&str>) -> Seen {
        self.reads.lock().expect("the answers").remove(0)
    }
}

/// A company whose owner's list holds item 1 with a button.
struct Page {
    world: Arc<World>,
    pressing: Pressing,
    _folder: TempDir,
}

impl Page {
    /// The page whose button does `act`; each start shows the next of `starts`.
    fn with(act: Act, starts: Vec<Seen>) -> Page {
        let folder = tempfile::tempdir().expect("a folder");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let at = Noon.now().into();
        let mailroom = Mailroom::start(&folder.path().join("messages"), &history, at).expect("a start");
        let room = Arc::new(Room::of(mailroom));
        let item = Awaited {
            n: 1,
            by: BOSS.to_owned(),
            at,
            what: "Merge the new shop".to_owned(),
            recommend: "yes".parse().expect("an answer"),
            link: Some(PR.parse().expect("a pull request")),
            run: None,
            details: None,
            button: Some(act),
        };
        room.add(vec![Record::from(item)]).expect("the item");
        let world = Arc::new(World {
            starts: Mutex::new(starts),
            room: Mutex::new(Some(room.clone())),
            ..World::default()
        });
        let acts = Acts::read(&folder.path().join("none"), false).expect("the owner does each");
        let pressing = Pressing {
            room,
            store: Arc::new(Store::folder(folder.path().join("store"))),
            clock: Arc::new(Noon),
            acts: Arc::new(acts),
            looks: world.clone(),
            acting: world.clone(),
            secrets: Arc::new(Password),
            busy: Busy::default(),
        };
        Page {
            world,
            pressing,
            _folder: folder,
        }
    }

    fn item(&self) -> Option<Item> {
        self.pressing
            .room
            .read(|mailroom| mailroom.awaited_items().next().map(Item::from))
    }

    fn stand(&self) -> Stand {
        let item = self.item().expect("the item is on the list");
        let stand = self.pressing.stand(&item).expect("GitHub answers");
        stand.expect("it has a button")
    }

    /// The press on what the owner reads now.
    fn read(&self) -> Press {
        match self.stand() {
            Stand::Ready(Ready { mark, .. })
            | Stand::Failed {
                next: Some(Ready { mark, .. }),
                ..
            } => Press {
                item: 1,
                mark,
                again: false,
            },
            stand => panic!("it can't be pressed: {stand:?}"),
        }
    }

    /// The manager writes the item anew.
    fn is_edited(&self) {
        let edited = AwaitedEdited {
            n: 1,
            by: BOSS.to_owned(),
            at: Noon.now().into(),
            what: "Don't merge: a problem was found".to_owned(),
            recommend: "no".parse().expect("an answer"),
            details: warned(),
            button: Some(merge(false)),
        };
        let records = vec![Record::AwaitedEdited(edited)];
        self.pressing.room.add(records).expect("the edit");
    }

    /// The owner puts the item off for `hours`; none takes it back.
    fn is_put_off(&self, hours: Option<i64>) {
        let now = Noon.now();
        let later = AwaitedLater {
            n: 1,
            at: now.into(),
            until: hours.map(|hours| (now + SignedDuration::from_hours(hours)).into()),
            word: "W-0001".parse().expect("a word's number"),
        };
        let records = vec![Record::AwaitedLater(later)];
        self.pressing.room.add(records).expect("the time");
    }

    /// What the owner reads from now on, besides the act.
    fn reads(&self, notes: &[&str]) {
        *self.world.notes.lock().expect("the notes") = notes.iter().map(|note| (*note).to_owned()).collect();
    }

    /// The approval is given, and the merge was not started for `why`; the button takes another press.
    fn stops_at_the_merge(&self, why: &str) {
        assert_eq!(self.started(), [(approval(), true)]);
        let stand = self.stand();
        let Stand::Failed {
            why: said,
            next: Some(_),
            ..
        } = &stand
        else {
            panic!("{stand:?}");
        };
        assert!(said.contains("The approval is given") && said.contains(why), "{said}");
    }

    /// Why `press` starts nothing.
    fn refused(&self, press: &Press) -> NotPressed {
        match self.pressing.press(press, BROWSER) {
            Err(why) => why,
            Ok(_) => panic!("the press was taken"),
        }
    }

    /// Presses what the owner reads now, and lets the act run to its answer.
    fn press(&self) {
        self.pressing.press(&self.read(), BROWSER).expect("a press").finish();
    }

    /// What was started, each with whether it stood in the log by then.
    fn started(&self) -> Vec<(Act, bool)> {
        self.world.started.lock().expect("the starts").clone()
    }

    /// What the manager was told, oldest first.
    fn told(&self) -> Vec<String> {
        let written = self.pressing.room.read(Mailroom::written);
        let messages = written.messages(BOSS).expect("the log reads");
        messages.into_iter().map(|message| message.text).collect()
    }
}

/// Break: write the press down after the start, and a stop of the daemon in between leaves no trace of an act that ran.
#[test]
fn a_press_stands_in_the_log_before_its_act_starts() {
    let page = Page::with(merge(false), vec![done()]);
    page.press();
    assert_eq!(page.started(), [(merge(false), true)]);
    assert_eq!(page.item(), None);
    let told = page.told();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[0].contains("pressed the button of item 1 in the laptop: Merge the new shop"),
        "{told:?}"
    );
    assert!(
        told[1].contains(&format!("Done by the owner's press: {PR}")),
        "{told:?}"
    );
}

/// Break: compare the mark of the act alone, and a press on the old page merges what the manager has warned of since.
#[test]
fn a_press_on_what_has_changed_starts_nothing() {
    let page = Page::with(merge(false), Vec::new());
    let old = page.read();
    page.is_edited();
    assert!(matches!(page.refused(&old), NotPressed::Changed(1)));

    *page.world.again.lock().expect("the question") = Some("Customers use it. Merge?".to_owned());
    assert!(matches!(page.refused(&page.read()), NotPressed::Asks(1)));
    *page.world.stops.lock().expect("the stops") = vec!["It is a draft.".to_owned()];
    assert!(matches!(page.refused(&old), NotPressed::Stopped(1, why) if why == "It is a draft."));
    assert_eq!((page.started(), page.told()), (Vec::new(), Vec::new()));
}

/// Break: press an item without a look at whether it waits, and what the owner put off runs all the same.
#[test]
fn an_item_put_off_takes_no_press_until_it_is_taken_back() {
    let page = Page::with(merge(false), vec![done()]);
    let press = page.read();
    page.is_put_off(Some(2));
    let refused = page.refused(&press);
    assert_eq!(refused.to_string(), "item 1 is put off: take it back first");
    let listed = page.pressing.read_list(&[1]).expect_err("a list of it");
    assert_eq!(listed.to_string(), refused.to_string());
    assert_eq!(page.started(), []);

    page.is_put_off(None);
    page.press();
    assert_eq!(page.started(), [(merge(false), true)]);
}

/// The second press carries another mark, as one of a page that has read more since. Break: judge a press by its mark
/// before asking whether the act runs, and two presses start it twice.
#[test]
fn two_presses_start_an_act_once() {
    let page = Page::with(merge(false), vec![runs()]);
    *page.world.again.lock().expect("the question") = Some("Customers use it. Merge?".to_owned());
    let other = Press {
        again: true,
        ..page.read()
    };
    *page.world.again.lock().expect("the question") = None;
    let press = page.read();
    assert_ne!(press.mark, other.mark);

    let begun = page.pressing.press(&press, BROWSER).expect("a press");
    *page.world.again.lock().expect("the question") = Some("Customers use it. Merge?".to_owned());
    for second in [&press, &other] {
        assert!(matches!(page.refused(second), NotPressed::Already(1)));
    }
    begun.finish();
    for second in [&press, &other] {
        assert!(matches!(page.refused(second), NotPressed::Already(1)));
    }
    assert!(matches!(page.stand(), Stand::Pressed { link: Some(link), .. } if link == RUN));
    assert_eq!(page.started().len(), 1);
}

/// The daemon stops between the log and the start's answer. Break: start again what stands in the log without an end.
#[test]
fn after_a_stop_the_act_is_read_and_never_started_again() {
    let page = Page::with(merge(false), Vec::new());
    drop(page.pressing.press(&page.read(), BROWSER).expect("a press"));
    *page.world.reads.lock().expect("the answers") = vec![runs(), not_done("It was closed.")];
    page.pressing.read_again();
    assert!(matches!(page.stand(), Stand::Pressed { link: Some(link), .. } if link == RUN));
    page.pressing.read_again();
    assert!(matches!(page.stand(), Stand::Failed { why, next: Some(_), .. } if why == "It was closed."));
    page.pressing.read_again();
    assert_eq!(page.started(), []);
    assert!(page.told()[1].contains("press on item 1 failed: It was closed."));
}

/// Break: leave the press open once the approval is read as done, and its item takes no press until more news comes.
#[test]
fn a_stop_after_the_approval_leaves_the_merge_to_the_next_press() {
    let page = Page::with(merge(true), Vec::new());
    drop(page.pressing.press(&page.read(), BROWSER).expect("a press"));
    *page.world.reads.lock().expect("the answers") = vec![done()];
    page.pressing.read_again();
    assert!(matches!(page.stand(), Stand::Failed { why, next: Some(_), .. } if why.contains("The approval is given")));
    assert_eq!(page.started(), []);
}

/// Break: read nothing again between the two, and a merge goes out past what stops it by then.
#[test]
fn a_merge_after_an_approval_is_a_step_of_its_own() {
    let page = Page::with(merge(true), vec![done(), done()]);
    page.reads(&["A check runs."]);
    page.press();
    assert_eq!(page.started(), [(approval(), true), (merge(false), true)]);
    assert_eq!(page.item(), None);

    let page = Page::with(merge(true), vec![done()]);
    *page.world.stops_next.lock().expect("the stops") = vec!["It was closed.".to_owned()];
    page.press();
    page.stops_at_the_merge("It was closed.");
}

/// A red check stops no merge by itself: it is read before the press. Break: go on wherever nothing stops the merge, and
/// it goes out past a check that failed after the owner read that all is well.
#[test]
fn what_the_owner_has_not_read_stops_the_merge_after_an_approval() {
    let page = Page::with(merge(true), vec![done()]);
    page.reads(&["A check runs."]);
    let press = page.read();
    let begun = page.pressing.press(&press, BROWSER).expect("a press");
    page.reads(&["A check runs.", "The check `test` failed."]);
    begun.finish();
    page.stops_at_the_merge("The check `test` failed.");
    let told = page.told();
    assert!(
        told[1].contains("The approval is given") && told[1].contains("The check `test` failed."),
        "{told:?}"
    );

    let page = Page::with(merge(true), vec![done()]);
    let begun = page.pressing.press(&page.read(), BROWSER).expect("a press");
    *page.world.again.lock().expect("the question") = Some("Customers use it. Merge?".to_owned());
    begun.finish();
    page.stops_at_the_merge("Customers use it. Merge?");
}

/// Break: compare the item before the first step alone, and the merge goes out past a manager's "not yet"; or look for
/// whom to tell on the list alone, and nobody hears why it did not start.
#[test]
fn an_item_changed_or_taken_off_after_the_approval_stops_the_merge() {
    let page = Page::with(merge(true), vec![done()]);
    let begun = page.pressing.press(&page.read(), BROWSER).expect("a press");
    page.is_edited();
    begun.finish();
    page.stops_at_the_merge("item 1 has changed");
    assert!(page.told()[1].contains("item 1 has changed"), "{:?}", page.told());

    let page = Page::with(merge(true), vec![done()]);
    let begun = page.pressing.press(&page.read(), BROWSER).expect("a press");
    let done = AwaitedDone {
        n: 1,
        at: Noon.now().into(),
        ending: Ending::Removed(BOSS.to_owned()),
    };
    page.pressing.room.add(vec![Record::AwaitedDone(done)]).expect("a log");
    begun.finish();
    assert_eq!(page.started(), [(approval(), true)]);
    assert!(page.told()[1].contains("The approval is given"), "{:?}", page.told());
    assert_eq!(page.pressing.room.read(|mailroom| mailroom.open_presses().count()), 0);
}

/// GitHub tells of the approval while the merge is still to come. Break: take the item off then, and nobody hears that
/// the merge failed.
#[test]
fn an_approval_leaves_the_item_whose_button_merges() {
    let approved = |button: Act| {
        let page = Page::with(button, Vec::new());
        let pr = PR.parse().expect("a pull request");
        let ending = Ending::Approved("ada".to_owned());
        let room = &page.pressing.room;
        room.end_items(&pr, &ending, Noon.now().into()).expect("a log");
        page.item().is_some()
    };
    assert!(approved(merge(true)));
    assert!(!approved(approval()));
}

/// Break: press again what nobody can tell the end of, or forget it once the item is written anew, and it may be done
/// twice.
#[test]
fn an_act_nobody_can_tell_the_end_of_takes_no_press() {
    let lost = Seen::Unknown {
        why: "GitHub did not answer; password=abc".to_owned(),
        until: None,
    };
    let page = Page::with(merge(false), vec![lost]);
    let press = page.read();
    page.press();
    assert!(matches!(page.stand(), Stand::Unanswered { link, .. } if link == PR));
    assert!(matches!(page.refused(&press), NotPressed::Already(1)));
    page.is_edited();
    assert!(matches!(page.stand(), Stand::Unanswered { .. }));
    let told = page.told();
    assert!(told[1].contains("Nobody can tell"), "{told:?}");
    assert!(!told[1].contains("password=abc"), "{told:?}");
}

/// Break: refuse the line, and the log of a later version does not start here.
#[test]
fn an_end_of_an_unknown_kind_reads_as_one_nobody_can_tell() {
    let read = |seen: &str| -> Seen {
        let line = format!(r#"{{"n": 1, "at": "2026-05-04T12:00:00+00:00", "seen": {seen}}}"#);
        serde_json::from_str::<PressSeen>(&line).expect("the line reads").seen
    };
    assert_eq!(read(&serde_json::to_string(&runs()).expect("its JSON")), runs());
    assert!(matches!(
        read(r#"{"is": "queued", "place": 3}"#),
        Seen::Unknown { until: None, .. }
    ));
}
