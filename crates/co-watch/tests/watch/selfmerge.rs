//! The merge lines that merge by themselves: when one is started, what is never started twice, and what is told.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    path::Path,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
    time::Duration,
};

use co_core::{
    Acts,
    Decision,
    Doer,
    LintsPassed,
    PrLinked,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    StaffLimits,
    TEAM_LEAD,
    UnreadFiles,
    WATCHER,
};
use co_fixtures::{
    clock::StoppedAt,
    github::{
        Batch,
        FakeGitHub,
        nothing_before,
    },
    pr,
    settings::settings,
    tasks::{
        HEAD,
        TaskFolder,
        URL,
        pull,
        session,
        verdict_of,
    },
};
use co_github::{
    Act,
    ActError,
    Acting,
    AskAgain,
    Before,
    HeldBack,
    MergeMethod,
    Seen,
};
use co_messages::{
    doubles::{
        OpenPrs,
        Password,
        Unasked,
    },
    members::KeptStaff,
    messages::{
        mailroom::{
            Mailroom,
            Runners,
        },
        record::{
            ByItself,
            MergeLine,
            Merged,
            PrHold,
            Record,
            SelfMergeOff,
            SelfMergeStarted,
            Sent,
            Switch,
            Wake,
        },
        room::Room,
    },
    msg::{
        acted::AskedAct,
        decisions::LogEnd,
        notices::WatcherSends,
        self_merge::{
            Complete,
            Standing,
        },
    },
    send::Sending,
};
use co_store::called::called;
use co_watch::{
    callersindex::{
        Reviewed,
        UnderReview,
    },
    duty::{
        Duties,
        Duty as _,
        Passed,
        Records,
        Tell,
    },
    event::GitHubEvent,
    hook::Kind,
    offers::OfferNews,
    openchanges::Here,
    prs::Hears as _,
    selfmerge::{
        Judged,
        Judges,
        SelfMerging,
        Told,
        Unmerged,
    },
    turns::TurnServed,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    duties::Exchanging,
    moves::room,
};

const NOW: &str = "2026-12-20T10:00:00+00:00";
const LATER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SECOND: &str = pr!(10);
const UNLINKED: &str = pr!(11);
const AUTHOR: &str = "local_developer";
const MANAGER: &str = "local_manager";

/// What the rules say of each request, whose judgement was asked, and what happens during the next one.
#[derive(Default)]
struct Rules {
    /// What the store holds against each merge at the last look.
    against: Option<Refusal>,
    says: BTreeMap<String, Result<Standing, Refusal>>,
    asked: Vec<String>,
    /// Of how many requests each judgement was told ahead.
    ahead: Vec<usize>,
    /// What happens while the judgement of that number is made, the first being 1.
    meanwhile: Option<(usize, Box<dyn FnOnce() + Send>)>,
}

/// Which requests are open is not known yet.
pub(crate) struct Unknown;

impl Reviewed for Unknown {
    fn repositories(&self) -> BTreeSet<Repo> {
        BTreeSet::new()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        None
    }
}

#[derive(Clone, Default)]
struct Judge(Arc<Mutex<Rules>>);

impl Judge {
    fn rules(&self) -> MutexGuard<'_, Rules> {
        self.0.lock().expect("the rules")
    }
}

impl Judges for Judge {
    type Ahead = Vec<PullRequestRef>;

    fn ahead(&self, prs: &[PullRequestRef]) -> Vec<PullRequestRef> {
        prs.to_vec()
    }

    fn standing(
        &self,
        pr: &PullRequestRef,
        ahead: &Vec<PullRequestRef>,
    ) -> Result<Standing, Refusal> {
        let mut rules = self.rules();
        rules.ahead.push(ahead.len());
        rules.asked.push(pr.to_string());
        let answer = rules.says[&pr.to_string()].clone();
        let asked = rules.asked.len();
        let meanwhile = rules.meanwhile.take_if(|(at, _)| *at == asked);
        drop(rules);
        if let Some((_, happens)) = meanwhile {
            happens();
        }
        answer
    }

    fn unstopped(&self, _: &Complete) -> Result<(), Refusal> {
        self.rules().against.clone().map_or(Ok(()), Err)
    }
}

/// GitHub as the merges change it: what a start answers, what a later read shows, and what was started.
struct World {
    room: Arc<Room>,
    start: Seen,
    seen: Seen,
    draft: bool,
    /// Each merge started, with whether the log held it by then.
    started: Vec<(String, String, bool)>,
}

#[derive(Clone)]
struct Merges(Arc<Mutex<World>>);

impl Merges {
    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().expect("the world")
    }
}

impl Acting for Merges {
    fn before(&self, _: &Act, _: &Doer, pressed: bool) -> Result<Before, ActError> {
        assert!(!pressed, "nobody pressed it");
        Ok(before(self.world().draft))
    }

    fn start(&self, act: &Act, _: &Doer, _: &Before) -> Seen {
        let mut world = self.world();
        let written = world.room.read(|mailroom| {
            mailroom
                .open_self_merges()
                .any(|merge| merge.start.act == *act)
        });
        let pr = act.pr().expect("a merge's request").to_string();
        world.started.push((pr, act.head().to_string(), written));
        world.start.clone()
    }

    fn seen(&self, _: &Act, _: &Before, _: Option<&str>) -> Seen {
        self.world().seen.clone()
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }
}

fn before(draft: bool) -> Before {
    Before {
        draft,
        ..nothing_before(NOW.parse().expect("a moment"))
    }
}

fn done() -> Seen {
    Seen::Done {
        link: Some(URL.to_owned()),
        by: Some("a-merger".to_owned()),
    }
}

fn not_done() -> Seen {
    Seen::NotDone {
        why: "GitHub refused it".to_owned(),
    }
}

/// Nobody can tell; worth another read for a time, or not.
fn unknown(worth: bool) -> Seen {
    Seen::Unknown {
        why: "GitHub gave no answer".to_owned(),
        until: worth.then(|| "2026-12-20T10:20:00+00:00".parse().expect("a moment")),
    }
}

fn line(id: &str, url: &str, head: &str, by_itself: bool) -> MergeLine {
    MergeLine {
        id: id.parse().expect("a message"),
        by: AUTHOR.to_owned(),
        pr: url.parse().expect("a pull request"),
        sha: head.to_owned(),
        tested_on: None,
        unnamed: None,
        by_itself: by_itself.then(|| ByItself { after: Vec::new() }),
        what: None,
    }
}

fn complete(line: MergeLine) -> Complete {
    Complete {
        act: Act::Merge {
            pr: line.pr.clone(),
            head: line.sha.parse().expect("a commit"),
            base: "main".to_owned(),
            how: MergeMethod::Squash,
            approves: false,
        },
        approved: vec!["developer dry-peer".to_owned()],
        judged: None,
        wait: SignedDuration::ZERO,
        checked: None,
        line,
    }
}

fn left(why: &str) -> Result<Standing, Refusal> {
    Ok(Standing::Left {
        why: vec![why.to_owned()],
        base: false,
        bond: false,
        readers: BTreeMap::new(),
    })
}

/// The staffed task with request 9 open, its author's complete line for it, the switch on, and the duty.
pub(crate) struct Desk {
    tasks: Arc<TaskFolder>,
    room: Arc<Room>,
    judge: Judge,
    merges: Merges,
    pub(crate) news: OfferNews,
    duty: SelfMerging<FakeGitHub, Judge, Merges>,
    told: BTreeMap<PullRequestRef, Told>,
    now: Timestamp,
}

impl Desk {
    pub(crate) fn open() -> Desk {
        let tasks = TaskFolder::open();
        tasks.staffed();
        let mut github = FakeGitHub::new();
        github
            .states
            .extend([URL, SECOND].map(|url| (url.to_owned(), PrState::Open)));
        let room = room(&tasks.suite().root().join("messages"));
        let judge = Judge::default();
        let merges = Merges(Arc::new(Mutex::new(World {
            room: Arc::clone(&room),
            start: done(),
            seen: done(),
            draft: false,
            started: Vec::new(),
        })));
        let news = OfferNews::of(Arc::clone(&room));
        let staff = Arc::new(KeptStaff::of(Arc::clone(tasks.shared().reading())));
        let now: Timestamp = NOW.parse().expect("a moment");
        let duty = SelfMerging {
            sending: Sending {
                room: Arc::clone(&room),
                staff: staff.clone(),
                secrets: Arc::new(Password),
                settlements: Arc::new(OpenPrs),
                hearing: Arc::new(Unasked),
                clock: Arc::new(StoppedAt(now)),
                settings: settings(StaffLimits::default()),
            },
            staff,
            github: Arc::new(github),
            judge: judge.clone(),
            acting: merges.clone(),
            acts: Acts::read(Path::new("no folder"), true).expect("the usual doers"),
            again: AskAgain {
                times: 1,
                apart: Duration::ZERO,
            },
            turns: Arc::new(TurnServed {
                state: tasks.suite().root().to_owned(),
                reviewed: Arc::new(Unknown),
                here: Here { places: Vec::new() },
                writes: Mutex::default(),
            }),
            news: news.clone(),
            judged: Judged::default(),
        };
        let desk = Desk {
            tasks: Arc::new(tasks),
            room,
            judge,
            merges,
            news,
            duty,
            told: BTreeMap::new(),
            now,
        };
        let second = PrLinked {
            url: pull(SECOND).into(),
            author: String::new(),
        };
        desk.tasks
            .append("T-0001", &session(AUTHOR), second.into(), None)
            .expect("request 10");
        desk.switches(true);
        desk.asks("M-900001", URL, HEAD);
        desk
    }

    fn add(&self, record: Record) {
        self.room.add(vec![record]).expect("a record");
    }

    fn switches(&self, on: bool) {
        self.add(match on {
            true => Record::SelfMergeOn(Switch {
                by: MANAGER.to_owned(),
                at: NOW.parse().expect("a moment"),
            }),
            false => Record::SelfMergeOff(goes_off()),
        });
    }

    fn is_on(&self) -> bool {
        self.room.read(|mailroom| mailroom.self_merge().is_some())
    }

    /// The author's line for `url` at `head`, which nothing keeps from merging.
    fn asks(&self, id: &str, url: &str, head: &str) {
        let line = line(id, url, head, true);
        self.add(Record::MergeLine(line.clone()));
        self.says(url, Ok(Standing::Merges(Box::new(complete(line)))));
    }

    pub(crate) fn says(&self, url: &str, standing: Result<Standing, Refusal>) {
        self.judge.rules().says.insert(url.to_owned(), standing);
    }

    /// Has `happens` happen during the judgement of that number from here.
    fn meanwhile(&self, at: usize, happens: impl FnOnce(&Room) + Send + 'static) {
        let room = Arc::clone(&self.room);
        let mut rules = self.judge.rules();
        let at = rules.asked.len() + at;
        rules.meanwhile = Some((at, Box::new(move || happens(&room))));
    }

    /// What a start answers and what each later read shows.
    fn shows(&self, start: Seen, seen: Seen) {
        let mut world = self.merges.world();
        world.start = start;
        world.seen = seen;
    }

    fn github(&mut self) -> &mut FakeGitHub {
        Arc::get_mut(&mut self.duty.github).expect("no pass runs")
    }

    fn is_now(&mut self, url: &str, state: PrState) {
        self.github().states.insert(url.to_owned(), state);
    }

    /// One pass `minutes` after the last: what it tells the author, line by line.
    pub(crate) fn passes(&mut self, minutes: u64) -> Vec<String> {
        self.tells(minutes, AUTHOR)
    }

    /// One pass `minutes` after the last: what it tells `sender`, line by line, and nobody else. Each request has a
    /// message of its own.
    fn tells(&mut self, minutes: u64, sender: &str) -> Vec<String> {
        self.now += Duration::from_secs(60 * minutes);
        let tells = self.duty.pass(&mut self.told, self.now).expect("a pass");
        let lines = |tell: &Tell| {
            assert_eq!(tell.address, sender);
            assert!(tell.notice);
            assert_eq!(tell.wake, Wake::Now);
            let said = tell.text.lines().filter(|line| line.starts_with("- "));
            let said = said.map(str::to_owned).collect::<Vec<_>>();
            let of: BTreeSet<_> =
                said.iter().map(|line| line.split(' ').nth(1)).collect();
            assert_eq!(of.len(), 1, "one request a message: {tell:?}");
            said
        };
        tells.iter().flat_map(lines).collect()
    }

    /// The daemon stops and starts: only the log and what was told are kept.
    fn starts_anew(&mut self) {
        self.duty.judged = Judged::default();
    }

    /// The requests started so far.
    fn started(&self) -> Vec<String> {
        let world = self.merges.world();
        world.started.iter().map(|(pr, ..)| pr.clone()).collect()
    }

    pub(crate) fn judged(&self) -> usize {
        self.judge.rules().asked.len()
    }

    /// What the log tells the manager.
    fn notices(&self) -> Vec<Sent> {
        self.room
            .read(|mailroom| mailroom.inbox(MANAGER).unread().cloned().collect())
    }

    fn open_merges(&self) -> usize {
        self.room
            .read(|mailroom| mailroom.open_self_merges().count())
    }

    /// The end of a check suite.
    fn hears_of(&self, number: Option<u64>, head: Option<&str>) {
        self.hears(Kind::CheckSuite, number, head, false);
    }

    fn hears(&self, kind: Kind, number: Option<u64>, head: Option<&str>, going: bool) {
        self.news.hear(&GitHubEvent {
            delivery: None,
            kind,
            repo: URL.parse::<PullRequestRef>().expect("a pull request").repo,
            number,
            head: head.map(|head| head.parse().expect("a commit")),
            outside: None,
            going,
            change: None,
            branch: None,
            workflow: None,
            base: None,
        });
    }

    /// The daemon stopped right after it wrote down the start of request 9's merge.
    fn stopped_in_the_middle() -> Desk {
        let desk = Desk::open();
        let Complete {
            line,
            act,
            approved,
            ..
        } = complete(line("M-900001", URL, HEAD, true));
        desk.add(Record::SelfMergeStarted(SelfMergeStarted {
            line: line.id,
            at: NOW.parse().expect("a moment"),
            act,
            approved,
            before: before(false),
        }));
        desk
    }
}

fn goes_off() -> SelfMergeOff {
    SelfMergeOff {
        by: MANAGER.to_owned(),
        at: NOW.parse().expect("a moment"),
        pr: None,
    }
}

/// Breaks: start what the log holds without an end, and GitHub is asked twice for one merge; or tell the managers of it.
#[test]
fn a_stop_right_after_the_start_was_written_starts_nothing_twice() {
    let mut desk = Desk::stopped_in_the_middle();
    desk.shows(done(), unknown(true));
    assert_eq!(desk.passes(0), Vec::<String>::new());
    desk.starts_anew();
    assert_eq!(desk.passes(1), Vec::<String>::new());
    assert_eq!(
        (desk.started(), desk.judged(), desk.open_merges()),
        (vec![], 0, 1)
    );

    desk.shows(done(), done());
    desk.passes(1);
    assert_eq!((desk.started(), desk.open_merges()), (vec![], 0));
    assert_eq!(
        desk.notices(),
        [],
        "a merge as it was started asks nothing of the managers"
    );
    assert!(desk.is_on());
}

/// Breaks: read a merge whose time is over again and again; or start it anew at the head it did not merge at.
#[test]
fn a_stop_in_the_middle_with_the_request_still_open_is_told_once_and_merges_nothing() {
    let mut desk = Desk::stopped_in_the_middle();
    desk.shows(done(), not_done());
    desk.passes(0);
    desk.starts_anew();
    desk.hears_of(Some(9), None);
    desk.passes(60);
    assert_eq!((desk.started(), desk.open_merges()), (vec![], 0));
    let notices = desk.notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].text.contains("did not: GitHub refused it"),
        "{}",
        notices[0].text
    );
    assert_eq!(notices[0].wake, Some(Wake::Now));
    assert!(desk.is_on(), "nothing merged otherwise");

    desk.shows(done(), done());
    desk.asks("M-900002", URL, LATER);
    desk.passes(1);
    assert_eq!(desk.started(), [URL], "another head is another merge");
}

/// Breaks: start before it is written down; or judge the second before the first has ended.
#[test]
fn complete_lines_merge_one_after_the_other_each_written_down_first() {
    let mut desk = Desk::open();
    desk.asks("M-900002", SECOND, LATER);
    assert_eq!(desk.passes(0), Vec::<String>::new());
    let expected = [(URL, HEAD), (SECOND, LATER)]
        .map(|(url, head)| (url.to_owned(), head.to_owned(), true));
    assert_eq!(desk.merges.world().started, expected);
    assert_eq!(desk.notices(), []);
    assert_eq!(
        desk.judge.rules().asked,
        [URL, URL, SECOND, SECOND],
        "each is judged anew right before it starts"
    );
}

/// Breaks: start it before the wait after its line is over, or not once it is; count the wait from the first judgement, or
/// from the line alone where a verdict came after it; start one that a member held meanwhile; or start one whose line the log does not hold.
#[test]
fn a_complete_line_waits_the_time_its_company_gives_a_hold() {
    let waiting = |sent: bool, judged: Option<&str>| {
        let desk = Desk::open();
        let line = line("M-900001", URL, HEAD, true);
        if sent {
            desk.add(Record::Sent(Sent {
                id: line.id,
                at: NOW.parse().expect("a moment"),
                sender: AUTHOR.to_owned(),
                name: "dry-developer".to_owned(),
                to: vec![MANAGER.to_owned()],
                address: "manager".to_owned(),
                text: "Merge it.".to_owned(),
                answer: false,
                reply: None,
                meeting: None,
                notice: false,
                no_deadline: false,
                moved_from: None,
                asks_back: false,
                acts: Vec::new(),
                files: Vec::new(),
                follows: None,
                offer: false,
                wake: None,
                about: None,
                from: None,
                teller: None,
            }));
        }
        let complete = Complete {
            judged: judged.map(|at| at.parse().expect("a moment")),
            wait: SignedDuration::from_mins(5),
            ..complete(line)
        };
        desk.says(URL, Ok(Standing::Merges(Box::new(complete))));
        desk
    };
    let mut desk = waiting(true, None);
    assert_eq!(desk.passes(3), Vec::<String>::new());
    assert_eq!(desk.passes(1), Vec::<String>::new());
    assert_eq!(desk.started(), Vec::<String>::new());
    let next = desk.duty.every(desk.now);
    assert_eq!(next, Duration::from_secs(60), "it wakes as the wait ends");
    desk.passes(1);
    assert_eq!(desk.started(), [URL]);

    let mut approved = waiting(true, Some("2026-12-20T10:03:00+00:00"));
    approved.passes(7);
    assert_eq!(approved.started(), Vec::<String>::new());
    approved.passes(1);
    assert_eq!(approved.started(), [URL]);

    let mut held = waiting(true, None);
    held.passes(1);
    held.says(URL, left("a member holds it"));
    held.passes(5);
    assert_eq!(held.started(), Vec::<String>::new());

    let mut unlogged = waiting(false, None);
    for minutes in [6, 6] {
        assert_eq!(unlogged.passes(minutes), Vec::<String>::new());
    }
    let told = unlogged.passes(6).join("");
    assert!(told.contains("the log does not hold M-900001"), "{told}");
    assert_eq!(unlogged.started(), Vec::<String>::new());
}

/// Break: go on to the next line while nobody knows whether the first merged.
#[test]
fn a_merge_nobody_can_tell_of_yet_keeps_the_others_of_its_repository() {
    let mut desk = Desk::open();
    desk.asks("M-900002", SECOND, LATER);
    desk.shows(unknown(true), unknown(true));
    desk.passes(0);
    desk.passes(1);
    assert_eq!(
        (desk.started(), desk.open_merges()),
        (vec![URL.to_owned()], 1)
    );
    assert_eq!(desk.duty.every(desk.now), Duration::from_secs(60));

    desk.shows(done(), done());
    desk.passes(1);
    assert_eq!(desk.started(), [URL, SECOND]);
    assert!(desk.is_on());
}

/// A member presses the request by hand in the seconds in which the daemon does: its press waits, and finds the request merged,
/// or that it is still open. Breaks: turn it off for either; or start the open one again at once.
#[test]
fn a_press_by_hand_beside_the_daemons_leaves_it_on() {
    let mut desk = Desk::open();
    desk.asks("M-900002", SECOND, LATER);
    desk.shows(done(), done());
    desk.is_now(URL, PrState::Merged);
    desk.passes(0);
    assert_eq!((desk.is_on(), desk.open_merges()), (true, 0));
    assert_eq!(desk.started(), [URL, SECOND]);

    let mut desk = Desk::open();
    desk.shows(not_done(), not_done());
    desk.passes(0);
    assert_eq!((desk.is_on(), desk.started().len()), (true, 1));
    desk.shows(done(), done());
    desk.passes(1);
    assert_eq!((desk.is_on(), desk.open_merges()), (true, 0));
    assert_eq!(desk.notices(), []);
}

/// Breaks: read the switch, the holds or the line only before the judgement; or take the first judgement for the second.
#[test]
fn a_word_against_it_while_it_is_judged_keeps_it_from_starting() {
    type Word = fn(&Room);
    let words: [(&str, Word); 4] = [
        ("the switch goes off", |room| {
            room.add(vec![Record::SelfMergeOff(goes_off())])
                .expect("a record");
        }),
        ("a hold set on it", |room| {
            let hold = Record::PrHeld(PrHold {
                pr: URL.parse().expect("a pull request"),
                by: "local_architect".to_owned(),
                at: NOW.parse().expect("a moment"),
                reason: "I look into it".to_owned(),
                finder: None,
            });
            room.add(vec![hold]).expect("a record");
        }),
        ("a line of its author without the word", |room| {
            let line = Record::MergeLine(line("M-900002", URL, HEAD, false));
            room.add(vec![line]).expect("a record");
        }),
        ("a line of its author at another head", |room| {
            let line = Record::MergeLine(line("M-900002", URL, LATER, true));
            room.add(vec![line]).expect("a record");
        }),
    ];
    for (word, says) in words {
        for judgement in [1, 2] {
            let mut desk = Desk::open();
            desk.meanwhile(judgement, says);
            desk.passes(0);
            assert_eq!(
                desk.started(),
                Vec::<String>::new(),
                "{word} during judgement {judgement}"
            );
            assert_eq!(desk.open_merges(), 0, "{word}");
        }
    }

    let mut desk = Desk::open();
    let judge = desk.judge.clone();
    desk.meanwhile(1, move |_| {
        judge
            .rules()
            .says
            .insert(URL.to_owned(), left("its checks failed"));
    });
    assert_eq!(desk.passes(0), Vec::<String>::new());
    assert_eq!(desk.judged(), 2);
    assert_eq!(desk.started(), Vec::<String>::new());
}

/// Break: tell what a judgement found though the request merged meanwhile, and its author reads that it does not merge.
#[test]
fn a_request_that_merged_while_its_line_was_judged_is_told_to_nobody() {
    let mut desk = Desk::open();
    desk.says(URL, left("its author has no merge line open on it"));
    desk.meanwhile(1, |room| {
        let merged = Record::Merged(Merged {
            pr: URL.parse().expect("a pull request"),
            at: NOW.parse().expect("a moment"),
            head: HEAD.to_owned(),
            commit: LATER.to_owned(),
        });
        room.add(vec![merged]).expect("a record");
    });
    assert_eq!(desk.passes(0), Vec::<String>::new());
}

/// The merge answers its author's line at once, and the daemon's own stands until the log tells of the merge. Break: tell a lead of
/// what a task has as merged, before its line is judged or once it was.
#[test]
fn a_request_that_its_task_has_as_merged_is_told_to_nobody() {
    let own = || MergeLine {
        by: WATCHER.to_owned(),
        ..line("M-900002", SECOND, HEAD, true)
    };
    let settles = |tasks: &TaskFolder| {
        let settled = PrSettled {
            url: pull(SECOND).into(),
            state: PrState::Merged,
        };
        tasks
            .append("T-0001", &session(WATCHER), settled.into(), None)
            .expect("its end");
    };
    let desk = || {
        let desk = Desk::open();
        desk.says(URL, Ok(Standing::Waits));
        desk.add(Record::MergeLine(own()));
        desk.says(SECOND, left("its author has no merge line open on it"));
        desk
    };
    let mut before = desk();
    settles(&before.tasks);
    assert_eq!(before.passes(0), Vec::<String>::new());
    assert_eq!(before.judge.rules().asked, [URL]);

    let mut during = desk();
    let tasks = Arc::clone(&during.tasks);
    during.meanwhile(2, move |_| settles(&tasks));
    assert_eq!(during.passes(0), Vec::<String>::new());
    assert_eq!(during.judge.rules().asked, [URL, SECOND]);
}

/// Breaks: leave the last look out; or take what it finds for a judgement that failed for good.
#[test]
fn what_the_store_holds_against_it_at_the_last_look_keeps_it_from_starting() {
    let mut desk = Desk::open();
    desk.judge.rules().against = Some(Refusal::new("all work is held"));
    assert_eq!(desk.passes(0), Vec::<String>::new());
    assert_eq!((desk.started(), desk.open_merges()), (vec![], 0));
    desk.judge.rules().against = None;
    desk.passes(5);
    assert_eq!(desk.started(), [URL]);
}

/// Breaks: wait for checks for ever; count the time anew at each of their events; or tell of a later head's too.
#[test]
fn checks_that_do_not_end_are_told_once() {
    let mut desk = Desk::open();
    desk.says(URL, Ok(Standing::Runs));
    assert_eq!(desk.passes(0), Vec::<String>::new());
    desk.hears_of(Some(9), None);
    assert_eq!(desk.passes(300), Vec::<String>::new());
    let why = "its checks have not ended for 6 hours (its author looks why)";
    assert_eq!(desk.passes(60), [format!("- {URL} at {HEAD}: {why}")]);
    assert_eq!(desk.passes(360), Vec::<String>::new());

    desk.asks("M-900002", URL, LATER);
    desk.says(URL, Ok(Standing::Runs));
    assert_eq!(desk.passes(1), Vec::<String>::new());
    assert_eq!(desk.passes(360), Vec::<String>::new());
    assert_eq!(desk.started(), Vec::<String>::new());
}

/// Break: start it, which marks a draft ready.
#[test]
fn a_request_that_became_a_draft_since_it_was_judged_is_not_started() {
    let mut desk = Desk::open();
    desk.merges.world().draft = true;
    desk.passes(0);
    assert_eq!((desk.started(), desk.open_merges()), (vec![], 0));
}

/// Break: judge a line while the switch is off.
#[test]
fn nothing_merges_while_the_switch_is_off_and_all_is_judged_once_it_is_on() {
    let mut desk = Desk::open();
    desk.switches(false);
    assert_eq!(desk.passes(0), Vec::<String>::new());
    assert_eq!((desk.judged(), desk.started()), (0, vec![]));
    desk.switches(true);
    desk.passes(0);
    assert_eq!(desk.started(), [URL]);
}

/// Breaks: leave the switch on after a merge that was not started so, or where nobody can tell; or turn it off after a
/// plain refusal.
#[test]
fn what_nobody_started_turns_it_off_and_a_refusal_does_not() {
    let cases = [
        ("merged otherwise", not_done(), Some(PrState::Merged), false),
        (
            "nobody can tell",
            unknown(false),
            Some(PrState::Open),
            false,
        ),
        ("closed", not_done(), Some(PrState::Closed), true),
    ];
    for (case, seen, state, stays) in cases {
        let mut desk = Desk::open();
        desk.asks("M-900002", SECOND, LATER);
        desk.shows(seen, done());
        if let Some(state) = state {
            desk.is_now(URL, state);
        }
        let merges = desk.merges.clone();
        desk.meanwhile(3, move |_| merges.world().start = done());
        desk.passes(0);
        assert_eq!(desk.is_on(), stays, "{case}");
        let started: &[&str] = if stays { &[URL, SECOND] } else { &[URL] };
        assert_eq!(desk.started(), started, "{case}");
        let first = desk.notices().remove(0);
        assert_eq!(first.wake, Some(Wake::Now), "{case}");
        assert_eq!(
            first.text.contains("Merging by itself is off"),
            !stays,
            "{case}: {}",
            first.text
        );
        assert_eq!(desk.open_merges(), 0, "{case}");
    }
}

/// Breaks: leave the merge to a person at the first refusal; start it a third time; start it anew though the second look
/// finds something; or keep the second refusal from the line's sender.
#[test]
fn a_refused_merge_starts_once_more_where_nothing_is_missing() {
    let mut desk = Desk::open();
    desk.shows(not_done(), not_done());
    desk.passes(0);
    assert_eq!((desk.started().len(), desk.open_merges()), (1, 0));
    assert_eq!(desk.notices(), [], "the next look may merge it");
    desk.shows(done(), done());
    desk.passes(1);
    assert_eq!(desk.started(), [URL, URL]);
    assert_eq!(desk.notices(), []);

    let mut desk = Desk::open();
    desk.shows(not_done(), not_done());
    for _ in 0..3 {
        desk.passes(1);
    }
    assert_eq!(desk.started(), [URL, URL]);
    let told = |member: &str| {
        let unread = |mailroom: &Mailroom| {
            mailroom
                .inbox(member)
                .unread()
                .cloned()
                .collect::<Vec<Sent>>()
        };
        desk.room.read(unread)
    };
    for member in [MANAGER, AUTHOR] {
        let told = told(member);
        assert_eq!(told.len(), 1, "{member}: {told:?}");
        assert!(
            told[0].text.contains("did not: GitHub refused it"),
            "{}",
            told[0].text
        );
    }
    assert!(desk.is_on());

    let mut desk = Desk::open();
    desk.shows(not_done(), not_done());
    desk.passes(0);
    desk.says(URL, left("it conflicts with main"));
    desk.passes(1);
    assert_eq!(desk.started(), [URL], "something is in the way by now");
}

/// Break: tell whoever's line is the oldest.
#[test]
fn a_refused_merge_is_told_to_the_sender_of_the_line_it_was_started_on() {
    let mut desk = Desk::open();
    desk.add(Record::MergeLine(MergeLine {
        by: "local_peer".to_owned(),
        ..line("M-900002", URL, HEAD, true)
    }));
    desk.asks("M-900003", URL, HEAD);
    desk.shows(not_done(), not_done());
    for _ in 0..2 {
        desk.passes(1);
    }
    assert_eq!(desk.started(), [URL, URL]);
    let told = |member: &str| {
        desk.room
            .read(|mailroom| mailroom.inbox(member).unread().count())
    };
    assert_eq!((told(AUTHOR), told("local_peer")), (1, 0));
}

/// Breaks: let an event of the request, or a new start of the daemon, bring the second start at once; or wait on after
/// the minute.
#[test]
fn a_refused_merge_starts_once_more_only_after_its_minute() {
    let mut desk = Desk::open();
    desk.shows(not_done(), not_done());
    desk.passes(0);
    desk.hears_of(Some(9), None);
    desk.passes(0);
    assert_eq!(desk.started(), [URL], "an event");
    desk.starts_anew();
    desk.passes(0);
    assert_eq!(desk.started(), [URL], "a new daemon");
    desk.passes(1);
    assert_eq!(desk.started(), [URL, URL]);
}

/// Breaks: turn it off at the first read that fails; or never.
#[test]
fn a_state_that_does_not_read_is_read_three_times_before_it_goes_off() {
    let mut desk = Desk::open();
    desk.shows(not_done(), not_done());
    desk.github().failing.insert(Batch::PrStates);
    for _ in 0..2 {
        desk.passes(1);
        assert_eq!((desk.is_on(), desk.open_merges()), (true, 1));
    }
    desk.passes(1);
    assert_eq!((desk.is_on(), desk.open_merges()), (false, 0));
    assert_eq!(desk.started(), [URL]);
}

/// Breaks: tell a cause again at the same head, at a later one or once its checks ran; keep a second one to itself, or one
/// that is back; or forget what was told as the daemon starts anew.
#[test]
fn each_cause_is_told_once_while_it_stands() {
    let told = |head: &str, why: &str| vec![format!("- {SECOND} at {head}: {why}")];
    let nothing = Vec::<String>::new();
    let mut desk = Desk::beside("M-900002");
    desk.says(SECOND, left("its checks failed"));
    assert_eq!(desk.peer_hears(0), told(HEAD, "its checks failed"));
    assert_eq!(desk.peer_hears(1), nothing);
    desk.starts_anew();
    assert_eq!(desk.peer_hears(1), nothing);

    desk.says(SECOND, left("dry-architect holds it"));
    assert_eq!(desk.peer_hears(1), told(HEAD, "dry-architect holds it"));

    desk.peer_asks("M-900003", LATER);
    desk.says(SECOND, Ok(Standing::Runs));
    assert_eq!(desk.peer_hears(1), nothing);
    desk.says(SECOND, left("dry-architect holds it"));
    assert_eq!(desk.peer_hears(1), nothing);
    desk.says(SECOND, left("its checks failed"));
    assert_eq!(desk.peer_hears(1), told(LATER, "its checks failed"));
    assert_eq!(desk.started(), Vec::<String>::new());
}

/// Break: keep a judgement whose word did not go out, and the sender of the line hears hours later what keeps it.
#[test]
fn a_cause_that_did_not_go_out_is_told_by_the_next_pass() {
    let mut desk = Desk::beside("M-900002");
    desk.says(SECOND, left("its checks failed"));
    let mut lost = desk.told.clone();
    let tells = desk.duty.pass(&mut lost, desk.now).expect("a pass");
    assert_eq!(tells.len(), 1);
    let told = [format!("- {SECOND} at {HEAD}: its checks failed")];
    assert_eq!(desk.tells(1, "local_peer"), told);
    assert_eq!(desk.tells(1, "local_peer"), [""; 0]);
}

/// Breaks: judge a line while no word for a worker can go out, and its sender hears hours later what keeps it; or call it the
/// reader's own, who may lead the sender's task.
#[test]
fn a_line_is_judged_once_its_sender_can_hear() {
    let mut desk = Desk::beside("M-900002");
    desk.says(SECOND, left("its checks failed"));
    let state = tempfile::tempdir().expect("a folder");
    let sending = &desk.duty.sending;
    let duties = Duties {
        store: Arc::clone(desk.tasks.shared().reading()),
        sends: WatcherSends {
            room: Arc::clone(&desk.room),
            staff: Arc::new(Exchanging {
                staff: Arc::clone(&desk.duty.staff),
                members: vec!["local_peer"],
            }),
            clock: Arc::clone(&sending.clock),
            settings: sending.settings.clone(),
        },
        records: Records {
            folder: state.path().to_owned(),
        },
        clock: Arc::clone(&sending.clock),
    };
    assert_eq!(duties.turn(&mut desk.duty), Passed::Unheard);
    assert_eq!(desk.judged(), 0);
    let file = desk.tasks.root().join("staff/events.jsonl");
    let end = LogEnd { file, end: 0 };
    desk.room.run(Runners::default(), Some(end));
    let Passed::Told(ids) = duties.turn(&mut desk.duty) else {
        panic!("the turn did not run")
    };
    let texts: Vec<String> = ids
        .into_iter()
        .map(|id| desk.room.logged(id).text)
        .collect();
    let said = "dry-peer's merge line does not merge by itself";
    assert!(texts.iter().any(|text| text.starts_with(said)), "{texts:?}");
}

/// Break: keep what was told past a start.
#[test]
fn a_cause_that_is_back_after_a_start_is_told_again() {
    let mut desk = Desk::beside("M-900002");
    let told = [format!("- {SECOND} at {HEAD}: its checks failed")];
    desk.says(SECOND, left("its checks failed"));
    assert_eq!(desk.peer_hears(0), told);

    let line = Desk::peers("M-900002", HEAD);
    desk.says(SECOND, Ok(Standing::Merges(Box::new(complete(line)))));
    desk.shows(not_done(), not_done());
    assert_eq!(desk.peer_hears(1), Vec::<String>::new());
    assert_eq!(desk.started(), [SECOND]);

    desk.says(SECOND, left("its checks failed"));
    assert_eq!(desk.peer_hears(1), told);
    assert_eq!(desk.peer_hears(1), Vec::<String>::new());
}

/// Break: tell the author here too, who hears of each cause by the judgement of the open requests.
#[test]
fn the_author_of_a_linked_request_hears_nothing_of_it_from_here() {
    for standing in [left("its checks failed"), Ok(Standing::ByHand)] {
        let mut desk = Desk::open();
        desk.says(URL, standing);
        assert_eq!(desk.passes(0), Vec::<String>::new());
        assert_eq!(desk.judge.rules().asked, [URL]);
    }
}

impl Desk {
    /// A line of a peer, `id`, on [`SECOND`], whose author has none.
    fn beside(id: &str) -> Desk {
        let desk = Desk::open();
        desk.says(URL, Ok(Standing::Waits));
        desk.peer_asks(id, HEAD);
        desk
    }

    fn peers(id: &str, head: &str) -> MergeLine {
        MergeLine {
            by: "local_peer".to_owned(),
            ..line(id, SECOND, head, true)
        }
    }

    fn peer_asks(&self, id: &str, head: &str) {
        self.add(Record::MergeLine(Desk::peers(id, head)));
    }

    /// What the peer hears after `minutes` and an event of the request.
    fn peer_hears(&mut self, minutes: u64) -> Vec<String> {
        self.hears_of(Some(pull(SECOND).number), None);
        self.tells(minutes, "local_peer")
    }
}

/// Breaks: tell of what only takes time; or judge a line without the word.
#[test]
fn what_nobody_has_to_clear_is_told_to_nobody() {
    for standing in [
        Standing::Waits,
        Standing::Runs,
        Standing::Untold,
        Standing::Unread,
    ] {
        let mut desk = Desk::open();
        desk.says(URL, Ok(standing));
        assert_eq!(desk.passes(0), Vec::<String>::new());
        assert_eq!(desk.notices(), []);
    }
    let mut desk = Desk::open();
    desk.add(Record::MergeLine(line("M-900002", URL, HEAD, false)));
    desk.passes(0);
    assert_eq!((desk.judged(), desk.started()), (0, vec![]));
}

/// Breaks: leave the build of what the lints alone keep in its usual turn; or ask for that of a line that waits for more.
#[test]
fn a_line_that_the_lints_alone_keep_has_its_head_built_first() {
    let mut desk = Desk::open();
    let asks = desk.tasks.suite().root().join("index-asks.json");
    desk.says(URL, Ok(Standing::Untold));
    desk.passes(0);
    assert!(!asks.exists());
    desk.says(URL, Ok(Standing::Unread));
    desk.passes(9);
    assert!(!asks.exists(), "it is not judged again yet");
    desk.passes(1);
    let asked = fs::read_to_string(asks).expect("the asks");
    assert!(asked.contains(URL) && asked.contains(HEAD), "{asked}");
}

/// Breaks: pass over a line where no author has one, and its sender waits for a merge nobody makes; or take it where the
/// author has one of its own.
#[test]
fn a_line_that_is_not_its_authors_is_told_where_the_author_has_none() {
    let mut desk = Desk::open();
    desk.says(URL, Ok(Standing::Waits));
    let others = |id: &str, url: &str| MergeLine {
        by: "local_peer".to_owned(),
        ..line(id, url, HEAD, true)
    };
    let lines = [
        ("M-900002", URL),
        ("M-900003", SECOND),
        ("M-900004", UNLINKED),
    ];
    for (id, url) in lines {
        desk.add(Record::MergeLine(others(id, url)));
    }
    desk.says(SECOND, left("its author has no merge line open on it"));
    desk.says(UNLINKED, left("no task links it"));
    let told = [
        format!("- {SECOND} at {HEAD}: its author has no merge line open on it"),
        format!("- {UNLINKED} at {HEAD}: no task links it"),
    ];
    assert_eq!(desk.tells(0, "local_peer"), told);
    assert_eq!(desk.judge.rules().asked, [URL, SECOND, UNLINKED]);
    assert_eq!(desk.started(), Vec::<String>::new());
}

/// Breaks: tell the author alone; tell either of what the author compares; or tell them again at each look.
#[test]
fn the_reviewer_that_has_to_compare_again_hears_it_too() {
    let mut desk = Desk::open();
    let (its, theirs) = ("its author compares", "a reviewer compares");
    desk.says(
        URL,
        Ok(Standing::Left {
            why: vec![its.to_owned(), theirs.to_owned()],
            base: false,
            bond: true,
            readers: BTreeMap::from([(theirs.to_owned(), "local_peer".to_owned())]),
        }),
    );
    let tells = desk.duty.pass(&mut desk.told, desk.now).expect("a pass");
    let [author, reviewer] = &tells[..] else {
        panic!("{tells:?}");
    };
    assert_eq!(author.address, "local_developer");
    assert!(!author.text.contains(its) && author.text.contains(theirs));
    assert_eq!(reviewer.address, "local_peer");
    let acts = [AskedAct::Verdict(
        URL.parse::<PullRequestRef>().unwrap().into(),
    )];
    assert_eq!(reviewer.acts, acts, "it is for a reader of the request");
    assert!(!reviewer.text.contains(its), "{}", reviewer.text);
    assert!(
        reviewer
            .text
            .ends_with(&format!("- {URL} at {HEAD}: {theirs}"))
    );
    desk.now += Duration::from_secs(60 * 10);
    let tells = desk.duty.pass(&mut desk.told, desk.now).expect("a pass");
    assert!(tells.is_empty(), "{tells:?}");
}

/// Break: tell the sender whoever it is, and what keeps the daemon's own line reaches nobody.
#[test]
fn what_keeps_the_daemons_own_line_is_told_to_a_team_lead() {
    let mut desk = Desk::open();
    desk.says(URL, Ok(Standing::Waits));
    let own = MergeLine {
        by: WATCHER.to_owned(),
        ..line("M-900002", UNLINKED, HEAD, true)
    };
    desk.add(Record::MergeLine(own));
    desk.says(UNLINKED, left("its checks failed"));

    assert_eq!(
        desk.tells(0, TEAM_LEAD),
        [format!("- {UNLINKED} at {HEAD}: its checks failed")]
    );
}

/// Breaks: judge each line at each pass; or let no event, no time and no change of the branch bring the next judgement.
#[test]
fn a_line_is_judged_again_when_something_moved() {
    let judged = |standing: Standing, moves: fn(&Desk), minutes: u64| {
        let mut desk = Desk::open();
        desk.says(URL, Ok(standing));
        desk.passes(0);
        moves(&desk);
        desk.passes(minutes);
        desk.judged() - 1
    };
    let cleared = |base: bool| Standing::Left {
        why: vec!["its checks failed".to_owned()],
        base,
        bond: false,
        readers: BTreeMap::new(),
    };
    let uncompared = || Standing::Left {
        why: vec!["its author has yet to compare what it shares".to_owned()],
        base: false,
        bond: true,
        readers: BTreeMap::new(),
    };
    let nothing: fn(&Desk) = |_| ();
    let of_base: fn(&Desk) = |desk| desk.hears_of(None, Some(LATER));
    assert_eq!(judged(cleared(false), nothing, 300), 0, "nothing moved");
    assert_eq!(
        judged(cleared(false), |desk| desk.hears_of(Some(9), None), 0),
        1
    );
    assert_eq!(
        judged(cleared(false), |desk| desk.hears_of(None, Some(HEAD)), 0),
        1
    );
    assert_eq!(
        judged(cleared(false), |desk| desk.hears_of(Some(8), None), 0),
        0
    );
    assert_eq!(
        judged(cleared(false), of_base, 0),
        0,
        "a commit of nobody's"
    );
    assert_eq!(judged(cleared(true), of_base, 0), 1, "the branch's");
    let of_another: fn(&Desk) = |desk| desk.hears_of(Some(8), Some(LATER));
    assert_eq!(
        judged(cleared(true), of_another, 0),
        0,
        "another request's checks"
    );
    let pushed: fn(&Desk) = |desk| desk.hears(Kind::Push, None, Some(LATER), false);
    assert_eq!(judged(cleared(true), pushed, 0), 0, "no check ended");
    let going: fn(&Desk) = |desk| desk.hears(Kind::CheckRun, Some(9), Some(HEAD), true);
    assert_eq!(judged(Standing::Runs, going, 0), 0, "its checks go on");
    let verdict: fn(&Desk) = |desk| {
        let verdict = verdict_of("team-lead", Decision::Approve);
        let lead = session("local_team-lead");
        desk.tasks
            .append("T-0001", &lead, verdict.into(), None)
            .expect("a verdict");
    };
    assert_eq!(judged(cleared(false), verdict, 0), 1);
    let pass: fn(&Desk) = |desk| {
        let lints = ["free-function".to_owned()].into();
        let passed = LintsPassed {
            url: pull(URL).into(),
            sha: None,
            files: UnreadFiles([("a.rs".to_owned(), lints)].into()),
            because: "no such crate".to_owned(),
        };
        let lead = session("local_team-lead");
        desk.tasks
            .append("T-0001", &lead, passed.into(), None)
            .expect("a pass");
    };
    assert_eq!(judged(Standing::Untold, pass, 0), 1, "the lints let it go");
    assert_eq!(judged(Standing::Waits, nothing, 300), 0);
    assert_eq!(
        judged(Standing::Waits, nothing, 360),
        1,
        "an event may be lost"
    );
    assert_eq!(judged(uncompared(), nothing, 9), 0);
    assert_eq!(judged(uncompared(), nothing, 10), 1, "no event tells it");
    assert_eq!(judged(Standing::Unread, nothing, 9), 0);
    assert_eq!(
        judged(Standing::Unread, nothing, 10),
        1,
        "their word may be lost"
    );
    assert_eq!(judged(Standing::Untold, nothing, 9), 0);
    assert_eq!(
        judged(Standing::Untold, nothing, 10),
        1,
        "no event tells it"
    );
    assert_eq!(
        judged(Standing::ByHand, |desk| desk.hears_of(Some(9), None), 300),
        0
    );
    assert_eq!(
        judged(Standing::ByHand, nothing, 360),
        1,
        "the settings may name it by now"
    );
}

/// Its line rang nobody. Breaks: leave it untold, or tell it at each judgement.
#[test]
fn a_line_whose_repository_merges_none_by_itself_is_told_once() {
    let mut desk = Desk::beside("M-900002");
    desk.says(SECOND, Ok(Standing::ByHand));
    let why = format!(
        "its repository is not in `[gate.merge.self]` (a {} merges it)",
        called("manager")
    );
    let told = [format!("- {SECOND} at {HEAD}: {why}")];
    assert_eq!(desk.peer_hears(0), told);
    assert_eq!(desk.peer_hears(360), Vec::<String>::new());
    assert_eq!(desk.started(), Vec::<String>::new());
}

/// Breaks: leave it on, where each line would ring nobody and wait for nobody; or tell the managers while it is off.
#[test]
fn a_daemon_that_cannot_merge_turns_it_off_and_tells_the_managers() {
    let desk = Desk::open();
    let mut unmerged = Unmerged {
        sending: desk.duty.sending.clone(),
        why: "acts.toml does not read".to_owned(),
        news: desk.news.clone(),
    };
    for _ in 0..2 {
        unmerged.pass(&mut (), desk.now).expect("a pass");
    }
    assert!(!desk.is_on());
    let notices = desk.notices();
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].prompts() && notices[0].text.contains("acts.toml does not read"),
        "{notices:?}"
    );
    desk.switches(true);
    unmerged.pass(&mut (), desk.now).expect("a pass");
    assert!(!desk.is_on(), "again");
}

/// Breaks: tell a read that failed at once; ask for ever; or print a credential that stands in the answer.
#[test]
fn a_line_that_cannot_be_judged_is_tried_three_times_and_then_told() {
    let mut desk = Desk::open();
    desk.says(URL, Err(Refusal::new("the password is wrong")));
    assert_eq!(desk.passes(0), Vec::<String>::new());
    assert_eq!(desk.passes(4), Vec::<String>::new());
    assert_eq!(desk.judged(), 1);
    assert_eq!(desk.passes(1), Vec::<String>::new());
    desk.says(SECOND, left("its checks failed"));
    desk.peer_asks("M-900002", LATER);
    let tells = {
        desk.now += Duration::from_secs(300);
        desk.duty.pass(&mut desk.told, desk.now).expect("a pass")
    };
    assert_eq!(desk.judged(), 4);
    let [author, peer] = &tells[..] else {
        panic!("{tells:?}");
    };
    assert!(author.text.contains(&format!("- {URL} at {HEAD}: ")));
    assert!(!author.text.contains("password"), "{}", author.text);
    let text = &peer.text;
    assert!(
        text.contains(&format!("- {SECOND} at {LATER}: its checks failed")),
        "{text}"
    );
    desk.passes(300);
    assert_eq!(desk.judged(), 4);
}

/// Breaks: read each line of a turn by itself; look a second time by what was read ahead, or go on by it after a merge; or
/// judge a line again though nothing tells of it.
#[test]
fn the_lines_of_a_turn_are_read_ahead_until_one_merges() {
    let second = format!("M-{}", 900_000 + 2);
    let mut desk = Desk::open();
    desk.asks(&second, SECOND, LATER);
    desk.says(URL, Ok(Standing::Waits));
    desk.passes(0);
    let read = |desk: &Desk| {
        let rules = desk.judge.rules();
        let judged = rules.asked.iter().cloned().zip(rules.ahead.iter().copied());
        judged.collect::<Vec<(String, usize)>>()
    };
    let first =
        [(URL, 2), (SECOND, 2), (SECOND, 0)].map(|(url, ahead)| (url.to_owned(), ahead));
    assert_eq!(read(&desk), first);
    desk.passes(1);
    assert_eq!(read(&desk), first, "nothing tells of the one that is left");

    let mut desk = Desk::open();
    desk.asks(&second, SECOND, LATER);
    desk.says(SECOND, Ok(Standing::Waits));
    desk.passes(0);
    let after =
        [(URL, 2), (URL, 0), (SECOND, 0)].map(|(url, ahead)| (url.to_owned(), ahead));
    assert_eq!(read(&desk), after, "the merge changed what was read");
}
