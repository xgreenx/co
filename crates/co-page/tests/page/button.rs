//! `page.waits`: what it says of an item's button.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Acts,
    Clock,
    Doer,
    PullRequestRef,
    Refusal,
    Sha,
    daemon::Serves as _,
};
use co_fixtures::github::nothing_before;
use co_github::{
    ActError,
    Acting,
    Before,
    HeldBack,
    MergeMethod,
    Seen,
};
use co_messages::{
    button::{
        Act,
        Grade,
        Press,
        Shown,
        ShownPart,
        fixed::Look,
    },
    door::Browser,
    doubles::NoSecret,
    members::{
        Reach,
        Staff,
    },
    messages::{
        record::{
            Awaited,
            AwaitedEdited,
            PrHold,
            PressSeen,
            Pressed,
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
    queue::HeldPr,
};
use co_page::waits::{
    OnOwner,
    OwnerWaits,
    WaitingItem,
    button::{
        WaitingPress,
        WaitingStand,
    },
};
use co_shown::Line;
use co_store::{
    roster::Directory,
    store::ReadStore,
};
use jiff::Timestamp;

use crate::{
    day::{
        Page,
        at,
    },
    waits::{
        details,
        item,
    },
};

pub(crate) const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";

/// What GitHub tells of each button: what a merge shows beside its own parts, or why it can't be pressed.
pub(crate) enum Told {
    /// It gives no answer.
    Nothing,
    Ready {
        more: Vec<ShownPart>,
        notes: Vec<String>,
    },
    Stopped(Vec<String>),
    /// The merge joins these held requests.
    Held(Vec<HeldPr>),
}

impl Told {
    /// The buttons of the list in `room`, none of whose acts starts; `none` is no file.
    pub(crate) fn pressing(self, room: &Arc<Room>, none: PathBuf) -> Pressing {
        let told = Arc::new(self);
        Pressing {
            room: Arc::clone(room),
            staff: Arc::new(Nobody),
            store: Arc::new(ReadStore::folder(&none)),
            clock: Arc::new(Noon),
            acts: Arc::new(Acts::read(&none, false).expect("the owner does each")),
            looks: Arc::clone(&told) as Arc<dyn Looks>,
            requests: told,
            asked: Asked::default(),
            acting: Arc::new(Nobody),
            secrets: Arc::new(NoSecret),
            busy: Busy::default(),
            waiting: Waiting::open(none),
        }
    }
}

impl Looks for Told {
    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        match self {
            Told::Nothing => Err(Refusal::new("GitHub gave no answer")),
            Told::Ready { more, notes } => {
                let shown = Shown::of(act.clone(), more.clone(), None, notes.clone());
                Ok(Look::Ready(Box::new(shown)))
            }
            Told::Stopped(why) => Ok(Look::Stopped(why.clone())),
            Told::Held(by) => Ok(Look::Held {
                by: by.clone(),
                why: Vec::new(),
            }),
        }
    }

    fn mended(&self, _: &Act) -> Result<Option<Sha>, Refusal> {
        Ok(None)
    }
}

impl KeptRequests for Told {
    fn stood(&self, _: &PullRequestRef) -> Option<Stood> {
        let told = Noon.now();
        Some(Stood {
            since: told,
            read: told,
        })
    }

    fn look(&self, act: &Act) -> Result<Option<Look>, Refusal> {
        Looks::look(self, act).map(Some)
    }

    fn ask(&self, _: &PullRequestRef) {}

    fn moves(&self) -> u64 {
        0
    }
}

/// A clock that stands still.
struct Noon;

impl Clock for Noon {
    fn now(&self) -> Timestamp {
        "2026-12-18T12:00:00Z".parse().expect("a time")
    }
}

/// Starts no act.
struct Nobody;

impl Acting for Nobody {
    fn before(&self, _: &Act, _: &Doer, _: bool) -> Result<Before, ActError> {
        Ok(nothing_before(Noon.now().into()))
    }

    fn start(&self, _: &Act, _: &Doer, _: &Before) -> Seen {
        panic!("nobody presses")
    }

    fn seen(&self, _: &Act, _: &Before, _: Option<&str>) -> Seen {
        panic!("nobody presses")
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }
}

impl Staff for Nobody {
    fn reach(&self) -> Result<Reach, Refusal> {
        let directory = Directory {
            names: BTreeMap::from([("local_lead".to_owned(), "lead-1".to_owned())]),
            ..Directory::default()
        };
        Ok(Reach {
            directory: Arc::new(directory),
        })
    }
}

/// Item 1, whose button gives an approval.
pub(crate) fn button() -> Awaited {
    let act = Act::Approve {
        pr: "https://github.com/acme/shop/pull/9"
            .parse()
            .expect("a pull request"),
        head: HEAD.parse().expect("a commit"),
    };
    Awaited {
        button: Some(act),
        ..item(1, "Approve the shop")
    }
}

/// What the page says where GitHub tells `told` of the button.
fn waits(told: Told) -> OnOwner {
    Page::open().waits_with(vec![button().into()], Some(told))
}

/// The list of what waits, once GitHub was read.
trait ReadsFirst {
    /// Item 1 as the page gets it once GitHub was read.
    fn read_first(&self) -> WaitingItem;
}

impl ReadsFirst for OwnerWaits {
    fn read_first(&self) -> WaitingItem {
        self.buttons.as_ref().expect("buttons").read_due();
        let mut waits = self.serve(()).expect("an answer");
        assert_eq!(waits.items.len(), 1, "{waits:?}");
        waits.items.remove(0)
    }
}

/// Where the button of the one item stands.
fn stand(told: Told) -> WaitingStand {
    let waits = waits(told);
    let [item] = waits.items.as_slice() else {
        panic!("one item: {waits:?}");
    };
    item.stand.clone().expect("a button")
}

/// An approval that shows `more` and `notes`.
pub(crate) fn ready(more: &[(&str, &str)], notes: &[&str]) -> Told {
    Told::Ready {
        more: more
            .iter()
            .map(|(name, text)| ShownPart::new(*name, text))
            .collect(),
        notes: notes.iter().map(|note| (*note).to_owned()).collect(),
    }
}

fn texts<'l>(lines: impl IntoIterator<Item = &'l Line>) -> Vec<&'l str> {
    lines.into_iter().map(Line::as_str).collect()
}

/// Break: leave out a fact or a note, and the owner presses what the page never said.
#[test]
fn a_button_says_all_that_its_press_does() {
    let told = ready(
        &[("Opened by", "ada"), ("Text", "")],
        &["No approval counts for this version yet."],
    );
    let WaitingStand::Ready(WaitingPress { shown, .. }) = stand(told) else {
        panic!("it can be pressed");
    };
    assert_eq!(shown.words.as_str(), "Approve");
    let facts: Vec<(&str, &str)> = shown
        .facts
        .iter()
        .map(|fact| (fact.name.as_str(), fact.text.as_str()))
        .collect();
    assert_eq!(
        facts,
        [
            ("Pull request", "https://github.com/acme/shop/pull/9"),
            ("Commit", HEAD),
            ("Opened by", "ada"),
            ("Text", "empty"),
            (
                "What it does",
                "We have no description of what this does. Ask before you press."
            ),
        ]
    );
    assert_eq!(
        texts(&shown.notes),
        ["No approval counts for this version yet."]
    );
}

/// Break: shorten a text of a button as the page shortens others, and the mark says that the owner read its end.
#[test]
fn no_text_of_a_button_is_shortened() {
    let text = "Sunday deliveries. ".repeat(50);
    let WaitingStand::Ready(WaitingPress { shown, .. }) =
        stand(ready(&[("Text", &text)], &[&text]))
    else {
        panic!("it can be pressed");
    };
    let facts = shown
        .facts
        .iter()
        .filter(|fact| fact.name.as_str() == "Text");
    let facts: Vec<&str> = facts.map(|fact| fact.text.as_str()).collect();
    assert_eq!(facts.join(" "), text.trim_end());
    assert_eq!(texts(&shown.notes).join(" "), text.trim_end());
}

/// The press of `button` at item 1, which failed for `why`.
fn failed(button: Option<Act>, why: &str) -> [Record; 2] {
    let before = nothing_before(at(2));
    let pressed = Pressed {
        n: 1,
        at: at(2),
        browser: "the laptop".to_owned(),
        button,
        step: 0,
        head: None,
        before,
    };
    let seen = PressSeen {
        n: 1,
        at: at(3),
        seen: Seen::NotDone {
            why: why.to_owned(),
        },
    };
    [Record::Pressed(pressed), Record::PressSeen(seen)]
}

/// Break: leave out when the last press failed, and an item chosen with others looks as if it was never pressed.
#[test]
fn a_button_whose_press_failed_says_when() {
    let mut records = vec![button().into()];
    records.extend(failed(button().button, "A rule holds it back."));
    let waits = Page::open().waits_with(records, Some(ready(&[], &[])));
    let Some(WaitingStand::Failed {
        next: Some(next), ..
    }) = &waits.items[0].stand
    else {
        panic!("it failed and can be pressed: {waits:?}");
    };
    assert_eq!(next.shown.failed, Some(at(3)));
}

/// Break: judge the item's own words alone, and what GitHub says of its button names what the page never shows.
#[test]
fn a_button_that_names_what_stays_out_takes_its_item_out() {
    for told in [
        ready(&[("Title", "Prices of T-0008")], &[]),
        ready(&[], &["T-0008 asked for changes."]),
        Told::Stopped(vec!["T-0008 is not merged.".to_owned()]),
    ] {
        let waits = waits(told);
        assert_eq!((waits.items.len(), waits.hidden), (0, 1));
    }
}

/// Break: hold the item for a note that may not leave, and a colleague's comment takes a merge off the owner's list.
#[test]
fn a_comment_that_may_not_leave_has_words_in_its_place() {
    let by = "- ada at 2026-12-18T11:00:00+00:00, https://github.com/acme/shop/pull/9#issuecomment-7";
    let note = format!(
        "open points:\n{by}\n  > @bob please look at the second file\n{by}\n  > Which till?"
    );
    let WaitingStand::Ready(WaitingPress { shown, .. }) = stand(ready(&[], &[&note]))
    else {
        panic!("it can be pressed");
    };
    let elsewhere = "Some text is hidden here. Read it on GitHub.";
    assert_eq!(
        texts(&shown.notes),
        ["open points:", by, elsewhere, by, "> Which till?"]
    );

    let secret = format!("Use npm_{}\nand the rest of it", "a1B2c3D4e5F6".repeat(3));
    let WaitingStand::Ready(WaitingPress { shown, .. }) = stand(ready(&[], &[&secret]))
    else {
        panic!("it can be pressed");
    };
    assert_eq!(texts(&shown.notes), [elsewhere]);
}

/// Break: leave out the fact alone, and the owner presses what the page never said; hold the item, and it is gone.
#[test]
fn a_part_that_may_not_leave_stops_the_button_alone() {
    let stopped = stand(ready(&[("Text", "Sunday deliveries by @bob")], &[]));
    let WaitingStand::Stopped { why } = stopped else {
        panic!("a part of it is not shown: {stopped:?}");
    };
    assert_eq!(
        texts(&why),
        ["Something is hidden here, so you can't press it here. Do it on GitHub."]
    );
}

/// Breaks, each in turn: keep the button back until GitHub answers, and the owner has nothing to press while it is
/// silent; or say that GitHub told of it, and its first answer looks like a change.
#[test]
fn a_button_stands_before_github_says_anything_and_an_item_without_one_has_none() {
    let waits = Page::open().waits_with(
        vec![button().into(), item(2, "Pick a name").into()],
        Some(Told::Nothing),
    );
    let [Some(WaitingStand::Ready(unread)), None] =
        [&waits.items[0].stand, &waits.items[1].stand]
    else {
        panic!("the first alone has a button: {waits:?}");
    };
    assert!(waits.items[0].unread, "{waits:?}");
    assert!(!waits.items[1].unread, "{waits:?}");
    assert_eq!(
        texts(&unread.shown.notes),
        ["We are still checking this with GitHub. If you press now, we check first."]
    );
    let WaitingStand::Ready(read) = stand(ready(&[], &[])) else {
        panic!("it can be pressed");
    };
    assert_eq!(unread.mark, read.mark);

    let why = |stand: WaitingStand| match stand {
        WaitingStand::Stopped { why } => texts(&why).join(" "),
        stand => panic!("it can't be pressed: {stand:?}"),
    };
    let told = Told::Stopped(vec![
        "A check is red.".to_owned(),
        "A review is owed.".to_owned(),
    ]);
    assert_eq!(why(stand(told)), "A check is red. A review is owed.");
}

/// Breaks, each in turn: show a hold as any other stop, and the owner can't tell that a member waits with it, nor who;
/// leave out the last press that failed; or show its reason unjudged.
#[test]
fn a_held_merge_says_who_holds_it_and_why_apart_from_what_else_stops_it() {
    let pr = "https://github.com/acme/shop/pull/9";
    let merge = Act::Merge {
        pr: pr.parse().expect("a pull request"),
        head: HEAD.parse().expect("a commit"),
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves: false,
    };
    let stands = |told: Told, past: Vec<Record>| {
        let item = Awaited {
            button: Some(merge.clone()),
            ..item(1, "Merge the shop")
        };
        let hold = PrHold {
            pr: pr.parse().expect("a pull request"),
            by: "local_lead".to_owned(),
            at: at(3),
            reason: "The index is missing.".to_owned(),
            finder: None,
        };
        let mut records = vec![item.into()];
        records.extend(past);
        records.push(Record::PrHeld(hold));
        let waits = Page::open().waits_with(records, Some(told));
        waits.items.first().and_then(|item| item.stand.clone())
    };
    let held = |told: Told| match stands(told, Vec::new()) {
        Some(WaitingStand::Held {
            by,
            why,
            failed: None,
        }) => {
            let by = by.iter().map(|hold| {
                let part = hold.part.as_ref().map(Line::to_string);
                (
                    part,
                    hold.by.to_string(),
                    hold.since,
                    texts(&hold.reason).join(" "),
                )
            });
            (by.collect::<Vec<_>>(), texts(&why).join(" "))
        }
        stand => panic!("it is held: {stand:?}"),
    };
    let own = (
        None,
        "lead-1".to_owned(),
        at(3),
        "The index is missing.".to_owned(),
    );
    let by = vec![own.clone()];
    assert_eq!(held(ready(&[], &[])), (by.clone(), String::new()));
    let red = Told::Stopped(vec!["A check is red.".to_owned()]);
    assert_eq!(held(red), (by, "A check is red.".to_owned()));
    let part = "https://github.com/acme/shop/pull/8";
    let joined = HeldPr {
        pr: part.parse().expect("a pull request"),
        by: "dev-1".to_owned(),
        at: at(4),
        reason: "It drops a column.".to_owned(),
        finder: None,
    };
    let other = (
        Some(part.to_owned()),
        "dev-1".to_owned(),
        at(4),
        "It drops a column.".to_owned(),
    );
    assert_eq!(held(Told::Held(vec![joined])).0, [own, other]);

    let past = |why: &str| failed(Some(merge.clone()), why).to_vec();
    let last = |why: &str| match stands(ready(&[], &[]), past(why)) {
        Some(WaitingStand::Held {
            failed: Some(last), ..
        }) => (last.at, last.why.to_string()),
        stand => panic!("its last press failed: {stand:?}"),
    };
    assert_eq!(
        last("The branch moved."),
        (at(3), "The branch moved.".to_owned())
    );
    assert_eq!(
        last("Ask @bob."),
        (
            at(3),
            "Some text is hidden here. Read it on GitHub.".to_owned()
        )
    );
    assert_eq!(stands(ready(&[], &[]), past("T-0008 is not merged.")), None);
}

/// Break: show the start of a long name alone, and the owner presses for a file he can't tell from another; stop the
/// button for it, and he can't press at all.
#[test]
fn a_long_name_goes_on_in_lines_of_its_own() {
    let name = "File ".to_owned() + &"a very long name ".repeat(60);
    let WaitingStand::Ready(WaitingPress { shown, .. }) =
        stand(ready(&[(&name, "5f1c")], &[]))
    else {
        panic!("it can be pressed");
    };
    let named = |wanted: &str| {
        let facts = shown
            .facts
            .iter()
            .filter(|fact| fact.name.as_str() == wanted);
        facts.map(|fact| fact.text.to_string()).collect::<Vec<_>>()
    };
    let lines = named("A long name");
    assert!(lines.len() > 1, "{lines:?}");
    assert_eq!(lines.join(" "), name.trim_end());
    assert_eq!(named("What has it"), ["5f1c"]);
}

/// Break: send another mark than a press or an answer is checked against, or keep the one of the words before.
#[test]
fn the_marks_the_page_gets_are_those_an_answer_and_a_press_need() {
    let page = Page::open();
    let route = page.owner_waits(vec![button().into()], Some(ready(&[], &[])));
    let pressing = ready(&[], &[]).pressing(&route.room, page.home.path().join("none"));
    let press = |item: &WaitingItem| match &item.stand {
        Some(WaitingStand::Ready(WaitingPress { mark, .. })) => Press {
            item: item.n,
            mark: mark.clone(),
            again: false,
        },
        stand => panic!("it can be pressed: {stand:?}"),
    };
    let listed = || {
        let item = route.room.read(|room| room.items().next());
        item.expect("the item").mark().expect("a mark")
    };
    let first = route.read_first();
    assert_eq!(first.mark, listed());

    let edited = AwaitedEdited {
        n: 1,
        by: "local_manager".to_owned(),
        at: at(2),
        what: "Approve the shop and its till".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        details: details("Close it again."),
        button: button().button,
    };
    route
        .room
        .add(vec![Record::AwaitedEdited(edited)])
        .expect("the edit");
    let anew = route.read_first();
    assert_ne!(anew.mark, first.mark);
    assert_eq!(anew.mark, listed());
    assert_eq!(
        press(&anew).mark,
        press(&first).mark,
        "its button does the same"
    );

    let other = Press {
        mark: anew.mark.clone(),
        ..press(&anew)
    };
    let laptop = Browser {
        name: "the laptop".parse().expect("a name"),
        since: at(0),
    };
    let refused = pressing.press(&other, &laptop, Grade::Full);
    assert!(
        matches!(refused, Err(NotPressed::Changed(1))),
        "{:?}",
        refused.err()
    );
    let taken = pressing.press(&press(&anew), &laptop, Grade::Full);
    assert!(taken.is_ok(), "{:?}", taken.err());
}
