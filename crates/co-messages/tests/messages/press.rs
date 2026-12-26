//! A press on a button of the owner's list: what it checks, what stands in the log before its act starts, and what is
//! told of its end.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    Acts,
    Clock,
    Doer,
    PullRequestRef,
    Refusal,
    Sha,
    TaskId,
    details::Details,
};
use co_fixtures::github::nothing_before;
use co_github::{
    Act,
    ActError,
    Acting,
    Before,
    HeldBack,
    MergeMethod,
    RequiredChecks,
    Rules,
    Seen,
    WaitsOn,
};
use co_messages::{
    awaited::Item,
    button::{
        Grade,
        LastFailure,
        Press,
        Ready,
        Shown,
        Stand,
        fixed::Look,
    },
    doubles::Password,
    members::{
        Reach,
        Staff,
    },
    messages::{
        ended::EndedBy,
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            Awaited,
            AwaitedDone,
            AwaitedEdited,
            AwaitedRunDone,
            Ending,
            PrHold,
            PrUnhold,
            PressSeen,
            Record,
            RunEnding,
        },
        room::{
            Mending,
            Room,
        },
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
use co_store::{
    roster::Directory,
    store::ReadStore,
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::press_list::{
    GO_ON,
    Page as ListPage,
    STOP_AFTER,
    laptop,
    signed_in,
};

pub(crate) const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const LATER: &str = "5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d";
pub(crate) const PR: &str = "https://github.com/acme/site/pull/12";
pub(crate) const PART: &str = "https://github.com/acme/site/pull/11";
const RUN: &str = "https://github.com/acme/site/actions/runs/7";
pub(crate) const BOSS: &str = "local_boss";

/// The merge of the pull request, with the owner's approval first or without.
pub(crate) fn merge(approves: bool) -> Act {
    merge_at(HEAD, approves)
}

/// [`merge`] at the commit `head`.
fn merge_at(head: &str, approves: bool) -> Act {
    Act::Merge {
        pr: PR.parse().expect("a pull request"),
        head: head.parse().expect("a commit"),
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves,
    }
}

/// Its approval alone.
fn approval() -> Act {
    merge(true).steps().remove(0)
}

pub(crate) fn done() -> Seen {
    Seen::Done {
        link: None,
        by: None,
    }
}

pub(crate) fn runs() -> Seen {
    Seen::Runs {
        link: RUN.to_owned(),
        waits: false,
    }
}

pub(crate) fn not_done(why: &str) -> Seen {
    Seen::NotDone {
        why: why.to_owned(),
    }
}

/// The details of an item whose manager advises against it.
pub(crate) fn warned() -> Details {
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
        his: None,
    }
}

/// The hold of `pr` by the member the staff calls `lead-1`.
pub(crate) fn hold(pr: &str) -> Record {
    Record::PrHeld(PrHold {
        pr: pr.parse().expect("a pull request"),
        by: "local_lead".to_owned(),
        at: Noon.now().into(),
        reason: "The index is missing.".to_owned(),
        finder: None,
    })
}

/// The end of [`hold`] on `pr`.
pub(crate) fn lifted(pr: &str) -> Record {
    Record::PrUnheld(PrUnhold {
        pr: pr.parse().expect("a pull request"),
        holder: "local_lead".to_owned(),
        by: "local_lead".to_owned(),
        at: Noon.now().into(),
        finder: None,
        yes: None,
    })
}

/// A company of one team lead beside the manager.
pub(crate) struct Crew;

impl Staff for Crew {
    fn reach(&self) -> Result<Reach, Refusal> {
        let directory = Directory {
            names: BTreeMap::from([("local_lead".to_owned(), "lead-1".to_owned())]),
            roles: BTreeMap::from([(
                "manager".to_owned(),
                BTreeSet::from([BOSS.to_owned()]),
            )]),
            ..Directory::default()
        };
        Ok(Reach {
            directory: Arc::new(directory),
        })
    }
}

/// A clock that stands still.
pub(crate) struct Noon;

impl Clock for Noon {
    fn now(&self) -> Timestamp {
        "2026-05-04T12:00:00Z".parse().expect("a time")
    }
}

/// GitHub and the doers: what stops an act, what each start and each later read shows, and what was asked of them.
#[derive(Default)]
pub(crate) struct World {
    /// How often GitHub was asked how an act stands.
    pub(crate) looked: Mutex<usize>,
    /// What happens while it is asked.
    pub(crate) meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Whether it gives no answer.
    pub(crate) silent: Mutex<bool>,
    pub(crate) stops: Mutex<Vec<String>>,
    /// The holds on requests that the merge joins.
    joined: Mutex<Vec<HeldPr>>,
    /// Why GitHub can't merge it any more.
    over: Mutex<Option<String>>,
    notes: Mutex<Vec<String>>,
    starts: Mutex<Vec<Seen>>,
    reads: Mutex<Vec<Seen>>,
    started: Mutex<Vec<(Act, bool)>>,
    /// What still holds back a press that waits.
    waits: Mutex<Option<HeldBack>>,
    /// What the pull request ends at, where that covers the press; an error where nobody can tell.
    mended: Mutex<Option<Result<Sha, Refusal>>>,
    room: Mutex<Option<Arc<Room>>>,
    /// How the daemon keeps every pull request; none before GitHub told of one.
    pub(crate) stood: Mutex<Option<Stood>>,
    /// The pull requests it was to ask of once more.
    pub(crate) anew: Mutex<Vec<PullRequestRef>>,
    /// How often GitHub was asked what holds back a press that waits.
    held_back: Mutex<usize>,
}

impl World {
    fn shown(&self, act: &Act) -> Look {
        let stops = self.stops.lock().expect("the stops").clone();
        let by = self.joined.lock().expect("the holds").clone();
        if !by.is_empty() {
            return Look::Held { by, why: stops };
        }
        match stops.is_empty() {
            true => {
                let notes = self.notes.lock().expect("the notes").clone();
                Look::Ready(Box::new(Shown::of(act.clone(), Vec::new(), None, notes)))
            }
            false => Look::Stopped(stops),
        }
    }
}

impl Looks for World {
    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        *self.looked.lock().expect("the count") += 1;
        let meanwhile = self.meanwhile.lock().expect("what happens").take();
        meanwhile.into_iter().for_each(|happens| happens());
        if *self.silent.lock().expect("the silence") {
            return Err(Refusal::new("GitHub gave no answer"));
        }
        Ok(self.shown(act))
    }

    fn mended(&self, act: &Act) -> Result<Option<Sha>, Refusal> {
        let mended = self
            .mended
            .lock()
            .expect("the commit")
            .clone()
            .transpose()?;
        Ok(mended.filter(|head| head != act.head()))
    }
}

impl KeptRequests for World {
    fn stood(&self, _: &PullRequestRef) -> Option<Stood> {
        *self.stood.lock().expect("how it stood")
    }

    fn look(&self, act: &Act) -> Result<Option<Look>, Refusal> {
        Looks::look(self, act).map(Some)
    }

    fn ask(&self, pr: &PullRequestRef) {
        self.anew
            .lock()
            .expect("the pull requests")
            .push(pr.clone());
    }

    fn moves(&self) -> u64 {
        0
    }
}

impl Acting for World {
    fn before(&self, act: &Act, _: &Doer, pressed: bool) -> Result<Before, ActError> {
        assert!(pressed, "the owner pressed it");
        let over = self.over.lock().expect("the end").clone();
        if let Some(why) = over.filter(|_| matches!(act, Act::Merge { .. })) {
            return Err(ActError::Stands(why));
        }
        Ok(nothing_before(Noon.now().into()))
    }

    fn start(&self, act: &Act, _: &Doer, _: &Before) -> Seen {
        let room = self
            .room
            .lock()
            .expect("the room")
            .clone()
            .expect("the room");
        let written = room.read(|mailroom| {
            mailroom
                .open_presses()
                .any(|press| press.act().as_ref() == Some(act))
        });
        self.started
            .lock()
            .expect("the starts")
            .push((act.clone(), written));
        self.starts.lock().expect("the answers").remove(0)
    }

    fn seen(&self, _: &Act, _: &Before, _: Option<&str>) -> Seen {
        self.reads.lock().expect("the answers").remove(0)
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        *self.held_back.lock().expect("the count") += 1;
        self.waits.lock().expect("what holds it back").clone()
    }
}

/// A company whose owner's list holds item 1 with a button.
pub(crate) struct Page {
    pub(crate) world: Arc<World>,
    pub(crate) pressing: Pressing,
    folder: TempDir,
}

impl Page {
    /// The page whose button does `act`; each start shows the next of `starts`.
    pub(crate) fn with(act: Act, starts: Vec<Seen>) -> Page {
        let folder = tempfile::tempdir().expect("a folder");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let at = Noon.now().into();
        let mailroom = Mailroom::start(&folder.path().join("messages"), &history, at)
            .expect("a start");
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
        let acts =
            Acts::read(&folder.path().join("none"), false).expect("the owner does each");
        let pressing = Pressing {
            room,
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
        };
        Page {
            world,
            pressing,
            folder,
        }
    }

    /// The file of the presses that wait.
    fn file(&self) -> PathBuf {
        self.folder.path().join(Waiting::FILE)
    }

    /// The daemon started anew on the same log.
    fn restarted(&self) -> Pressing {
        Pressing {
            busy: Busy::default(),
            asked: Asked::default(),
            waiting: Waiting::open(self.file()),
            ..self.pressing.clone()
        }
    }

    pub(crate) fn item(&self) -> Option<Item> {
        self.pressing.room.read(|mailroom| mailroom.items().next())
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

    /// The manager writes the item anew, with a button that does `act`.
    fn is_edited(&self, act: Act) {
        self.is_edited_as(act, warned());
    }

    /// The same with `details`.
    fn is_edited_as(&self, act: Act, details: Details) {
        let edited = AwaitedEdited {
            n: 1,
            by: BOSS.to_owned(),
            at: Noon.now().into(),
            what: "Don't merge: a problem was found".to_owned(),
            recommend: "no".parse().expect("an answer"),
            details,
            button: Some(act),
        };
        let records = vec![Record::AwaitedEdited(edited)];
        self.pressing.room.add(records).expect("the edit");
    }

    /// A member holds the pull request.
    fn is_held(&self) {
        self.pressing.room.add(vec![hold(PR)]).expect("the hold");
    }

    /// A member holds a request it joins from now on.
    fn joins_a_held_one(&self) {
        *self.world.joined.lock().expect("the holds") = vec![HeldPr {
            pr: PART.parse().expect("a pull request"),
            by: "dev-1".to_owned(),
            at: Noon.now().into(),
            reason: "It drops the old column.".to_owned(),
            finder: None,
        }];
    }

    /// What the owner reads from now on, besides the act.
    fn reads(&self, notes: &[&str]) {
        *self.world.notes.lock().expect("the notes") =
            notes.iter().map(|note| (*note).to_owned()).collect();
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
        assert!(
            said.contains("You approved it") && said.contains(why),
            "{said}"
        );
    }

    /// Why `press` starts nothing.
    fn refused(&self, press: &Press) -> NotPressed {
        match self.pressing.press(press, &laptop(), Grade::Full) {
            Err(why) => why,
            Ok(_) => panic!("the press was taken"),
        }
    }

    /// Presses what the owner reads now, and lets the act run to its answer.
    pub(crate) fn press(&self) {
        self.pressing
            .press(&self.read(), &laptop(), Grade::Full)
            .expect("a press")
            .finish();
    }

    /// What was started, each with whether it stood in the log by then.
    fn started(&self) -> Vec<(Act, bool)> {
        self.world.started.lock().expect("the starts").clone()
    }

    /// What the manager was told, oldest first.
    fn told(&self) -> Vec<String> {
        self.pressing.room.texts(BOSS).expect("the log reads")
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
        told[0]
            .contains("pressed the button of item 1 in the laptop: Merge the new shop"),
        "{told:?}"
    );
    assert!(
        told[1].contains(&format!("Done by the owner's press: {PR}")),
        "{told:?}"
    );
}

/// Break: compare no mark, and a press on the old page merges a commit the owner never read.
#[test]
fn a_press_on_a_button_that_does_something_else_starts_nothing() {
    let page = Page::with(merge(false), Vec::new());
    let old = page.read();
    page.is_edited(merge_at(LATER, false));
    assert!(matches!(page.refused(&old), NotPressed::Changed(1)));
    *page.world.stops.lock().expect("the stops") = vec!["It is closed.".to_owned()];
    assert!(
        matches!(page.refused(&old), NotPressed::Stopped(1, why) if why == "It is closed.")
    );
    assert_eq!((page.started(), page.told()), (Vec::new(), Vec::new()));
}

/// Break: let the mark cover a note or the item's words, and the owner's press on a page a minute old is refused.
#[test]
fn news_beside_the_act_refuses_no_press() {
    let page = Page::with(merge(false), vec![done()]);
    let old = page.read();
    page.is_edited(merge(false));
    page.reads(&["The check `test` failed."]);
    page.pressing
        .press(&old, &laptop(), Grade::Full)
        .expect("a press")
        .finish();
    assert_eq!(page.started(), [(merge(false), true)]);
}

/// Break: leave the failure out of the mark, and the press that failed, sent twice, starts the act again.
#[test]
fn a_press_that_failed_is_not_taken_twice() {
    let page = Page::with(
        merge(false),
        vec![not_done("A rule holds it back."), done()],
    );
    let first = page.read();
    page.pressing
        .press(&first, &laptop(), Grade::Full)
        .expect("a press")
        .finish();
    assert!(matches!(page.refused(&first), NotPressed::Changed(1)));
    page.press();
    assert_eq!(page.started().len(), 2);
}

/// Break: leave the hold of the request, or that of one it joins, out of where the button stands or of the press, and the
/// owner merges what a member holds.
#[test]
fn a_held_merge_says_who_holds_it_and_takes_no_press() {
    let page = Page::with(merge(false), vec![done()]);
    let press = page.read();
    page.is_held();
    let line = format!(
        "On hold: lead-1 holds {PR} since 2026-05-04T12:00:00+00:00: The index is missing."
    );
    assert!(
        matches!(page.stand(), Stand::Held { by, why, failed: None } if HeldPr::closes(&by) == [line.as_str()] && why.is_empty()),
        "{:?}",
        page.stand()
    );
    assert!(
        matches!(page.refused(&press), NotPressed::OnHold(1, why) if why == [line.as_str()])
    );
    assert_eq!((page.started(), page.told()), (Vec::new(), Vec::new()));

    page.joins_a_held_one();
    assert!(matches!(page.stand(), Stand::Held { by, .. } if by.len() == 2));
    page.pressing.room.add(vec![lifted(PR)]).expect("the lift");
    let line = format!(
        "On hold: dev-1 holds {PART} since 2026-05-04T12:00:00+00:00: It drops the old column."
    );
    assert!(
        matches!(page.stand(), Stand::Held { by, .. } if HeldPr::closes(&by) == [line.as_str()])
    );
    assert!(
        matches!(page.refused(&press), NotPressed::OnHold(1, why) if why == [line.as_str()])
    );
    page.world.joined.lock().expect("the holds").clear();
    page.pressing
        .press(&press, &laptop(), Grade::Full)
        .expect("a press")
        .finish();
    assert_eq!(page.started(), [(merge(false), true)]);
}

/// Break: tell of a hold, or that of a request it joins too, alone, and the owner never learns that his
/// last press failed, when, nor where to look.
#[test]
fn a_merge_that_waits_for_a_member_keeps_how_its_last_press_failed() {
    let page = Page::with(merge(false), vec![not_done("A rule holds it back.")]);
    page.press();
    let Stand::Failed { at, why, link, .. } = page.stand() else {
        panic!("it failed: {:?}", page.stand());
    };
    let last = Some(LastFailure { at, why, link });
    let Act::Merge { pr, head, .. } = merge(false) else {
        panic!("a merge");
    };
    let by = "dev-2".to_owned();
    page.pressing
        .room
        .conflicts([(pr, Mending { head, by })].into());
    let Stand::Failed {
        next: Some(next), ..
    } = page.stand()
    else {
        panic!("it can be pressed again: {:?}", page.stand());
    };
    assert_eq!(next.shown.notes, ["Conflict, dev-2 is fixing it."]);
    page.pressing.room.conflicts(BTreeMap::new());
    page.is_held();
    let Stand::Held {
        why: more, failed, ..
    } = page.stand()
    else {
        panic!("it is held: {:?}", page.stand());
    };
    assert_eq!((more, failed), (Vec::new(), last.clone()));
    page.pressing.room.add(vec![lifted(PR)]).expect("the lift");
    page.joins_a_held_one();
    let Stand::Held { failed, .. } = page.stand() else {
        panic!("a request it joins is held: {:?}", page.stand());
    };
    assert_eq!(failed, last);
}

/// Names that read only while another thread can read the log.
struct Unlocked(Arc<Room>);

impl Staff for Unlocked {
    fn reach(&self) -> Result<Reach, Refusal> {
        let (free, is_free) = mpsc::channel();
        let room = Arc::clone(&self.0);
        thread::spawn(move || {
            room.read(|_| ());
            free.send(())
        });
        let waited = is_free.recv_timeout(Duration::from_secs(5));
        waited.map_err(|_| Refusal::new("the log is locked while the names are read"))?;
        Crew.reach()
    }
}

/// Break: read the names in the write of the press, and every message waits while they come from their files.
#[test]
fn the_names_of_those_who_hold_are_read_while_the_log_is_free() {
    let mut page = Page::with(merge(false), vec![done()]);
    page.pressing.staff = Arc::new(Unlocked(Arc::clone(&page.pressing.room)));
    let press = page.read();
    page.is_held();
    assert!(matches!(page.stand(), Stand::Held { by, .. } if by.len() == 1));
    assert!(matches!(page.refused(&press), NotPressed::OnHold(1, _)));
}

/// Break: look for a hold again before a step of the press, and the owner's press is taken back.
#[test]
fn a_hold_that_comes_after_the_press_stops_nothing_of_it() {
    let page = Page::with(merge(true), vec![done(), done()]);
    let begun = page
        .pressing
        .press(&page.read(), &laptop(), Grade::Full)
        .expect("a press");
    page.is_held();
    begun.finish();
    assert_eq!(page.started(), [(approval(), true), (merge(false), true)]);
}

/// The second press carries another mark, as one of a page whose button did something else. Break: judge a press by its
/// mark before asking whether the act runs, and the page says that it changed.
#[test]
fn two_presses_start_an_act_once() {
    let page = Page::with(merge(false), vec![runs()]);
    let press = page.read();
    let other = Press {
        mark: Shown::of(merge(true), Vec::new(), None, Vec::new())
            .mark()
            .expect("a mark"),
        ..press
    };
    let begun = page
        .pressing
        .press(&press, &laptop(), Grade::Full)
        .expect("a press");
    for second in [&press, &other] {
        assert!(matches!(page.refused(second), NotPressed::Already(1)));
    }
    begun.finish();
    for second in [&press, &other] {
        assert!(matches!(page.refused(second), NotPressed::Already(1)));
    }
    assert!(
        matches!(page.stand(), Stand::Pressed { link: Some(link), .. } if link == RUN)
    );
    assert_eq!(page.started().len(), 1);
}

/// The daemon stops between the log and the start's answer. Break: start again what stands in the log without an end.
#[test]
fn after_a_stop_the_act_is_read_and_never_started_again() {
    let page = Page::with(merge(false), Vec::new());
    drop(
        page.pressing
            .press(&page.read(), &laptop(), Grade::Full)
            .expect("a press"),
    );
    *page.world.reads.lock().expect("the answers") =
        vec![runs(), not_done("It was closed.")];
    page.pressing.read_again(signed_in);
    assert!(
        matches!(page.stand(), Stand::Pressed { link: Some(link), .. } if link == RUN)
    );
    page.pressing.read_again(signed_in);
    assert!(
        matches!(page.stand(), Stand::Failed { why, next: Some(_), .. } if why == "It was closed.")
    );
    page.pressing.read_again(signed_in);
    assert_eq!(page.started(), []);
    assert!(page.told()[1].contains("press on item 1 failed: It was closed."));
}

/// A press that waits for `on`, as the start shows it.
fn waits(on: WaitsOn) -> Seen {
    held_back(on, None).seen()
}

/// What holds a merge back, with how the `checks` stand that a rule asks for.
fn held_back(on: WaitsOn, checks: Option<RequiredChecks>) -> HeldBack {
    HeldBack {
        on,
        why: "it can't merge yet".to_owned(),
        rules: checks.map(|checks| Rules {
            checks,
            decision: None,
        }),
    }
}

impl Page {
    /// GitHub shows `back` from now on, and `starts` and `reads` are its next answers.
    fn shows(&self, back: Option<HeldBack>, starts: Vec<Seen>, reads: Vec<Seen>) {
        *self.world.waits.lock().expect("what holds it back") = back;
        *self.world.starts.lock().expect("the answers") = starts;
        *self.world.reads.lock().expect("the answers") = reads;
    }

    /// The owner says `words` of all work after the press.
    fn hears(&self, words: &[&str]) {
        ListPage::roster_in(self.folder.path(), words);
    }

    /// What the card says the press waits for.
    fn waits_for(&self) -> Option<String> {
        match self.stand() {
            Stand::Pressed { waits, .. } => waits,
            stand => panic!("it is no open press: {stand:?}"),
        }
    }
}

/// Breaks, each in turn: start it while it is held back, and GitHub is asked each minute; never start it, and the owner
/// has to press again.
#[test]
fn a_press_that_waits_merges_once_its_way_is_free() {
    let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
    page.press();
    page.shows(
        Some(held_back(WaitsOn::Conflict, None)),
        Vec::new(),
        Vec::new(),
    );
    page.pressing.read_again(signed_in);
    assert_eq!(page.waits_for().as_deref(), Some("it can't merge yet"));
    assert_eq!(page.started().len(), 1);

    page.shows(None, vec![done()], vec![not_done("It is open.")]);
    page.pressing.read_again(signed_in);
    // The start holds the item, and this look waits for it.
    page.pressing.read_again(signed_in);
    assert_eq!(page.started(), [(merge(false), true), (merge(false), true)]);
    assert_eq!(page.item(), None);
    let told = page.told();
    assert_eq!(told.len(), 2, "one press and one end: {told:?}");
}

/// The conflict is mended by a merge of the base. Breaks, each in turn: merge at the commit the owner pressed, and GitHub
/// refuses it; leave his approval at the old one, and the new one has none; end the press where nobody can tell what the
/// new commit brings, and he has to press again.
#[test]
fn a_press_that_waits_goes_on_at_the_commit_that_mends_the_conflict() {
    let page = Page::with(merge(true), vec![done(), waits(WaitsOn::Conflict)]);
    page.press();
    let ends_at = |head| *page.world.mended.lock().expect("the commit") = Some(head);

    ends_at(Err(Refusal::new("git gave no answer")));
    page.shows(None, Vec::new(), vec![not_done("It is open.")]);
    page.pressing.read_again(signed_in);
    assert_eq!(page.started().len(), 2);
    assert!(page.waits_for().is_some());

    ends_at(Ok(LATER.parse().expect("a commit")));
    page.shows(None, vec![done(), done()], vec![not_done("It is open.")]);
    page.pressing.read_again(signed_in);
    page.pressing.read_again(signed_in);
    let at_the_new_one = merge_at(LATER, true)
        .steps()
        .into_iter()
        .map(|act| (act, true));
    assert_eq!(page.started()[2..], at_the_new_one.collect::<Vec<_>>());
    assert_eq!(page.item(), None);
}

/// Breaks, each in turn: refuse it, and the owner has to come back; take it for less than the passkey, which nobody can
/// tell then whether it needs; or end it at an approval that is there already, and the merge never comes.
#[test]
fn a_merge_is_pressed_while_github_says_nothing() {
    let page = Page::with(merge(true), vec![waits(WaitsOn::Github)]);
    let press = page.read();
    *page.world.silent.lock().expect("the silence") = true;
    let clicked = page.pressing.press(&press, &laptop(), Grade::Click);
    assert!(matches!(clicked, Err(NotPressed::Passkey(1))));
    let begun = page
        .pressing
        .press(&press, &laptop(), Grade::Full)
        .expect("a press");
    begun.finish();
    page.shows(None, vec![done(), done()], vec![done()]);
    page.pressing.read_again(signed_in);
    page.pressing.read_again(signed_in);
    assert_eq!(
        page.started(),
        [(approval(), true), (approval(), true), (merge(false), true)]
    );
    assert_eq!(page.item(), None);
}

/// The approval is given once. Break: count the steps from the start again, and the merge starts twice.
#[test]
fn a_merge_that_waits_after_its_approval_starts_alone() {
    let page = Page::with(merge(true), vec![done(), waits(WaitsOn::Github)]);
    page.press();
    page.shows(None, vec![done()], vec![not_done("It is open.")]);
    page.pressing.read_again(signed_in);
    page.pressing.read_again(signed_in);
    assert_eq!(
        page.started(),
        [
            (approval(), true),
            (merge(false), true),
            (merge(false), true)
        ]
    );
    assert_eq!(page.item(), None);
}

/// The account may pass the approval that is missing. Breaks, each in turn: wait until GitHub calls the merge clean, and
/// it never starts; try again with nothing changed, and GitHub is asked each minute.
#[test]
fn a_rule_is_tried_again_once_its_checks_have_passed_and_only_once() {
    let rule = |checks| Some(held_back(WaitsOn::Rule, Some(checks)));
    let page = Page::with(merge(false), vec![waits(WaitsOn::Rule)]);
    page.press();
    let running = RequiredChecks::Running(vec!["tests".to_owned()]);
    page.shows(rule(running), Vec::new(), Vec::new());
    page.pressing.read_again(signed_in);
    assert_eq!(page.started().len(), 1);

    let refused = vec![waits(WaitsOn::Rule)];
    page.shows(
        rule(RequiredChecks::Passed),
        refused,
        vec![not_done("It is open.")],
    );
    for _ in 0..3 {
        page.pressing.read_again(signed_in);
    }
    assert_eq!(page.started().len(), 2);
    assert!(page.waits_for().is_some());
}

/// Breaks, each in turn: keep the press in memory alone, and it ends with the daemon; leave its entry as it starts, and the
/// file holds a press that is over.
#[test]
fn a_press_that_waits_goes_on_after_a_restart() {
    let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
    page.press();
    let mode = fs::metadata(page.file())
        .expect("the file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    page.shows(
        Some(held_back(WaitsOn::Conflict, None)),
        vec![done()],
        Vec::new(),
    );
    page.restarted().read_again(signed_in);
    assert_eq!(page.started().len(), 1, "it still conflicts");
    page.shows(None, vec![done()], vec![not_done("It is open.")]);
    let daemon = page.restarted();
    daemon.read_again(signed_in);
    // The start holds the item, and this look waits for it.
    daemon.read_again(signed_in);
    assert_eq!(page.started(), [(merge(false), true), (merge(false), true)]);
    assert_eq!(page.item(), None);
    let left = fs::read_to_string(page.file()).expect("the file");
    assert!(!left.contains(PR), "{left}");
}

/// The log's line starts no merge, and the file none that the log doesn't hold. Breaks, each in turn: go on by the log
/// alone; or by the item's number alone.
#[test]
fn a_press_ends_with_the_daemon_where_file_and_log_tell_two_things() {
    type Change = fn(String) -> Option<String>;
    let changes: [(&str, Change); 6] = [
        ("no file", |_| None),
        ("a file that does not read", |file| {
            Some(file.replace('}', ""))
        }),
        ("a later version", |file| {
            Some(file.replace("\"v\":1", "\"v\":2"))
        }),
        ("another commit", |file| Some(file.replace(HEAD, LATER))),
        ("another step", |file| {
            Some(file.replace("\"step\":0", "\"step\":1"))
        }),
        ("another moment", |file| Some(file.replace("T12:", "T11:"))),
    ];
    for (why, change) in changes {
        let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
        page.press();
        let file = fs::read_to_string(page.file()).expect("the file");
        let changed = change(file.clone());
        assert_ne!(changed.as_deref(), Some(&*file), "{why}");
        match changed {
            Some(changed) => fs::write(page.file(), changed).expect("a file"),
            None => fs::remove_file(page.file()).expect("it goes"),
        }
        page.shows(None, Vec::new(), vec![not_done("It is open.")]);
        page.restarted().read_again(signed_in);
        assert_eq!(page.started().len(), 1, "{why}");
        let stand = page.stand();
        let restarted = matches!(&stand, Stand::Failed { why, next: Some(_), .. } if why.contains("restarted"));
        assert!(restarted, "{why}: {stand:?}");
    }
}

/// Break: say that the press failed without a look at GitHub, and a merge that somebody else did stands as failed.
#[test]
fn a_press_that_ends_with_the_daemon_is_done_where_it_merged() {
    let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
    page.press();
    fs::remove_file(page.file()).expect("it goes");
    page.shows(None, Vec::new(), vec![done()]);
    page.restarted().read_again(signed_in);
    assert_eq!((page.started().len(), page.item()), (1, None));
}

/// The daemon stopped before the file was written. Break: go on by the file alone, and it merges.
#[test]
fn an_end_in_the_log_ends_a_press_that_the_file_still_holds() {
    let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
    page.press();
    let file = fs::read(page.file()).expect("the file");
    page.pressing.take_back(1).expect("it waits");
    fs::write(page.file(), file).expect("a file");
    page.shows(None, vec![done()], Vec::new());
    let daemon = page.restarted();
    daemon.read_again(signed_in);
    daemon.read_again(signed_in);
    assert_eq!(page.started().len(), 1);
    let left = fs::read_to_string(page.file()).expect("the file");
    assert!(!left.contains(PR), "{left}");
}

/// A clock that shows seven days after [`Noon`].
struct NextWeek;

impl Clock for NextWeek {
    fn now(&self) -> Timestamp {
        "2026-05-11T12:00:00Z".parse().expect("a time")
    }
}

/// Break: ask GitHub at each look, or let only another state count, and one that failed to answer is never asked again.
#[test]
fn a_press_that_waits_asks_github_again_only_once_its_pull_request_moved() {
    let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
    let told = |since: &str, read: &str| {
        let at = |text: &str| text.parse().expect("a time");
        *page.world.stood.lock().expect("how it stood") = Some(Stood {
            since: at(since),
            read: at(read),
        });
    };
    let asked = || *page.world.held_back.lock().expect("the count");
    *page.world.waits.lock().expect("what holds it back") = Some(HeldBack {
        on: WaitsOn::Conflict,
        why: "It conflicts.".to_owned(),
        rules: None,
    });
    page.press();
    let (noon, later) = ("2026-05-04T12:00:00Z", "2026-05-04T12:05:00Z");
    for (since, read, asks) in [
        (noon, noon, 1),
        (noon, noon, 1),
        (noon, later, 2),
        (later, later, 3),
        (later, later, 3),
    ] {
        told(since, read);
        page.pressing.read_again(signed_in);
        assert_eq!(asked(), asks, "{since} {read}");
    }
}

/// Breaks: leave out one of the three, and a merge that the owner forgot or stopped goes through, or one of a browser they
/// signed out, a restart of the daemon between or not; or ask only for the stop that stands, and one that was lifted before
/// the look ends nothing.
#[test]
fn a_press_that_waits_ends_after_seven_days_by_a_stop_of_all_work_and_with_its_sign_in() {
    let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
    page.press();
    let later = Pressing {
        clock: Arc::new(NextWeek),
        ..page.restarted()
    };
    later.read_again(signed_in);
    assert!(
        matches!(page.stand(), Stand::Failed { why, .. } if why.contains("seven days"))
    );

    for words in [
        &[STOP_AFTER.as_str()][..],
        &[STOP_AFTER.as_str(), GO_ON.as_str()],
    ] {
        let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
        page.press();
        page.hears(words);
        page.restarted().read_again(signed_in);
        assert!(
            matches!(page.stand(), Stand::Failed { why, .. } if why.contains("All work was stopped"))
        );
        assert_eq!(page.started().len(), 1);
    }

    let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
    page.press();
    page.pressing
        .read_again(|_| Err(Refusal::new("the sign-ins do not read")));
    assert!(page.waits_for().is_some());
    page.restarted()
        .read_again(|browser| Ok(*browser != laptop()));
    assert!(
        matches!(page.stand(), Stand::Failed { why, .. } if why.contains("signed out"))
    );
    assert_eq!(page.started().len(), 1);
}

/// Breaks, each in turn: end it in the log alone or in memory alone, and it merges, or the card says that it waits; take
/// back one whose act began, and the card says that nothing merged.
#[test]
fn a_press_that_waits_is_taken_back_and_one_whose_act_began_is_not() {
    let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
    let begun = page
        .pressing
        .press(&page.read(), &laptop(), Grade::Full)
        .expect("a press");
    assert!(matches!(
        page.pressing.take_back(1),
        Err(NotPressed::WaitsNot(1))
    ));
    begun.finish();

    let stand = page.pressing.take_back(1).expect("it waits");
    assert!(
        matches!(&stand, Stand::Failed { why, .. } if why == "It was taken back."),
        "{stand:?}"
    );
    assert!(matches!(
        page.pressing.take_back(1),
        Err(NotPressed::WaitsNot(1))
    ));
    page.shows(None, vec![done()], vec![not_done("It is open.")]);
    page.pressing.read_again(signed_in);
    assert_eq!(page.started().len(), 1);

    page.press();
    assert_eq!(page.started().len(), 2, "the button is there again");
}

/// Break: say the same as of a press that approved nothing, and the card reads as if the approval were gone.
#[test]
fn a_merge_taken_back_after_its_approval_leaves_the_approval() {
    let page = Page::with(merge(true), vec![done(), waits(WaitsOn::Conflict)]);
    page.press();
    let stand = page.pressing.take_back(1).expect("it waits");
    let card = "You approved it. The merge is cancelled; your approval stays on GitHub.";
    assert!(
        matches!(&stand, Stand::Failed { why, .. } if why == card),
        "{stand:?}"
    );
}

/// Breaks, each in turn: look at the item only before the start, or only while the way is closed, and one of the two
/// merges with no card that says so.
#[test]
fn a_press_that_waits_ends_with_its_item() {
    for back in [Some(held_back(WaitsOn::Conflict, None)), None] {
        let page = Page::with(merge(false), vec![waits(WaitsOn::Conflict)]);
        page.press();
        let off = AwaitedDone {
            n: 1,
            at: Noon.now().into(),
            ending: Ending::Removed(BOSS.to_owned()),
        };
        page.pressing
            .room
            .add(vec![Record::AwaitedDone(off)])
            .expect("a log");
        page.shows(back, vec![done()], vec![not_done("It is open.")]);
        page.pressing.read_again(signed_in);
        assert_eq!(
            page.pressing
                .room
                .read(|mailroom| mailroom.open_presses().count()),
            0
        );
        assert_eq!(page.started().len(), 1);
    }
}

/// Break: leave the press open once the approval is read as done, and its item takes no press until more news comes.
#[test]
fn a_stop_after_the_approval_leaves_the_merge_to_the_next_press() {
    let page = Page::with(merge(true), Vec::new());
    drop(
        page.pressing
            .press(&page.read(), &laptop(), Grade::Full)
            .expect("a press"),
    );
    *page.world.reads.lock().expect("the answers") = vec![done()];
    page.pressing.read_again(signed_in);
    assert!(
        matches!(page.stand(), Stand::Failed { why, next: Some(_), .. } if why.contains("You approved it"))
    );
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
    *page.world.over.lock().expect("the end") = Some("It was closed.".to_owned());
    page.press();
    page.stops_at_the_merge("It was closed.");
}

/// Break: compare what the owner read with what stands there after the approval, and a check that failed in between
/// stops the merge they pressed; or look at what stops it once more then, and a verdict or a hold does.
#[test]
fn what_the_owner_has_not_read_stops_no_merge_after_an_approval() {
    let page = Page::with(merge(true), vec![done(), done()]);
    let begun = page
        .pressing
        .press(&page.read(), &laptop(), Grade::Full)
        .expect("a press");
    page.reads(&["The check `test` failed."]);
    *page.world.stops.lock().expect("the stops") =
        vec!["The reviewer asks for changes.".to_owned()];
    page.pressing.room.add(vec![hold(PR)]).expect("a log");
    begun.finish();
    assert_eq!(page.started(), [(approval(), true), (merge(false), true)]);
}

/// Break: compare the button before the first step alone, and the merge of another commit goes out; or look for
/// whom to tell on the list alone, and nobody hears why it did not start.
#[test]
fn a_button_changed_or_taken_off_after_the_approval_stops_the_merge() {
    let page = Page::with(merge(true), vec![done()]);
    let begun = page
        .pressing
        .press(&page.read(), &laptop(), Grade::Full)
        .expect("a press");
    page.is_edited(merge_at(LATER, true));
    begun.finish();
    page.stops_at_the_merge("item 1 has changed");
    assert!(
        page.told()[1].contains("item 1 has changed"),
        "{:?}",
        page.told()
    );

    let page = Page::with(merge(true), vec![done()]);
    let begun = page
        .pressing
        .press(&page.read(), &laptop(), Grade::Full)
        .expect("a press");
    let done = AwaitedDone {
        n: 1,
        at: Noon.now().into(),
        ending: Ending::Removed(BOSS.to_owned()),
    };
    page.pressing
        .room
        .add(vec![Record::AwaitedDone(done)])
        .expect("a log");
    begun.finish();
    assert_eq!(page.started(), [(approval(), true)]);
    assert!(
        page.told()[1].contains("You approved it"),
        "{:?}",
        page.told()
    );
    assert_eq!(
        page.pressing
            .room
            .read(|mailroom| mailroom.open_presses().count()),
        0
    );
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
        room.end_items(&pr, &ending, Noon.now().into())
            .expect("a log");
        page.item().is_some()
    };
    assert!(approved(merge(true)));
    assert!(!approved(approval()));
}

/// Break: take an item off by hand in one of the three ways one ends, and its task forgets that the owner was asked.
#[test]
fn a_task_keeps_each_item_that_ended_with_what_ended_it() {
    let task: TaskId = "T-0007".parse().expect("a task");
    let ended = |of: Option<&TaskId>, end: &dyn Fn(&Page)| {
        let page = Page::with(approval(), vec![done()]);
        let details = Details {
            task: of.cloned(),
            ..warned()
        };
        page.is_edited_as(approval(), details);
        let kept = || {
            page.pressing.room.read(|mailroom| {
                let ended = mailroom.ended_items(&task);
                ended
                    .map(|ended| (ended.item.n, ended.by.clone()))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(kept(), [], "it is on the list");
        end(&page);
        assert!(page.item().is_none(), "it left the list");
        kept()
    };
    let at = || Noon.now().into();
    let logs = |page: &Page, record: Record| {
        page.pressing.room.add(vec![record]).expect("a log")
    };
    let closed = |page: &Page| {
        let ending = Ending::Closed;
        logs(
            page,
            Record::AwaitedDone(AwaitedDone {
                n: 1,
                at: at(),
                ending,
            }),
        );
    };
    let rejected = || RunEnding::Rejected("ada".to_owned());
    let run = |page: &Page| {
        let ending = rejected();
        logs(
            page,
            Record::AwaitedRunDone(AwaitedRunDone {
                n: 1,
                at: at(),
                ending,
            }),
        );
    };
    assert_eq!(
        ended(Some(&task), &closed),
        [(1, EndedBy::Item(Ending::Closed))]
    );
    assert_eq!(ended(Some(&task), &run), [(1, EndedBy::Run(rejected()))]);
    assert_eq!(
        ended(Some(&task), &Page::press),
        [(1, EndedBy::Press(approval()))]
    );
    assert_eq!(
        ended(None, &closed),
        [],
        "one of the whole company belongs to no task"
    );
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
    page.is_edited(merge_at(LATER, false));
    assert!(matches!(page.stand(), Stand::Unanswered { .. }));
    let told = page.told();
    assert!(told[1].contains("Nobody can tell"), "{told:?}");
    assert!(!told[1].contains("password=abc"), "{told:?}");
}

/// Break: refuse the line, and the log of a later version does not start here.
#[test]
fn an_end_of_an_unknown_kind_reads_as_one_nobody_can_tell() {
    let read = |seen: &str| -> Seen {
        let line =
            format!(r#"{{"n": 1, "at": "2026-05-04T12:00:00+00:00", "seen": {seen}}}"#);
        serde_json::from_str::<PressSeen>(&line)
            .expect("the line reads")
            .seen
    };
    assert_eq!(
        read(&serde_json::to_string(&runs()).expect("its JSON")),
        runs()
    );
    assert!(matches!(
        read(r#"{"is": "queued", "place": 3}"#),
        Seen::Unknown { until: None, .. }
    ));
}

/// Breaks: hand the owner the cause as the program tells it, which only its settings' keeper can mend; or send them to
/// that keeper where a second press would do.
#[test]
fn an_act_that_nobody_is_set_up_to_start_says_who_mends_it() {
    let refused = NotPressed::from(ActError::NoStart);
    assert!(
        refused
            .to_string()
            .ends_with("The team lead has to mend it"),
        "{refused}"
    );
    let silent = NotPressed::from(ActError::Unanswered("no end in time".into()));
    assert!(silent.to_string().ends_with("Press again"), "{silent}");
    let stands = NotPressed::from(ActError::Stands("it is a draft".to_owned()));
    assert_eq!(stands.to_string(), "it is a draft");
}
