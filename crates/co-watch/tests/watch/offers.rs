//! The merges that wait for the owner's word alone: when one goes onto the owner's list, when it comes off, and when
//! GitHub is asked about it.

use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use co_core::company::APP_LOGIN;
use co_core::details::{Choice, Details, His};
use co_core::{MANAGER, MergesWithoutOwner, PrState, PullRequestRef, Refusal, RunRef};
use co_fixtures::github::FakeGitHub;
use co_fixtures::tasks::{HEAD, TaskFolder, URL, session};
use co_github::{Act, Head, Login, MergeMethod};
use co_messages::members::KeptStaff;
use co_messages::messages::record::{
    Awaited, AwaitedDone, ByItself, Ending, MergeLine, PrHold, PrUnhold, Record, RunNow, Wake,
};
use co_messages::messages::room::{Part, Room};
use co_messages::msg::merge::{Offer, Whose};
use co_messages::msg::wait::{Heard, Hearing};
use co_messages::send::{Secrets, Sending, Settlements};
use co_watch::duty::Duty as _;
use co_watch::event::GitHubEvent;
use co_watch::hook::Kind;
use co_watch::offers::{Judges, OfferNews, Offers};
use co_watch::prs::Hears as _;
use jiff::Timestamp;

use crate::moves::room;

const NOW: &str = "2026-12-20T10:00:00Z";
const LATER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const AUTHOR: &str = "local_developer";
const TASK: &str = "T-0001";

struct NoSecret;

impl Secrets for NoSecret {
    fn secret(&self, _: &str) -> Option<String> {
        None
    }
}

/// GitHub where every pull request is open.
struct OpenPrs;

impl Settlements for OpenPrs {
    fn settled(&self, _: &PullRequestRef) -> Result<Option<Ending>, Refusal> {
        Ok(None)
    }

    fn run(&self, _: &RunRef) -> Result<RunNow, Refusal> {
        Ok(RunNow::default())
    }
}

/// Nothing here asks whether a member hears.
struct Unasked;

impl Hearing for Unasked {
    fn look(&self) -> Box<dyn Heard + '_> {
        panic!("a merge on the owner's list wakes nobody")
    }
}

struct At(Timestamp);

impl co_core::Clock for At {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// Says of each line what the test set, and counts how often it was asked.
#[derive(Clone)]
struct Told(Arc<Mutex<(Result<Whose, Refusal>, u32)>>);

impl Judges for Told {
    fn whose(&self, _: &MergeLine) -> Result<Whose, Refusal> {
        let mut told = self.0.lock().expect("the answer");
        told.1 += 1;
        told.0.clone()
    }
}

/// The merge of request 9 at `head`, as the owner reads it.
fn owners(head: &str) -> Whose {
    let act = Act::Merge {
        pr: URL.parse().expect("a pull request"),
        head: head.parse().expect("a commit"),
        base: "main".to_owned(),
        how: MergeMethod::Squash,
        approves: false,
    };
    Whose::Owner(Box::new(Offer {
        act,
        what: format!("Merge {URL}"),
        recommend: "yes".parse().expect("an answer"),
        details: Details {
            task: None,
            step: "Its reviews are done.".to_owned(),
            why: "Its author asks for it.".to_owned(),
            act: vec!["Press the button.".to_owned()],
            because: "Nobody holds it.".to_owned(),
            choices: ["yes", "no"]
                .map(|say| Choice {
                    say: say.parse().expect("an answer"),
                    then: "It is done.".to_owned(),
                    replaces: None,
                })
                .into(),
            takes: "One press.".to_owned(),
            by: None,
            undo: "A new pull request.".to_owned(),
            holds: Vec::new(),
            his: Some(His::Act("it changes how we pay".to_owned())),
        },
    }))
}

/// The staffed task with request 9 open, a line of its author for it, and the duty.
struct Desk {
    tasks: TaskFolder,
    room: Arc<Room>,
    judge: Told,
    news: OfferNews,
    duty: Offers<FakeGitHub, Told>,
    now: Timestamp,
}

impl Desk {
    fn open(whose: Whose) -> Desk {
        let tasks = TaskFolder::open();
        tasks.staffed();
        let mut github = FakeGitHub::new();
        let head = Head {
            sha: HEAD.to_owned(),
            additions: 1,
            deletions: 1,
            files: 1,
            state: PrState::Open,
            draft: false,
            fork: false,
            author: Login::from(&*APP_LOGIN),
            member: false,
            base: "main".to_owned(),
            deleted_base: None,
            asked: Vec::new(),
        };
        github.head_states.insert(URL.to_owned(), head);
        let room = room(&tasks.suite().root().join("messages"));
        let now: Timestamp = NOW.parse().expect("a moment");
        let staff = Arc::new(KeptStaff::of(Arc::clone(tasks.shared())));
        let sending = Sending {
            room: Arc::clone(&room),
            staff: staff.clone(),
            secrets: Arc::new(NoSecret),
            settlements: Arc::new(OpenPrs),
            hearing: Arc::new(Unasked),
            clock: Arc::new(At(now)),
            limits: Arc::default(),
        };
        let judge = Told(Arc::new(Mutex::new((Ok(whose), 0))));
        let news = OfferNews::of(Arc::clone(&room));
        let desk = Desk {
            tasks,
            duty: Offers::of(staff, sending, Arc::new(github), judge.clone(), news.clone()),
            room,
            judge,
            news,
            now,
        };
        desk.lines("M-900001", HEAD);
        desk
    }

    fn add(&self, record: impl Into<Record>) {
        self.room.add(vec![record.into()]).expect("a record");
    }

    /// The author's line for `sha`.
    fn lines(&self, id: &str, sha: &str) {
        self.adds_line(id, sha, None);
    }

    fn adds_line(&self, id: &str, sha: &str, by_itself: Option<ByItself>) {
        self.add(Record::MergeLine(MergeLine {
            id: id.parse().expect("a message"),
            by: AUTHOR.to_owned(),
            pr: URL.parse().expect("a pull request"),
            sha: sha.to_owned(),
            tested_on: None,
            joint: false,
            unnamed: None,
            by_itself,
        }));
    }

    fn says(&self, whose: Result<Whose, Refusal>) {
        self.judge.0.lock().expect("the answer").0 = whose;
    }

    /// The request as GitHub tells it.
    fn head(&mut self) -> &mut Head {
        let github = Arc::get_mut(&mut self.duty.github).expect("no pass runs");
        github.head_states.get_mut(URL).expect("the request")
    }

    /// One pass `minutes` after the last: how often the judge was asked, and what is on the owner's list then.
    fn passes(&mut self, minutes: u64) -> (u32, Vec<Awaited>) {
        self.now += Duration::from_secs(60 * minutes);
        self.judge.0.lock().expect("the answer").1 = 0;
        let told = self.duty.pass(&mut (), self.now).expect("a pass");
        assert!(told.is_empty(), "the managers' line goes with the item");
        let asked = self.judge.0.lock().expect("the answer").1;
        let listed = self.room.read(|mailroom| mailroom.awaited_items().cloned().collect());
        (asked, listed)
    }

    /// GitHub's event of request 9.
    fn hears(&self) {
        self.hears_of(9);
    }

    fn hears_of(&self, number: u64) {
        self.news.hear(&GitHubEvent {
            delivery: None,
            kind: Kind::PullRequest,
            repo: URL.parse::<PullRequestRef>().expect("a pull request").repo,
            number: Some(number),
            head: None,
            outside: None,
            going: false,
            change: None,
            branch: None,
        });
    }

    fn takes_off(&self, n: u32) {
        self.add(Record::AwaitedDone(AwaitedDone {
            n,
            at: self.now.into(),
            ending: Ending::Removed("local_manager".to_owned()),
        }));
    }
}

/// Breaks: write the item without its button or its reason; leave the managers' line out; or let that line ring them.
#[test]
fn a_merge_that_waits_for_the_owner_goes_on_the_list_and_the_managers_hear_it() {
    let mut desk = Desk::open(owners(HEAD));
    let (_, listed) = desk.passes(0);
    let [item] = &listed[..] else {
        panic!("one item: {listed:?}")
    };
    assert_eq!(item.by, AUTHOR);
    assert_eq!(item.link.as_ref().map(ToString::to_string).as_deref(), Some(URL));
    assert!(matches!(&item.button, Some(Act::Merge { head, .. }) if head.as_str() == HEAD));
    let his = item.details.as_ref().and_then(|details| details.his.as_ref());
    assert!(matches!(his, Some(His::Act(_))));

    let told = desk.room.read(|mailroom| {
        let sent = mailroom.inbox("local_manager").unread().next().cloned();
        sent.expect("a line for the manager")
    });
    assert_eq!(told.address, MANAGER);
    assert_eq!(told.wake, Some(Wake::Ride));
    assert!(told.text.contains(&format!("co wait done {}", item.n)), "{}", told.text);
}

/// Breaks: forget that the head was shown, and a manager who took it off sees it again a minute later; or forget it once
/// the daemon starts anew.
#[test]
fn a_commit_is_offered_once_and_a_new_one_anew() {
    let mut desk = Desk::open(owners(HEAD));
    let n = desk.passes(0).1[0].n;
    desk.takes_off(n);
    assert_eq!(desk.passes(60).1, []);
    desk.duty = Offers::of(
        Arc::clone(&desk.duty.staff),
        desk.duty.sending.clone(),
        Arc::clone(&desk.duty.github),
        desk.judge.clone(),
        desk.news.clone(),
    );
    assert_eq!(desk.passes(1), (0, vec![]));

    desk.head().sha = LATER.to_owned();
    desk.says(Ok(owners(LATER)));
    desk.lines("M-900002", LATER);
    let (_, listed) = desk.passes(1);
    assert_eq!(listed.len(), 1);
    assert_ne!(listed[0].n, n);
}

/// Break: leave the older item, and the owner presses a merge that is refused.
#[test]
fn a_new_commit_takes_the_older_merge_off_the_list() {
    let mut desk = Desk::open(owners(HEAD));
    assert_eq!(desk.passes(0).1.len(), 1);
    desk.head().sha = LATER.to_owned();
    desk.hears();
    assert_eq!(desk.passes(1), (0, vec![]));
}

/// Breaks: offer past a hold set since the judge looked; or beside an item a member made for the same request.
#[test]
fn a_held_or_listed_request_is_not_offered() {
    let mut desk = Desk::open(owners(HEAD));
    let pr: PullRequestRef = URL.parse().expect("a pull request");
    let hold = PrHold {
        pr: pr.clone(),
        by: "local_lead".to_owned(),
        at: desk.now.into(),
        reason: "The index is missing.".to_owned(),
    };
    desk.add(Record::PrHeld(hold));
    assert_eq!(desk.passes(0).1, []);
    desk.add(Record::PrUnheld(PrUnhold {
        pr: pr.clone(),
        holder: "local_lead".to_owned(),
        by: "local_lead".to_owned(),
        at: desk.now.into(),
    }));
    let own = Awaited {
        n: 7,
        by: "local_lead".to_owned(),
        at: desk.now.into(),
        what: "Merge it".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        link: Some(pr),
        run: None,
        details: None,
        button: None,
    };
    desk.add(Record::from(own.clone()));
    assert_eq!(desk.passes(1).1, [own]);
}

/// GitHub is asked again for what can have changed the answer. Breaks: ask at each pass; hear no event; or ask again at
/// once after a read that was refused.
#[test]
fn github_is_asked_again_only_after_a_change_or_a_while() {
    let mut desk = Desk::open(Whose::NotYet);
    assert_eq!(desk.passes(0).0, 1);
    assert_eq!(desk.passes(1).0, 0);
    desk.hears();
    assert_eq!(desk.passes(1).0, 1);
    assert_eq!(desk.passes(10).0, 1);
    desk.says(Err(Refusal::new("GitHub does not answer")));
    assert_eq!(desk.passes(10).0, 1);
    assert_eq!(desk.passes(1).0, 0);
    desk.hears();
    assert_eq!(desk.passes(1).0, 1);

    desk.says(Ok(Whose::Company));
    assert_eq!(desk.passes(10).0, 1);
    desk.hears();
    assert_eq!(desk.passes(60).0, 0);
    desk.lines("M-900002", HEAD);
    assert_eq!(desk.passes(1).0, 1);
}

/// Break: hear only of the request itself, and the owner waits ten minutes for a merge whose turn has come.
#[test]
fn an_event_of_the_request_that_merges_first_brings_a_read() {
    let mut desk = Desk::open(Whose::NotYet);
    let first = PullRequestRef {
        number: 8,
        ..URL.parse().expect("a pull request")
    };
    desk.adds_line("M-900002", HEAD, Some(ByItself { after: vec![first] }));
    assert_eq!(desk.passes(0).0, 1);
    desk.hears_of(7);
    assert_eq!(desk.passes(1).0, 0);
    desk.hears_of(8);
    assert_eq!(desk.passes(1).0, 1);
}

/// Break: leave out whether the task asks, and the owner who asked to see each merge sees none of its open ones.
#[test]
fn a_task_that_starts_to_ask_the_owner_brings_a_read() {
    let mut desk = Desk::open(Whose::Company);
    assert_eq!(desk.passes(0).0, 1);
    assert_eq!(desk.passes(60).0, 0);
    let asks = MergesWithoutOwner {
        on: false,
        decision: None,
        word: None,
    };
    let manager = session("local_manager");
    desk.tasks
        .append(TASK, &manager, asks.into(), None)
        .expect("the switch");
    assert_eq!(desk.passes(1).0, 1);
}

/// Breaks: turn at a pace of its own; turn without a pause once a read is overdue; or leave one of these out of what wakes it.
#[test]
fn the_duty_sleeps_until_something_it_reads_changes() {
    let mut desk = Desk::open(Whose::NotYet);
    desk.passes(0);
    assert_eq!(desk.duty.every(desk.now), Duration::from_secs(10 * 60));
    let overdue = desk.now + Duration::from_secs(11 * 60);
    let pause = desk.duty.every(overdue);
    desk.says(Ok(Whose::Company));
    desk.passes(10);
    assert!(desk.duty.every(desk.now) > Duration::from_secs(60 * 60));

    let mut news = desk.duty.news().expect("the news").expect("a bell");
    let (rings, rung) = mpsc::channel();
    let hearing = thread::spawn(move || while news.wait().is_ok() && rings.send(()).is_ok() {});
    let missing = std::cell::RefCell::new(Vec::new());
    let rang = |what: &str| {
        let ring = rung.recv_timeout(Duration::from_secs(3));
        missing.borrow_mut().extend(ring.is_err().then(|| what.to_owned()));
    };
    rang("the start");
    desk.hears();
    rang("an event");
    desk.lines("M-900002", HEAD);
    rang("a line");
    desk.add(Record::PrHeld(PrHold {
        pr: URL.parse().expect("a pull request"),
        by: "local_lead".to_owned(),
        at: desk.now.into(),
        reason: "The index is missing.".to_owned(),
    }));
    rang("a hold");
    desk.room.moved(Part::Store);
    rang("a change of the tasks");
    assert!(
        missing.borrow().is_empty(),
        "no ring: {missing:?}, an overdue read waits {pause:?}"
    );
    drop(rung);
    desk.hears();
    hearing.join().expect("the bell's thread");
}
