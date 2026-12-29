//! What keeps a request from merging by itself, as a member hears it: from the last judgement, and which events, verdicts
//! and lines make that old.

use std::{
    cell::Cell,
    fs,
    slice,
    sync::{
        Arc,
        Mutex,
        mpsc::{
            self,
            Receiver,
            RecvError,
            Sender,
        },
    },
    thread,
    time::Duration,
};

use co_core::{
    Clock as _,
    Decision,
    LintsPassed,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    UnreadFiles,
    Whole as _,
};
use co_fixtures::{
    clock::Hands,
    pr,
    tasks::{
        HEAD,
        TaskFolder,
        URL,
        linked,
        pull,
        session,
        step,
        verdict_of,
    },
};
use co_github::Base;
use co_messages::{
    answer::{
        Answer as _,
        Asking,
    },
    members::KeptStaff,
    messages::{
        record::{
            ByItself,
            MergeLine,
            Record,
        },
        room::{
            Part,
            Room,
        },
    },
    queue::MergeLook,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
    },
    task::Step,
};
use co_watch::{
    duty::Duty as _,
    event::{
        GitHubEvent,
        PrChange,
    },
    firstlooks::FirstLooks,
    hook::Kind,
    mergelooks::{
        HearsComplete as _,
        HearsLints as _,
        LooksAtMerges,
        MergeLooks,
    },
    prs::Hears as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::moves::room;

const NOW: &str = "2026-12-20T10:00:00Z";
const OTHER: &str = pr!(10);

thread_local! {
    /// Goes when the thread of the last look on it ends.
    static LOOKS: Cell<Option<Sender<()>>> = const { Cell::new(None) };
}

/// A look that began.
struct Look {
    pr: PullRequestRef,
    /// Closes once the look's thread ended.
    ended: Receiver<()>,
}

impl Look {
    /// Waits until a look beside has ended and its words are kept.
    fn ends(&self) {
        assert_eq!(self.ended.recv(), Err(RecvError));
    }
}

/// GitHub's judge, who tells of each look that began and gives what the test sends for it.
struct Judge {
    began: Mutex<Sender<Look>>,
    says: Mutex<Receiver<Result<String, Refusal>>>,
}

impl LooksAtMerges for Judge {
    fn look(&self, pr: &PullRequestRef) -> Result<String, Refusal> {
        let (looks, ended) = mpsc::channel();
        LOOKS.set(Some(looks));
        let look = Look {
            pr: pr.clone(),
            ended,
        };
        self.began
            .lock()
            .whole()
            .send(look)
            .expect("the test listens");
        // A look that no test awaits fails, and does not wait for ever.
        let said = self
            .says
            .lock()
            .whole()
            .recv_timeout(Duration::from_secs(20));
        said.expect("the test answers")
    }
}

struct Desk {
    room: Arc<Room>,
    tasks: TaskFolder,
    clock: Hands,
    looks: MergeLooks<Judge>,
    began: Receiver<Look>,
    says: Sender<Result<String, Refusal>>,
}

impl Desk {
    fn open() -> Desk {
        let tasks = TaskFolder::open();
        tasks.staffed();
        let room = room(&tasks.suite().root().join("messages"));
        Desk::over(tasks, room)
    }

    /// The same as the next daemon opens it.
    fn anew(self) -> Desk {
        Desk::over(self.tasks, self.room)
    }

    fn over(tasks: TaskFolder, room: Arc<Room>) -> Desk {
        let clock = Hands::at(NOW.parse().expect("a moment"));
        let (began, heard) = mpsc::channel();
        let (says, said) = mpsc::channel();
        let judge = Judge {
            began: Mutex::new(began),
            says: Mutex::new(said),
        };
        let staff = Arc::new(KeptStaff::of(Arc::clone(tasks.shared().reading())));
        let path = tasks.suite().root().join("merge-looks.json");
        let looks = MergeLooks::of(
            path,
            judge,
            Arc::clone(&room),
            staff,
            Arc::new(clock.clone()),
        )
        .expect("the looks");
        Desk {
            room,
            tasks,
            clock,
            looks,
            began: heard,
            says,
        }
    }

    fn says(&self, text: &str) {
        self.says
            .send(Ok(text.to_owned()))
            .expect("the judge listens");
    }

    /// Its author's merge line, which lets `first` merge before.
    fn has_line_after(&self, first: PullRequestRef) {
        let line = MergeLine {
            id: "M-900001".parse().expect("a message"),
            by: "local_developer".to_owned(),
            pr: pull(URL),
            sha: HEAD.to_owned(),
            tested_on: None,
            unnamed: None,
            by_itself: Some(ByItself { after: vec![first] }),
            what: None,
        };
        self.room
            .add(vec![Record::MergeLine(line)])
            .expect("a record");
    }

    fn ask(&self) -> Result<MergeLook, Refusal> {
        self.looks.ask(URL)
    }

    /// The words it is answered with, and whether they are old.
    fn told(&self) -> (String, bool) {
        let look = self.ask().expect("a judgement");
        (look.text, look.old)
    }

    /// A first judgement, `first`, that nothing has changed since.
    fn judged() -> Desk {
        let desk = Desk::open();
        desk.says("first");
        assert_eq!(desk.told(), ("first".to_owned(), false));
        assert_eq!(desk.looked(), 1);
        desk
    }

    /// How many looks began since the last count.
    fn looked(&self) -> usize {
        self.began.try_iter().count()
    }

    /// Holds that the kept words are told as old, and `second` once the look beside has ended.
    fn is_judged_anew(&self) {
        assert_eq!(self.told(), ("first".to_owned(), true));
        let look = self.began.recv().expect("a look beside");
        assert_eq!(look.pr, pull(URL));
        assert_eq!(
            self.told(),
            ("first".to_owned(), true),
            "nobody waits for it"
        );
        self.says("second");
        look.ends();
        assert_eq!(self.told(), ("second".to_owned(), false));
        assert_eq!(self.looked(), 0, "one look for all who asked");
    }
}

/// A look that a member asks for.
trait Asks {
    fn ask(&self, url: &str) -> Result<MergeLook, Refusal>;
}

impl Asks for MergeLooks<Judge> {
    fn ask(&self, url: &str) -> Result<MergeLook, Refusal> {
        let asking = Asking {
            name: "dry-developer".parse().expect("a name"),
            member: "local_developer".parse().expect("a session"),
            session: "local_developer".parse().expect("a session"),
        };
        self.answer(&asking, pull(url))
    }
}

fn event(kind: Kind, number: Option<u64>, change: Option<PrChange>) -> GitHubEvent {
    GitHubEvent {
        delivery: None,
        kind,
        repo: pull(URL).repo,
        number,
        head: None,
        outside: None,
        going: false,
        change,
        branch: None,
        workflow: None,
        base: None,
    }
}

/// Break: ask GitHub at each call; or let an event of another request make the words old.
#[test]
fn a_second_ask_is_answered_from_the_first_judgement() {
    let desk = Desk::judged();
    let other = pull(OTHER).number;
    desk.looks.hear(&event(
        Kind::PullRequest,
        Some(other),
        Some(PrChange::Pushed),
    ));
    let going = GitHubEvent {
        going: true,
        ..event(Kind::CheckRun, Some(pull(URL).number), None)
    };
    desk.looks.hear(&going);
    for _ in 0..10 {
        assert_eq!(desk.told(), ("first".to_owned(), false));
    }
    assert_eq!(desk.looked(), 0);
}

/// Breaks: tell words as new after an event of the request, or of the checks on a branch that it may go into; or start a
/// look for each who asks.
#[test]
fn an_event_makes_the_words_old_and_one_look_brings_new_ones() {
    let pushed = event(
        Kind::PullRequest,
        Some(pull(URL).number),
        Some(PrChange::Pushed),
    );
    for event in [pushed, event(Kind::WorkflowRun, None, None)] {
        let desk = Desk::judged();
        desk.looks.hear(&event);
        desk.is_judged_anew();
    }
}

/// Whether this one still merges is another question then. Break: go by the events of the request itself and of checks alone.
#[test]
fn a_move_of_the_base_makes_the_words_old() {
    let other = Some(pull(OTHER).number);
    let push = |branch: &str| GitHubEvent {
        branch: Some(branch.to_owned()),
        ..event(Kind::Push, None, None)
    };
    for moved in [
        event(Kind::PullRequest, other, Some(PrChange::State)),
        GitHubEvent::merged(&pull(OTHER), &HEAD.parse().expect("a commit")),
        push("main"),
    ] {
        let desk = Desk::judged();
        let into = Base {
            branch: "main".to_owned(),
            tip: HEAD.parse().expect("a commit"),
        };
        desk.looks.hear(&GitHubEvent {
            base: Some(into),
            ..event(Kind::PullRequest, other, Some(PrChange::Pushed))
        });
        desk.looks.hear(&push("a-branch"));
        assert_eq!(desk.told(), ("first".to_owned(), false));
        desk.looks.hear(&moved);
        desk.is_judged_anew();
    }
}

/// Break: tell on that it waits for a request of another repository, which merged.
#[test]
fn the_merge_that_its_line_waits_for_makes_the_words_old() {
    let desk = Desk::open();
    let first: PullRequestRef = "https://github.com/ada/engine/pull/3"
        .parse()
        .expect("a link");
    desk.has_line_after(first.clone());
    desk.says("first");
    assert_eq!(desk.told(), ("first".to_owned(), false));
    assert_eq!(desk.looked(), 1);
    desk.looks.hear(&GitHubEvent::merged(
        &first,
        &HEAD.parse().expect("a commit"),
    ));
    desk.is_judged_anew();
}

/// Break: tell on that it merges while the owner stops all work.
#[test]
fn a_stop_of_all_work_makes_the_words_old() {
    let desk = Desk::judged();
    let held = Change::Held {
        at: NOW.parse::<Timestamp>().expect("a moment").into(),
        entry: "u-1".to_owned(),
        words: "stop all".to_owned(),
        except: Default::default(),
    };
    let line = held.line().expect("a line");
    let store = desk.tasks.shared();
    store
        .write(|write| write.add_lines(FOLDER, slice::from_ref(&line), "staff hold"))
        .expect("a stop");
    desk.is_judged_anew();
}

/// Neither the lints' look nor a team lead's word is an event of GitHub's. Breaks: tell on what the lints said before, or keep
/// the words where it came during the judgement.
#[test]
fn what_the_lints_say_makes_the_words_old() {
    let desk = Desk::judged();
    desk.looks.linted(&pull(URL));
    desk.is_judged_anew();

    let desk = Desk::judged();
    let passed = LintsPassed {
        url: pull(URL).into(),
        sha: None,
        files: UnreadFiles(
            [("a.rs".to_owned(), ["free-function".to_owned()].into())].into(),
        ),
        because: "no such crate".to_owned(),
    };
    desk.tasks
        .append("T-0001", &session("local_team-lead"), passed.into(), None)
        .expect("a pass");
    desk.is_judged_anew();

    let desk = Desk::open();
    let looks = desk.looks.clone();
    let asks = thread::spawn(move || looks.ask(URL));
    desk.began.recv().expect("a look");
    desk.looks.linted(&pull(URL));
    desk.says("first");
    assert!(asks.join().expect("it ends").expect("a judgement").old);
}

/// Break: tell whoever waited for the first words that nothing changed since.
#[test]
fn what_changes_during_the_first_judgement_makes_it_old() {
    let desk = Desk::open();
    let looks = desk.looks.clone();
    let asks = thread::spawn(move || looks.ask(URL));
    desk.began.recv().expect("a look");
    let pushed = event(
        Kind::PullRequest,
        Some(pull(URL).number),
        Some(PrChange::Pushed),
    );
    desk.looks.hear(&pushed);
    desk.says("first");
    assert!(asks.join().expect("it ends").expect("a judgement").old);
}

/// No event of GitHub's tells of a verdict. Break: go by the events alone.
#[test]
fn a_verdict_makes_the_words_old() {
    let desk = Desk::judged();
    let verdict = verdict_of("developer", Decision::Approve);
    desk.tasks
        .append("T-0001", &session("local_developer"), verdict.into(), None)
        .expect("a verdict");
    desk.is_judged_anew();
}

/// Breaks: read whatever request a member names; or one that no task links once it is ready.
#[test]
fn a_request_that_no_task_links_is_not_read() {
    let desk = Desk::open();
    // A look that began would wait for its answer: without who gives it, it fails.
    drop(desk.says);
    for url in [OTHER, "https://github.com/eve/hidden/pull/3"] {
        let why = desk.looks.ask(url).expect_err("it is linked to no task");
        assert!(why.reason().contains("linked to no task"), "{why}");
    }
    let ready = event(
        Kind::PullRequest,
        Some(pull(OTHER).number),
        Some(PrChange::Ready),
    );
    desk.looks.hear(&ready);
    // Nothing tells that no look begins.
    let looked = desk.began.recv_timeout(Duration::from_millis(200));
    assert!(looked.is_err());
}

/// Break: let words stand for ever where an event was lost.
#[test]
fn words_are_old_after_ten_minutes() {
    let desk = Desk::judged();
    desk.clock.pass(SignedDuration::from_mins(9));
    assert_eq!(desk.told(), ("first".to_owned(), false));
    desk.clock.pass(SignedDuration::from_mins(1));
    desk.is_judged_anew();
}

/// Break: tell the old words again and again, and not why no new ones come.
#[test]
fn a_look_anew_that_failed_is_told_beside_the_old_words() {
    let desk = Desk::judged();
    let pushed = event(
        Kind::PullRequest,
        Some(pull(URL).number),
        Some(PrChange::Pushed),
    );
    desk.looks.hear(&pushed);
    assert_eq!(desk.ask().expect("the old words").failed, None);
    let look = desk.began.recv().expect("a look beside");
    desk.says
        .send(Err(Refusal::new("GitHub is away")))
        .expect("the judge listens");
    look.ends();
    let told = desk.ask().expect("the old words");
    assert_eq!(
        (told.text.as_str(), told.old, told.failed.as_deref()),
        ("first", true, Some("GitHub is away"))
    );
    let look = desk.began.recv().expect("another look");
    desk.says("second");
    look.ends();
    let told = desk.ask().expect("the new words");
    assert_eq!(
        (told.text.as_str(), told.old, told.failed),
        ("second", false, None)
    );
}

/// Break: judge once for each who asks before the first words.
#[test]
fn all_who_ask_first_wait_for_one_judgement() {
    let desk = Desk::open();
    let asks = [(); 5].map(|()| {
        let looks = desk.looks.clone();
        thread::spawn(move || looks.ask(URL))
    });
    desk.began.recv().expect("a look");
    desk.says("first");
    for one in asks {
        assert_eq!(
            one.join().expect("it ends").expect("a judgement").text,
            "first"
        );
    }
    assert_eq!(desk.looked(), 0);
}

/// Breaks: keep a failure for whoever asks later; or take what the duty found for no judgement.
#[test]
fn a_look_that_failed_is_made_again_and_the_duty_s_words_are_kept() {
    let desk = Desk::open();
    for why in ["GitHub is away", "GitHub is still away"].map(Refusal::new) {
        desk.says.send(Err(why.clone())).expect("the judge listens");
        assert_eq!(desk.ask().map(|look| look.text), Err(why));
        assert_eq!(desk.looked(), 1);
    }
    let found = desk.looks.keeps(&pull(URL), || Ok((7, "first".to_owned())));
    assert_eq!(found, Ok(7));
    assert_eq!(desk.told(), ("first".to_owned(), false));
    assert_eq!(desk.looked(), 0);
}

/// Breaks: have the first who asks after a start wait for GitHub; tell the words of the daemon before as new ones; or keep
/// those of a request that merged.
#[test]
fn the_next_daemon_answers_the_first_ask_from_the_words_of_the_one_before() {
    let desk = Desk::judged().anew();
    desk.is_judged_anew();

    let desk = desk.anew();
    let merged = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    desk.tasks
        .append("T-0001", &session("local_developer"), merged.into(), None)
        .expect("a merge");
    let kept = desk.tasks.suite().root().join("merge-looks.json");
    let kept = || fs::read_to_string(&kept).expect("the kept words");
    assert!(kept().contains("second"));
    desk.says("third");
    assert_eq!(desk.told(), ("second".to_owned(), true));
    desk.began.recv().expect("a look beside").ends();
    assert_eq!(kept(), "{}");
}

/// Breaks: have whoever asks first of a request that the daemon never judged wait for GitHub; judge it at each event; or
/// judge one that ended.
#[test]
fn a_request_that_was_never_judged_is_judged_at_its_first_event() {
    let of = |change| event(Kind::PullRequest, Some(pull(URL).number), Some(change));
    let desk = Desk::open();
    desk.looks.hear(&of(PrChange::State));
    desk.looks.hear(&of(PrChange::Aside));
    let look = desk.began.recv().expect("a look");
    assert_eq!(look.pr, pull(URL));
    desk.says("first");
    look.ends();
    // An event during a look makes its words old, so none had begun at the end.
    assert_eq!(desk.told(), ("first".to_owned(), false));
    // Nor had one begun at the first of these two.
    desk.looks.hear(&of(PrChange::Aside));
    desk.looks.hear(&of(PrChange::Aside));
    desk.is_judged_anew();
}

impl Desk {
    /// The duty that judges a linked request before anybody asks.
    fn first_looks(&self) -> FirstLooks<Judge> {
        FirstLooks {
            looks: self.looks.clone(),
            room: Arc::clone(&self.room),
        }
    }

    /// The requests that the next pass of the duty judges, for which the judge says `says`, one after the other.
    fn judges_ahead(self, says: &[&str]) -> (Desk, Vec<PullRequestRef>) {
        for text in says {
            self.says(text);
        }
        let pass = self.first_looks().pass(&mut (), self.clock.now());
        assert!(pass.expect("a pass").is_empty(), "it tells nobody");
        let judged = self.began.try_iter().map(|look| look.pr).collect();
        (self, judged)
    }
}

/// Breaks: leave a linked request to its first event or to whoever asks; judge one again at each change of a task, or after
/// a start of the daemon; or miss one that is linked later.
#[test]
fn a_linked_request_is_judged_once_before_any_event_and_before_anybody_asks() {
    let (desk, judged) = Desk::open().judges_ahead(&["first"]);
    assert_eq!(judged, [pull(URL)]);
    assert_eq!(desk.told(), ("first".to_owned(), false));

    desk.tasks
        .append("T-0001", &session("local_developer"), linked(OTHER), None)
        .expect("a link");
    let (desk, judged) = desk.judges_ahead(&["other"]);
    assert_eq!(judged, [pull(OTHER)]);
    let look = desk.looks.ask(OTHER).expect("a judgement");
    assert_eq!((look.text.as_str(), look.old), ("other", false));

    let (_, judged) = desk.anew().judges_ahead(&[]);
    assert_eq!(judged, []);
}

/// Breaks: judge a request that merged by another task's word; one whose task is done; or one again whose judgement failed.
#[test]
fn a_request_that_ended_or_failed_is_not_judged_ahead() {
    let desk = Desk::open();
    let other = desk.tasks.create("Another", &session("local_manager"));
    let merged = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    for body in [linked(URL), merged.into()] {
        desk.tasks
            .append(&other.id, &session("local_developer"), body, None)
            .expect("a merge");
    }
    assert_eq!(desk.judges_ahead(&[]).1, []);

    let desk = Desk::open();
    let done = step(Step::Done, "finished: the last pull request merged");
    desk.tasks
        .append("T-0001", &session("local_manager"), done, None)
        .expect("an end");
    assert_eq!(desk.judges_ahead(&[]).1, []);

    let desk = Desk::open();
    desk.says
        .send(Err(Refusal::new("GitHub is away")))
        .expect("the judge listens");
    let (desk, judged) = desk.judges_ahead(&[]);
    assert_eq!(judged, [pull(URL)]);
    assert_eq!(desk.judges_ahead(&[]).1, []);
}

/// Break: go through the linked requests once an hour alone.
#[test]
fn a_change_of_a_task_brings_the_look_at_what_is_linked() {
    let desk = Desk::open();
    let news = desk.first_looks().news().expect("the news");
    let mut news = news.expect("a source of news");
    news.wait().expect("the first look");
    desk.room.moved(Part::Store);
    news.wait().expect("a look at the change");
}

impl Desk {
    /// Holds that no look began at the events so far, nor begins at the next two: the second would make its words old.
    fn is_left_to_whoever_asks(&self) {
        let aside = event(
            Kind::PullRequest,
            Some(pull(URL).number),
            Some(PrChange::Aside),
        );
        self.looks.hear(&aside);
        self.looks.hear(&aside);
        self.says("first");
        assert_eq!(self.told(), ("first".to_owned(), false));
    }
}

/// Breaks: ask GitHub again at each event of a request whose judgement failed; or judge one that merged at a comment after
/// that.
#[test]
fn a_request_whose_judgement_failed_or_that_merged_is_judged_for_no_event() {
    let desk = Desk::open();
    desk.looks.complete(&pull(URL));
    let look = desk.began.recv().expect("a look");
    let limit = Refusal::new("GitHub's limit is used up");
    desk.says.send(Err(limit)).expect("the judge listens");
    look.ends();
    desk.is_left_to_whoever_asks();

    let desk = Desk::open();
    let merged = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    desk.tasks
        .append("T-0001", &session("local_developer"), merged.into(), None)
        .expect("a merge");
    desk.is_left_to_whoever_asks();
}

/// Breaks: wait for the first who asks; or judge a reviewed request again at each event that changes nothing of it.
#[test]
fn a_request_is_judged_before_anybody_asks_once_it_is_ready_or_reviewed() {
    let is_ready = event(
        Kind::PullRequest,
        Some(pull(URL).number),
        Some(PrChange::Ready),
    );
    for ready in [true, false] {
        let desk = Desk::open();
        if ready {
            desk.looks.hear(&is_ready);
        } else {
            desk.looks.complete(&pull(URL));
        }
        let look = desk.began.recv().expect("a look");
        assert_eq!(look.pr, pull(URL));
        desk.says("first");
        look.ends();
        assert_eq!(desk.told(), ("first".to_owned(), false));
        desk.looks.complete(&pull(URL));
        assert_eq!(desk.looked(), 0);
    }
}
