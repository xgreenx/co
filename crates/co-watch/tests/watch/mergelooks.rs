//! What keeps a request from merging by itself, as a member hears it: from the last judgement, and which events, verdicts
//! and lines make that old.

use std::{
    cell::Cell,
    collections::BTreeSet,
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
    Body,
    Build,
    ChangeName,
    Clock as _,
    Config,
    DEVELOPER,
    Decision,
    Globs,
    LintsPassed,
    PathRule,
    PrOutside,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
    StaffLimits,
    UnreadFiles,
    Whole as _,
};
use co_fixtures::{
    clock::Hands,
    pr,
    settings::settings,
    tasks::{
        HEAD,
        TaskFolder,
        URL,
        commit_id,
        linked,
        pull,
        session,
        step,
        verdict_of,
    },
};
use co_github::{
    Base,
    Carried,
};
use co_messages::{
    answer::{
        Answer as _,
        Asking,
    },
    members::KeptStaff,
    messages::{
        WatcherNotice,
        record::{
            ByItself,
            MergeLine,
            Parked,
            Record,
            Sent,
            Until,
            Wake,
        },
        room::{
            Part,
            Room,
        },
    },
    msg::notices::About,
    queue::MergeLook,
};
use co_store::{
    Comes,
    Does,
    Joint,
    Lack,
    Mover,
    Movers as _,
    action::Action,
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
    },
    task::{
        Facts,
        Needs,
        Step,
        Task,
    },
};
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    event::{
        GitHubEvent,
        PrChange,
    },
    firstlooks::{
        FirstLooks,
        LacksTold,
    },
    hook::Kind,
    mergelooks::{
        Awaits,
        HearsComplete as _,
        HearsLints as _,
        LooksAtMerges,
        MergeLooks,
    },
    prs::{
        Hears as _,
        HearsSettings as _,
    },
    unseated::{
        LacksReviews,
        Missing,
        ReviewsJudged,
        TellsLacks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    duties::Wakes as _,
    letgo::LetGo,
    moves::room,
};

const NOW: &str = "2026-12-20T10:00:00Z";
const OTHER: &str = pr!(10);

thread_local! {
    /// Goes when the thread of the last look on it ends.
    static LOOKS: Cell<Option<Sender<()>>> = const { Cell::new(None) };
}

/// A look that began.
struct Look {
    pr: PullRequestRef,
    /// How many requests were read in one go for it; none where it was looked at alone.
    ahead: usize,
    /// Closes once the look's thread ended.
    ended: Receiver<()>,
}

impl Look {
    /// Waits until a look beside has ended and its words are kept.
    fn ends(&self) {
        assert_eq!(self.ended.recv(), Err(RecvError));
    }
}

/// What a judge says in `text`: it waits for its author.
fn judged(text: &str) -> Awaits {
    lacking(text, &[(Mover::Author(Does::Mend), text)])
}

/// The words of a lack that is an approve.
const APPROVE: &str = "it lacks an approve";

/// What a judge says in `text` of a request at [`HEAD`] whose line rang nobody: it lacks each of `lacks`.
fn lacking(text: &str, lacks: &[(Mover, &str)]) -> Awaits {
    let lack = |(mover, why): &(Mover, &str)| Lack {
        mover: mover.clone(),
        why: (*why).to_owned(),
        fault: (*why).to_owned(),
        unoffered: false,
        approve: *why == APPROVE,
        answers: 0,
    };
    Awaits {
        text: text.to_owned(),
        mover: Mover::first(lacks.iter().map(|(mover, _)| mover.clone())),
        lacks: lacks.iter().map(lack).collect(),
        head: Some(commit_id(HEAD)),
        silent: true,
    }
}

/// GitHub's judge, who tells of each look that began and gives what the test sends for it.
struct Judge {
    began: Mutex<Sender<Look>>,
    says: Mutex<Receiver<Result<Awaits, Refusal>>>,
    beside: Arc<Beside>,
}

/// What the judge is asked beside a look.
struct Beside {
    /// The rows of each request.
    joint: Mutex<Result<Option<Joint>, Refusal>>,
    /// Which requests ended by now.
    ended: Mutex<Result<BTreeSet<PullRequestRef>, Refusal>>,
}

impl Default for Beside {
    fn default() -> Beside {
        Beside {
            joint: Mutex::new(Ok(None)),
            ended: Mutex::new(Ok(BTreeSet::new())),
        }
    }
}

impl LooksAtMerges for Judge {
    /// How many requests were asked for in one go.
    type Ahead = usize;

    fn ahead(&self, prs: &[PullRequestRef]) -> usize {
        prs.len()
    }

    fn look(&self, pr: &PullRequestRef, ahead: &usize) -> Result<Awaits, Refusal> {
        let (looks, ended) = mpsc::channel();
        LOOKS.set(Some(looks));
        let look = Look {
            pr: pr.clone(),
            ahead: *ahead,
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

    fn joint(&self, _: &PullRequestRef) -> Result<Option<Joint>, Refusal> {
        self.beside.joint.lock().whole().clone()
    }

    fn ended(&self, _: &[PullRequestRef]) -> Result<BTreeSet<PullRequestRef>, Refusal> {
        self.beside.ended.lock().whole().clone()
    }
}

/// What tells that PR 9 changes a source file, and the reviews that it needs by `config`.
#[derive(Clone)]
struct Rules {
    config: Config,
    repo: Repo,
    paths: Vec<String>,
    carried: Carried,
}

impl Rules {
    /// The sample settings.
    fn sample() -> Rules {
        Rules {
            config: Config::load(&Build::compiled()).expect("the sample settings"),
            repo: pull(URL).repo,
            paths: vec!["src/till/drawer.rs".to_owned()],
            carried: Carried::default(),
        }
    }

    /// The same, but an architect reads its file.
    fn with_architect(mut self) -> Rules {
        self.config.routing.paths.push(PathRule {
            repo: "*".to_owned(),
            globs: Globs::new(vec!["src/till/**".to_owned()]).expect("a glob"),
            importance: "design".to_owned(),
        });
        self
    }
}

impl AsRef<Carried> for Rules {
    fn as_ref(&self) -> &Carried {
        &self.carried
    }
}

impl Needs for Rules {
    fn facts<'f>(&'f self, _: &Task, _: &ChangeName, _: &Sha) -> Option<Facts<'f>> {
        Some(Facts {
            config: &self.config,
            repo: &self.repo,
            paths: Some(&self.paths),
            own: false,
            is_merged: false,
        })
    }
}

struct Desk {
    /// What the daemon goes by now.
    rules: Arc<Mutex<Rules>>,
    room: Arc<Room>,
    tasks: TaskFolder,
    clock: Hands,
    looks: MergeLooks<Judge>,
    began: Receiver<Look>,
    says: Sender<Result<Awaits, Refusal>>,
    beside: Arc<Beside>,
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
        let beside = Arc::new(Beside::default());
        let judge = Judge {
            began: Mutex::new(began),
            says: Mutex::new(said),
            beside: Arc::clone(&beside),
        };
        let staff = Arc::new(KeptStaff::of(Arc::clone(tasks.shared().reading())));
        let path = tasks.suite().root().join("merge-looks.json");
        let rules = Arc::new(Mutex::new(Rules::sample()));
        let now = Arc::clone(&rules);
        let looks = MergeLooks::of(
            path,
            judge,
            Arc::clone(&room),
            (
                staff,
                Box::new(move || Arc::new(now.lock().whole().clone())),
            ),
            Arc::new(clock.clone()),
        )
        .expect("the looks");
        Desk {
            rules,
            room,
            tasks,
            clock,
            looks,
            began: heard,
            says,
            beside,
        }
    }

    fn says(&self, text: &str) {
        self.says.send(Ok(judged(text))).expect("the judge listens");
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
        draft: None,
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

/// Breaks: keep the judgement of the rules before, and whoever asks whose move it is hears of the merge while an architect
/// is called; or leave the duty asleep until its time.
#[test]
fn a_changed_rule_makes_the_words_old_and_wakes_the_duty() {
    let desk = Desk::open();
    let verdict = verdict_of("developer", Decision::Approve);
    desk.tasks
        .append("T-0001", &session("local_developer"), verdict.into(), None)
        .expect("a verdict");
    desk.says("first");
    assert_eq!(desk.told(), ("first".to_owned(), false));
    assert_eq!(desk.looked(), 1);
    let author = Mover::Author(Does::Mend);
    assert_eq!(desk.looks.current(&pull(URL)), Some(author));
    let news = desk.first_looks().news().expect("the news");
    let mut news = news.expect("a source of news");
    news.wait().expect("the first look");

    let changed = Rules::sample().with_architect();
    *desk.rules.lock().whole() = changed;
    desk.looks.settings_moved();
    news.wait().expect("a look at the change");
    assert_eq!(desk.looks.current(&pull(URL)), None);
    desk.is_judged_anew();
}

/// The files at a commit are listed after a judgement began, and ask for a review that its thread did not name. Break: leave
/// the duty asleep until a task changes.
#[test]
fn a_look_at_the_open_requests_wakes_the_duty_for_what_it_made_old() {
    let desk = Desk::open();
    let verdict = verdict_of("developer", Decision::Approve);
    desk.tasks
        .append("T-0001", &session("local_developer"), verdict.into(), None)
        .expect("a verdict");
    desk.says("first");
    assert_eq!(desk.told(), ("first".to_owned(), false));
    assert_eq!(desk.looked(), 1);
    let listed = || {
        let files = Rules::sample().with_architect();
        *desk.rules.lock().whole() = files;
        desk.room.moved(Part::Looks);
    };
    assert!(desk.first_looks().is_woken_by(listed));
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
    let found = desk.looks.keeps(&pull(URL), || Ok((7, judged("first"))));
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

/// Breaks: refuse the file that a daemon of an earlier version left, or tell of a mover that it did not know.
#[test]
fn the_mover_is_told_with_the_words_and_by_the_next_daemon_too() {
    let desk = Desk::judged();
    let mover = |desk: &Desk| desk.ask().expect("a judgement").mover;
    let author = Some(Mover::Author(Does::Mend));
    assert_eq!(mover(&desk), author);
    let desk = desk.anew();
    assert_eq!(mover(&desk), author);
    desk.says("second");
    desk.began.recv().expect("a look beside").ends();

    let path = desk.tasks.suite().root().join("merge-looks.json");
    let kept = fs::read_to_string(&path).expect("the kept words");
    let earlier = kept.replace(r#""mover":{"author":"mend"},"#, "");
    assert_ne!(
        earlier, kept,
        "the words of an earlier version name no mover"
    );
    fs::write(path, earlier).expect("the words");
    let desk = desk.anew();
    let look = desk.ask().expect("a judgement");
    assert_eq!((look.text.as_str(), look.mover), ("second", None));
    desk.says("third");
    desk.began.recv().expect("a look beside").ends();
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
            staff: Arc::new(KeptStaff::of(Arc::clone(self.tasks.shared().reading()))),
            settings: settings(StaffLimits::default()),
        }
    }

    /// What the duty tells once the judge finds that the request `awaits`: to whom, and what.
    fn hears(&self, told: &mut LacksTold, awaits: Awaits) -> Vec<(String, String)> {
        let told = self.tells(told, awaits).into_iter();
        told.map(|tell| (tell.address, tell.text)).collect()
    }

    /// The messages of the duty once the judge finds that the request `awaits`.
    fn tells(&self, told: &mut LacksTold, awaits: Awaits) -> Vec<Tell> {
        self.says.send(Ok(awaits)).expect("the judge listens");
        self.looks.linted(&pull(URL));
        let pass = self.first_looks().pass(told, self.clock.now());
        pass.expect("a pass")
    }

    /// Writes `change` of the staff.
    fn staff(&self, change: &Change) {
        let line = change.line().expect("a line");
        let store = self.tasks.shared();
        store
            .write(|write| write.add_lines(FOLDER, slice::from_ref(&line), "staff"))
            .expect("a change of the staff");
    }

    /// Hires the author of the request as `role`.
    fn hires_the_author(&self, role: &str) {
        self.staff(&Change::Hired {
            at: NOW.parse::<Timestamp>().expect("a moment").into(),
            session: "local_developer".to_owned(),
            name: "dry-developer".to_owned(),
            role: role.to_owned(),
            harness: "claude".to_owned(),
        });
    }

    /// Has the request hold rows of others beside `T-0001/Lock`, its author's, whether or not they are `filled`.
    fn is_joint(&self, filled: bool) {
        *self.beside.joint.lock().whole() = Ok(Some(Joint {
            own: "T-0001/Lock".parse().expect("a row"),
            filled,
        }));
    }

    /// The requests that the next pass of the duty judges, for which the judge says `says`, one after the other.
    fn judges_ahead(self, says: &[&str]) -> (Desk, Vec<PullRequestRef>) {
        for text in says {
            self.says(text);
        }
        let pass = self
            .first_looks()
            .pass(&mut LacksTold::default(), self.clock.now());
        assert!(pass.expect("a pass").is_empty(), "it tells nobody");
        let judged = self.began.try_iter().map(|look| look.pr).collect();
        (self, judged)
    }
}

/// Breaks: leave a linked request to its first event or to whoever asks; judge one again at each change of a task; miss one
/// that is linked later, or what happened while no daemon ran.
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

    let (desk, judged) = desk.anew().judges_ahead(&["first", "other"]);
    assert_eq!(judged, [pull(URL), pull(OTHER)]);
    assert_eq!(desk.judges_ahead(&[]).1, []);
}

/// Breaks: leave a request that changed to whoever asks; ask GitHub for each of several alone; or judge the others too.
#[test]
fn the_duty_judges_anew_what_an_event_made_old_and_asks_once_for_all() {
    let desk = Desk::open();
    desk.tasks
        .append("T-0001", &session("local_developer"), linked(OTHER), None)
        .expect("a link");
    let (desk, _) = desk.judges_ahead(&["first", "other"]);
    let mut news = desk
        .first_looks()
        .news()
        .expect("the news")
        .expect("a source");
    news.wait().expect("the first look");
    desk.looks.linted(&pull(OTHER));
    news.wait().expect("a look at what changed");
    let (desk, judged) = desk.judges_ahead(&["mended"]);
    assert_eq!(judged, [pull(OTHER)]);
    for (url, text) in [(URL, "first"), (OTHER, "mended")] {
        let look = desk.looks.ask(url).expect("a judgement");
        assert_eq!((look.text.as_str(), look.old), (text, false));
    }
    let ended = event(Kind::PullRequest, Some(7), Some(PrChange::State));
    desk.looks.hear(&ended);
    ["first", "other"]
        .into_iter()
        .for_each(|text| desk.says(text));
    let pass = desk
        .first_looks()
        .pass(&mut LacksTold::default(), desk.clock.now());
    pass.expect("a pass");
    let asked: Vec<usize> = desk.began.try_iter().map(|look| look.ahead).collect();
    assert_eq!(asked, [2, 2]);
}

/// Breaks: judge a draft anew at each merge beside it; tell its words as new after one; keep one whose answer a merge can
/// change; or keep a draft after its own event.
#[test]
fn a_merge_beside_it_has_the_duty_judge_only_what_that_can_change() {
    let merge = GitHubEvent::merged(&pull(OTHER), &commit_id(HEAD));
    let own = event(
        Kind::PullRequest,
        Some(pull(URL).number),
        Some(PrChange::Pushed),
    );
    for (mover, again) in [
        (Mover::Author(Does::Finish), false),
        (Mover::Author(Does::Answer), false),
        (Mover::Author(Does::Review), false),
        (Mover::Author(Does::HandIn), true),
        (Mover::Author(Does::Solve), true),
        (Mover::Author(Does::Mend), true),
        (Mover::Reviewers(Vec::new()), true),
        (Mover::Nobody(Comes::Base), true),
    ] {
        let desk = Desk::open();
        let waits = lacking("first", &[(mover.clone(), "first")]);
        desk.says.send(Ok(waits)).expect("the judge listens");
        let (desk, _) = desk.judges_ahead(&[]);
        desk.looks.hear(&merge);
        let last = desk.looks.mover(&pull(URL)).expect("a mover");
        assert_eq!((last.mover, last.old), (mover, again));
        let says: &[&str] = if again { &["second"] } else { &[] };
        let (desk, judged) = desk.judges_ahead(says);
        assert_eq!(judged.len(), says.len());
        if !again {
            desk.looks.hear(&own);
            assert_eq!(desk.judges_ahead(&["second"]).1, [pull(URL)]);
        }
    }

    let desk = Desk::open();
    let waits = lacking("first", &[(Mover::Author(Does::Finish), "first")]);
    desk.says.send(Ok(waits)).expect("the judge listens");
    let (desk, _) = desk.judges_ahead(&[]);
    desk.looks.hear(&merge);
    desk.is_judged_anew();
}

/// GitHub names no request with a check where several stand at its commit. Breaks: judge the others of the repository too; or
/// leave one whose commit it is, or all where no request is known to stand there, as for the main branch.
#[test]
fn a_check_that_names_its_commit_is_of_the_request_there() {
    let elsewhere = "b".repeat(40);
    let check = |head: &str| GitHubEvent {
        head: Some(commit_id(head)),
        ..event(Kind::CheckSuite, None, None)
    };
    let desk = Desk::open();
    desk.tasks
        .append("T-0001", &session("local_developer"), linked(OTHER), None)
        .expect("a link");
    let other = Awaits {
        head: Some(commit_id(&elsewhere)),
        ..judged("other")
    };
    desk.says("first");
    desk.says
        .send(Ok(other.clone()))
        .expect("the judge listens");
    let (desk, both) = desk.judges_ahead(&[]);
    assert_eq!(both, [pull(URL), pull(OTHER)]);
    desk.looks.hear(&check(HEAD));
    let (desk, judged) = desk.judges_ahead(&["mended"]);
    assert_eq!(judged, [pull(URL)]);
    desk.looks.hear(&check(&"c".repeat(40)));
    desk.says("mended");
    desk.says.send(Ok(other)).expect("the judge listens");
    assert_eq!(desk.judges_ahead(&[]).1, [pull(URL), pull(OTHER)]);
}

/// Break: judge one anew by its events alone, and a round of reviews that ended by time keeps its author waiting.
#[test]
fn a_request_that_waits_for_its_reviewers_is_judged_again_though_nothing_happens() {
    for (mover, minutes) in [
        (Mover::Reviewers(Vec::new()), 10),
        (Mover::Author(Does::Mend), 60),
    ] {
        let desk = Desk::open();
        let waits = lacking("first", &[(mover, "first")]);
        desk.says.send(Ok(waits)).expect("the judge listens");
        let (desk, _) = desk.judges_ahead(&[]);
        let again = desk.clock.now() + SignedDuration::from_mins(minutes);
        assert_eq!(desk.first_looks().next(desk.clock.now()), Some(again));
        desk.clock.pass(SignedDuration::from_mins(minutes - 1));
        let (desk, early) = desk.judges_ahead(&[]);
        assert_eq!(early, []);
        desk.clock.pass(SignedDuration::from_mins(1));
        assert_eq!(desk.judges_ahead(&["second"]).1, [pull(URL)]);
    }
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

/// Breaks, each in turn: tell what stood before the first pass; tell one thing twice while it stands, though its words changed, or keep it to itself
/// when it comes back or at a new commit; tell of what another duty tells or what passes; or leave out what else there is.
#[test]
fn an_author_hears_once_of_each_thing_that_they_clear() {
    let desk = Desk::open();
    let mut told = LacksTold::default();
    let failed = (Mover::Author(Does::Mend), "these checks failed: tests");
    let base = (Mover::Author(Does::Clear), "it goes into another branch");
    let hold = (Mover::Holder, "dry-architect holds it");
    let nothing = Vec::<(String, String)>::new();
    let to_author = |text: String| vec![("local_developer".to_owned(), text)];
    let short = commit_id(HEAD).short_sha().to_string();

    assert_eq!(
        desk.hears(&mut told, lacking("", slice::from_ref(&failed))),
        nothing
    );
    assert_eq!(
        desk.hears(&mut told, lacking("", slice::from_ref(&failed))),
        nothing
    );
    let both = lacking("", &[failed.clone(), base.clone(), hold.clone()]);
    assert_eq!(
        desk.hears(&mut told, both),
        to_author(format!(
            "{URL} at {short} waits for you:\n- {}\nBeside that:\n- {}\n- {}",
            base.1, failed.1, hold.1
        ))
    );
    let runs = (Mover::Nobody(Comes::Checks), "its checks still run");
    assert_eq!(desk.hears(&mut told, lacking("", &[runs])), nothing);
    let again = to_author(format!("{URL} at {short} waits for you:\n- {}", failed.1));
    assert_eq!(
        desk.hears(&mut told, lacking("", slice::from_ref(&failed))),
        again
    );
    let mut runs = lacking("", slice::from_ref(&failed));
    runs.lacks[0].why = format!("{}; still running: lints", failed.1);
    assert_eq!(desk.hears(&mut told, runs), nothing);
    let newer = Awaits {
        head: Some(commit_id("89abcdef0123")),
        ..lacking("", &[failed])
    };
    assert_eq!(desk.hears(&mut told, newer).len(), 1);
    for mover in [
        Mover::Author(Does::Solve),
        Mover::Author(Does::Answer),
        Mover::Author(Does::Finish),
        Mover::Reviewers(Vec::new()),
        Mover::Lead,
        Mover::Manager,
        Mover::Owner,
        Mover::Nobody(Comes::Merge),
    ] {
        let told = desk.hears(&mut told, lacking("", &[(mover.clone(), "it waits")]));
        assert_eq!(told, nothing, "{mover:?}");
    }
}

/// Breaks: ask for the hand-in while a review is missing; for a clean draft; or leave who merges by hand to find out alone,
/// or ask them where the line did already.
#[test]
fn a_request_is_handed_in_and_merged_by_hand_once_nothing_else_is_missing() {
    let desk = Desk::open();
    let mut told = LacksTold::default();
    desk.hears(&mut told, lacking("", &[]));
    let line = (Mover::Author(Does::HandIn), "it has no merge line");
    let review = (Mover::Reviewers(Vec::new()), "no approval");
    let nothing = Vec::<(String, String)>::new();
    let early = lacking("", &[line.clone(), review.clone()]);
    assert_eq!(desk.hears(&mut told, early), nothing);
    let draft = lacking(
        "",
        &[line.clone(), (Mover::Author(Does::Finish), "a draft")],
    );
    assert_eq!(desk.hears(&mut told, draft), nothing);
    let [(to, text)] = &desk.hears(&mut told, lacking("", &[line]))[..] else {
        panic!("one message");
    };
    assert_eq!(to, "local_developer");
    assert!(
        text.contains(&format!("`co pr hand {URL} --last`")),
        "{text}"
    );

    let by_hand = (Mover::Merger, "bo wrote on it");
    let reviewed = lacking("", &[by_hand.clone(), review]);
    assert_eq!(desk.hears(&mut told, reviewed), nothing);
    let asked = Awaits {
        silent: false,
        ..lacking("", slice::from_ref(&by_hand))
    };
    assert_eq!(desk.hears(&mut told, asked), nothing);
    let [(to, text)] = &desk.hears(&mut told, lacking("", &[by_hand]))[..] else {
        panic!("one message");
    };
    assert_ne!(to, "local_developer");
    let command = format!("`co pr merge {URL} --at {}`", commit_id(HEAD));
    assert!(text.contains(&command), "{text}");
}

/// Breaks, each in turn: ask while a row of another member lacks its word; ask nobody once the last one came; ask again at
/// each push of the author's; keep it to itself once another row joined and said its own; leave the word where the rows of the
/// others are; send the hand-in of a ready one there; call a second time once a plan that did not read reads again; or tell
/// nobody anything where one does not read.
#[test]
fn the_author_of_a_joint_request_is_called_to_hand_it_in_wherever_their_chat_is() {
    let desk = Desk::open();
    desk.hires_the_author(DEVELOPER);
    let mut told = LacksTold::default();
    desk.hears(&mut told, lacking("", &[]));
    let line = (Mover::Author(Does::HandIn), "it has no merge line");
    let draft = lacking(
        "",
        &[line.clone(), (Mover::Author(Does::Finish), "a draft")],
    );
    let calls = |told: &mut LacksTold, awaits: &Awaits| {
        let tells = desk.tells(told, awaits.clone()).into_iter();
        tells
            .map(|tell| (tell.address, tell.on, tell.text))
            .collect::<Vec<_>>()
    };
    let own = Action::work(DEVELOPER, "T-0001/Lock".parse().expect("a row"));
    let is_called = |heard: Vec<(String, About, String)>| {
        let [(to, on, text)] = &heard[..] else {
            panic!("one message: {heard:?}");
        };
        assert_eq!(to, "local_developer");
        assert_eq!(*on, About::Call(own.clone()));
        for command in [
            format!("`co pr hand {URL} --last`"),
            "`co take T-0001 Lock`".to_owned(),
        ] {
            assert!(text.contains(&command), "{text}");
        }
    };

    desk.is_joint(false);
    assert_eq!(calls(&mut told, &draft), []);
    desk.is_joint(true);
    is_called(calls(&mut told, &draft));
    let pushed = Awaits {
        head: Some(commit_id("89abcdef0123")),
        ..draft
    };
    assert_eq!(calls(&mut told, &pushed), []);
    desk.is_joint(false);
    assert_eq!(calls(&mut told, &pushed), []);
    desk.is_joint(true);
    is_called(calls(&mut told, &pushed));
    let unread = || {
        *desk.beside.joint.lock().whole() = Err(Refusal::new("the plan does not read"))
    };
    unread();
    assert_eq!(calls(&mut told, &pushed), []);
    desk.is_joint(true);
    assert_eq!(calls(&mut told, &pushed), []);
    is_called(calls(&mut told, &lacking("", slice::from_ref(&line))));

    desk.hears(&mut told, lacking("", &[]));
    unread();
    assert_eq!(calls(&mut told, &lacking("", &[line])).len(), 1);
}

/// Breaks: call an author of another role to the row as a developer's work; or call who stands in for one that left to the row
/// of that one.
#[test]
fn the_call_to_a_joint_hand_in_names_the_work_of_its_author_alone() {
    let hand_in = |desk: &Desk| {
        let mut told = LacksTold::default();
        desk.hears(&mut told, lacking("", &[]));
        desk.is_joint(true);
        let line = (Mover::Author(Does::HandIn), "it has no merge line");
        let mut tells = desk.tells(&mut told, lacking("", &[line]));
        let tell = tells.pop().expect("a message");
        assert!(tells.is_empty(), "one message: {tells:?}");
        tell
    };
    let desk = Desk::open();
    desk.hires_the_author("release-operator");
    let own = Action::work("release-operator", "T-0001/Lock".parse().expect("a row"));
    let tell = hand_in(&desk);
    assert_eq!(tell.address, "local_developer");
    assert_eq!(tell.on, About::Call(own));

    desk.staff(&Change::Fired {
        at: NOW.parse::<Timestamp>().expect("a moment").into(),
        name: "dry-developer".to_owned(),
    });
    let tell = hand_in(&desk);
    assert_eq!(tell.address, "local_team-lead");
    assert_eq!(tell.on, About::Named([pull(URL).into()].into()));
    assert!(tell.text.contains("`co pr hand "), "{}", tell.text);
    assert!(!tell.text.contains("`co take "), "{}", tell.text);
}

/// Breaks, each in turn: ask for the merge line of a request that somebody merged a moment ago; take what was not told for
/// told once it is open again; or tell nothing where GitHub does not answer.
#[test]
fn nobody_hears_of_a_request_that_ended_before_its_task_knows() {
    let desk = Desk::open();
    let mut told = LacksTold::default();
    desk.hears(&mut told, lacking("", &[]));
    let line = lacking("", &[(Mover::Author(Does::HandIn), "it has no merge line")]);
    let ended = |now| *desk.beside.ended.lock().whole() = now;
    ended(Ok([pull(URL)].into()));
    assert_eq!(desk.hears(&mut told, line.clone()), []);
    ended(Ok(BTreeSet::new()));
    assert_eq!(desk.hears(&mut told, line.clone()).len(), 1);
    desk.hears(&mut told, lacking("", &[]));
    ended(Err(Refusal::new("GitHub is away")));
    assert_eq!(desk.hears(&mut told, line).len(), 1);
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

/// Break: take a merge line that rang its reader once for heard, though the reader put it off until the merge itself.
#[test]
fn a_merge_that_its_reader_put_off_until_it_happened_is_told_once_it_can_be_made() {
    let desk = Desk::open();
    let mut told = LacksTold::default();
    desk.hears(&mut told, lacking("", &[]));
    let by_hand = || Awaits {
        silent: false,
        ..lacking("", &[(Mover::Merger, "a note asks something")])
    };
    assert_eq!(desk.hears(&mut told, by_hand()), []);

    let (id, at) = (
        "M-900001".parse().expect("a message"),
        NOW.parse::<Timestamp>().expect("a time").into(),
    );
    let ask = WatcherNotice {
        address: "local_team-lead".to_owned(),
        to: vec!["local_team-lead".to_owned()],
        text: "Merge it.".to_owned(),
        at,
        wake: Wake::Now,
    };
    let ask = Sent {
        sender: "local_developer".to_owned(),
        notice: false,
        ..ask.sent(id)
    };
    let line = MergeLine {
        id,
        by: "local_developer".to_owned(),
        pr: pull(URL),
        sha: HEAD.to_owned(),
        tested_on: None,
        unnamed: None,
        by_itself: None,
        what: None,
    };
    let parked = Parked {
        id,
        by: "local_team-lead".to_owned(),
        at,
        until: Until::Settled(pull(URL)),
        reason: "its checks run".to_owned(),
    };
    let records = vec![
        Record::Sent(ask),
        Record::MergeLine(line),
        Record::Parked(parked),
    ];
    desk.room.add(records).expect("the records");
    let [(_, text)] = &desk.hears(&mut told, by_hand())[..] else {
        panic!("one message");
    };
    assert!(text.contains("`co pr merge"), "{text}");
    assert_eq!(desk.hears(&mut told, by_hand()), []);
}

/// Breaks: give a team lead the command for a merge that the settings leave to a manager; tell the managers what an offer
/// tells them; or tell them of a line that rang them itself.
#[test]
fn a_merge_that_is_a_managers_alone_is_told_to_the_managers() {
    let desk = Desk::open();
    let mut told = LacksTold::default();
    desk.hears(&mut told, lacking("", &[]));
    let path = (Mover::Manager, "Cargo.lock is one of by_hand_paths");
    let unoffered = |lacks: &[(Mover, &str)]| {
        let mut awaits = lacking("", lacks);
        awaits.lacks[0].unoffered = true;
        awaits
    };
    let nothing = Vec::<(String, String)>::new();
    let offered = lacking("", slice::from_ref(&path));
    assert_eq!(desk.hears(&mut told, offered), nothing);
    let both = [path.clone(), (Mover::Manager, "a manager judges it")];
    assert_eq!(desk.hears(&mut told, unoffered(&both)), nothing);
    let rang = Awaits {
        silent: false,
        ..unoffered(slice::from_ref(&path))
    };
    assert_eq!(desk.hears(&mut told, rang), nothing);
    desk.hears(&mut told, lacking("", &[]));

    let importance = (Mover::Merger, "src/login.rs is security");
    let [(to, text)] = &desk.hears(&mut told, unoffered(&[path, importance]))[..] else {
        panic!("one message");
    };
    assert_eq!(to, "manager");
    let command = format!("`co pr merge {URL} --at {}`", commit_id(HEAD));
    assert!(text.contains(&command), "{text}");
}

/// Break: tell the member who linked it to mend what only its outside author can.
#[test]
fn nobody_is_told_to_mend_the_request_of_an_outside_author() {
    let desk = Desk::open();
    let outside = PrOutside {
        url: pull(URL),
        author: "grace".to_owned(),
    };
    desk.tasks
        .append("T-0001", &session("local_manager"), outside.into(), None)
        .expect("an outside author");
    let mut told = LacksTold::default();
    desk.hears(&mut told, lacking("", &[]));
    let failed = (Mover::Author(Does::Mend), "these checks failed: tests");
    let heard = desk.hears(&mut told, lacking("", &[failed]));
    assert_eq!(heard, Vec::<(String, String)>::new());
    let by_hand = (Mover::Merger, "grace is a stranger");
    assert_eq!(desk.hears(&mut told, lacking("", &[by_hand])).len(), 1);
}

/// Breaks: tell the author who was just told that somebody else goes on; or count it as told, from then or from before, and
/// who takes it never hears.
#[test]
fn what_a_let_go_request_lacks_is_told_to_who_takes_it() {
    let desk = Desk::open();
    let writes = |body: Body| {
        let written =
            desk.tasks
                .append("T-0001", &session("local_developer"), body, None);
        written.expect("a write");
    };
    let LetGo { taken, row, left } = LetGo::new();
    for body in [taken.clone().into(), row.into(), left.into()] {
        writes(body);
    }
    let mut told = LacksTold::default();
    desk.hears(&mut told, lacking("", &[]));
    let failed = [(Mover::Author(Does::Mend), "these checks failed: tests")];
    let heard = desk.hears(&mut told, lacking("", &failed));
    assert_eq!(heard, Vec::<(String, String)>::new());
    writes(taken.clone().into());
    let to_author = |told: &mut LacksTold| {
        let heard = desk.hears(told, lacking("", &failed)).into_iter();
        heard.map(|(to, _)| to).collect::<Vec<String>>()
    };
    assert_eq!(to_author(&mut told), ["local_developer"]);
    // What its author was told before the let-go is news to whoever takes it, and one message tells it.
    writes(LetGo::new().left.into());
    assert_eq!(to_author(&mut told), Vec::<String>::new());
    writes(taken.into());
    assert_eq!(to_author(&mut told), ["local_developer"]);
    assert_eq!(to_author(&mut told), Vec::<String>::new());
}

/// Breaks, each in turn: take an approve of no named role for none that is missing; count what a reviewer clears beside an
/// approve; name a group twice that two lacks hold; or take a judgement that something changed since for one that holds.
#[test]
fn what_a_request_lacks_of_its_reviews_is_told_by_its_approves_alone() {
    let reviews = |lacks: &[(Mover, &str)]| {
        let desk = Desk::open();
        let said = lacking("first", lacks);
        desk.says.send(Ok(said)).expect("the judge listens");
        desk.told();
        let all = desk.looks.lacks();
        all.get(&pull(URL)).expect("it was judged").clone()
    };
    let any = Mover::Reviewers(Vec::new());
    let of = |role: &str| Mover::Reviewers(vec![vec![role.to_owned()]]);
    let lacks = |missing: Missing| {
        let head = Some(commit_id(HEAD));
        ReviewsJudged::Lacks(LacksReviews {
            head,
            missing,
            answers: 0,
        })
    };
    assert_eq!(reviews(&[(any.clone(), APPROVE)]), lacks(Missing::Any));
    assert_eq!(
        reviews(&[(any.clone(), "an answer that nobody judged")]),
        ReviewsJudged::Whole
    );
    let architect = lacks(Missing::Of(vec![vec!["architect".to_owned()]]));
    let twice = [(of("architect"), APPROVE), (of("architect"), APPROVE)];
    assert_eq!(reviews(&twice), architect);
    let beside = [(any, APPROVE), (of("architect"), APPROVE)];
    assert_eq!(reviews(&beside), architect);

    // Whether an approve lacks, or the judgement of answers alone.
    let answers = |lacks: [usize; 2]| {
        let desk = Desk::open();
        let mut said = lacking("first", &twice);
        for (lack, answers) in said.lacks.iter_mut().zip(lacks) {
            lack.answers = answers;
        }
        desk.says.send(Ok(said)).expect("the judge listens");
        desk.told();
        match desk.looks.lacks().remove(&pull(URL)) {
            Some(ReviewsJudged::Lacks(lacks)) => lacks.answers,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!([answers([2, 1]), answers([2, 0])], [3, 0]);
}
