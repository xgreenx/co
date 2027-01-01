//! The merges that wait for the owner's word alone: when one goes onto the owner's list, when it comes off, and when
//! GitHub is asked about it.

use co_fixtures::github::APP_LOGIN;
use std::{
    fs,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    Decision,
    MANAGER,
    MergesWithoutOwner,
    PrDecided,
    PrHandedUp,
    PrState,
    PullRequestRef,
    Refusal,
    StaffLimits,
    details::{
        Choice,
        Details,
        His,
    },
};
use co_fixtures::{
    clock::StoppedAt,
    github::{
        FakeGitHub,
        nothing_before,
    },
    settings::settings,
    tasks::{
        HEAD,
        TaskFolder,
        URL,
        commit_id,
        session,
        step,
        verdict_of,
    },
};
use co_github::{
    Act,
    Head,
    Login,
    MergeMethod,
    Seen,
    Size,
};
use co_messages::{
    doubles::{
        NoSecret,
        OpenPrs,
        Unasked,
    },
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::{
            Awaited,
            AwaitedDone,
            ByItself,
            Ending,
            MergeLine,
            PrHold,
            PrUnhold,
            PressSeen,
            Pressed,
            Record,
            Sent,
            Wake,
            What,
        },
        room::{
            Part,
            Room,
        },
    },
    msg::merge::{
        Decided,
        Judgement,
        Offer,
        Whose,
    },
    send::Sending,
};
use co_store::task::Step;
use co_watch::{
    duty::Duty as _,
    event::GitHubEvent,
    hook::Kind,
    offers::{
        Judges,
        OfferNews,
        Offers,
    },
    openchanges::Here,
    prs::Hears as _,
    turns::TurnServed,
};
use jiff::Timestamp;

use crate::{
    moves::room,
    selfmerge::Unknown,
};

const NOW: &str = "2026-12-20T10:00:00Z";
const LATER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const AUTHOR: &str = "local_developer";
const TASK: &str = "T-0001";

/// Says of each line what the test set, and counts how often it was asked.
#[derive(Clone)]
struct Told(Arc<Mutex<(Result<Whose, Refusal>, u32)>>);

impl Judges for Told {
    fn whose(&self, line: &MergeLine) -> Result<Whose, Refusal> {
        assert_eq!(line.by, AUTHOR, "another member's line asks for nothing");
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

/// A decision that carries the merge and `links` the request or not.
fn decided(links: bool) -> Whose {
    Whose::Decided(Box::new(Decided {
        decision: "P-0007".parse().expect("a decision"),
        settles: "it may merge".to_owned(),
        links,
    }))
}

/// A merge that a manager judges.
fn judged(lacks_approval: bool) -> Whose {
    Whose::Manager(Box::new(Judgement {
        what: "Parcels arrive on Sundays too.".to_owned(),
        why: "src/pay.rs: a manager judges it".to_owned(),
        lacks_approval,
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
            sha: commit_id(HEAD),
            title: "Keys that turn".to_owned(),
            ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
            size: Size {
                files: 1,
                added: 1,
                removed: 1,
            },
            state: PrState::Open,
            draft: false,
            fork: false,
            author: Login::from(APP_LOGIN),
            member: false,
            base: "main".to_owned(),
            branch: "feature".to_owned(),
            deleted_base: None,
            asked: Vec::new(),
        };
        github.head_states.insert(URL.to_owned(), head);
        let room = room(&tasks.suite().root().join("messages"));
        let now: Timestamp = NOW.parse().expect("a moment");
        let staff = Arc::new(KeptStaff::of(Arc::clone(tasks.shared().reading())));
        let sending = Sending {
            room: Arc::clone(&room),
            staff: staff.clone(),
            secrets: Arc::new(NoSecret),
            settlements: Arc::new(OpenPrs),
            hearing: Arc::new(Unasked),
            clock: Arc::new(StoppedAt(now)),
            settings: settings(StaffLimits::default()),
        };
        let judge = Told(Arc::new(Mutex::new((Ok(whose), 0))));
        let turns = Arc::new(TurnServed {
            state: tasks.suite().root().to_owned(),
            reviewed: Arc::new(Unknown),
            here: Here { places: Vec::new() },
            writes: Mutex::default(),
        });
        let news = OfferNews::of(Arc::clone(&room));
        let desk = Desk {
            tasks,
            duty: Offers::of(
                staff,
                sending,
                Arc::new(github),
                judge.clone(),
                (news.clone(), turns),
            ),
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
        self.adds_line(AUTHOR, id, sha, None);
    }

    /// The manager's answer to the line `id`.
    fn answers(&self, id: &str) {
        self.sends("M-900009", [MANAGER, AUTHOR], Some(id));
    }

    /// The message `id` of the first to the second, an answer to `reply`.
    fn sends(&self, id: &str, [by, to]: [&str; 2], reply: Option<&str>) {
        self.add(Record::Sent(Sent {
            id: id.parse().expect("a message"),
            at: self.now.into(),
            sender: by.to_owned(),
            name: by.to_owned(),
            to: vec![to.to_owned()],
            address: to.to_owned(),
            text: "It waits.".to_owned(),
            answer: reply.is_some(),
            reply: reply.map(|id| id.parse().expect("a message")),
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

    fn adds_line(&self, by: &str, id: &str, sha: &str, by_itself: Option<ByItself>) {
        self.add(Record::MergeLine(MergeLine {
            id: id.parse().expect("a message"),
            by: by.to_owned(),
            pr: URL.parse().expect("a pull request"),
            sha: sha.to_owned(),
            tested_on: None,
            unnamed: None,
            by_itself,
            what: None,
        }));
    }

    /// The author names a decision for request 9.
    fn names(&self) {
        let named = PrDecided {
            url: URL
                .parse::<PullRequestRef>()
                .expect("a pull request")
                .into(),
            decision: "P-0007".parse().expect("a decision"),
        };
        self.tasks
            .append(TASK, &session(AUTHOR), named.into(), None)
            .expect("the decision");
    }

    /// The manager has the owner decide on request 9 for the reason `why`; without one no longer.
    fn hands_up(&self, why: Option<&str>) {
        let handed = PrHandedUp {
            url: URL
                .parse::<PullRequestRef>()
                .expect("a pull request")
                .into(),
            why: why.map(str::to_owned),
        };
        self.tasks
            .append(TASK, &session("local_manager"), handed.into(), None)
            .expect("the hand-over");
    }

    /// What the manager was told of a decided merge.
    fn notices(&self) -> Vec<String> {
        let unread = |mailroom: &Mailroom| {
            let unread = mailroom.inbox("local_manager").unread();
            unread.map(|sent| sent.text.clone()).collect()
        };
        self.room.read(unread)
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
        let listed = self
            .room
            .read(|mailroom| mailroom.awaited_items().cloned().collect());
        (asked, listed)
    }

    /// GitHub's event of request 9.
    fn hears(&self) {
        self.hears_of(Some(9), None);
    }

    fn hears_of(&self, number: Option<u64>, head: Option<&str>) {
        self.news.hear(&GitHubEvent {
            delivery: None,
            kind: Kind::PullRequest,
            repo: URL.parse::<PullRequestRef>().expect("a pull request").repo,
            number,
            head: head.map(|head| head.parse().expect("a commit")),
            outside: None,
            going: false,
            change: None,
            branch: None,
            workflow: None,
            base: None,
            draft: None,
        });
    }

    /// The owner presses the button of `item`, and nothing tells yet what became of it.
    fn presses(&self, item: &Awaited) {
        let at = self.now.into();
        self.add(Record::Pressed(Pressed {
            n: item.n,
            at,
            browser: "the laptop".to_owned(),
            button: item.button.clone(),
            step: 0,
            head: None,
            before: nothing_before(at),
        }));
    }

    /// GitHub refuses what the press of the item `n` asked for.
    fn fails(&self, n: u32) {
        self.add(Record::PressSeen(PressSeen {
            n,
            at: self.now.into(),
            seen: Seen::NotDone {
                why: "GitHub refused it.".to_owned(),
            },
        }));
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
    assert_eq!(
        item.link.as_ref().map(ToString::to_string).as_deref(),
        Some(URL)
    );
    assert!(
        matches!(&item.button, Some(Act::Merge { head, .. }) if head.as_str() == HEAD)
    );
    let his = item
        .details
        .as_ref()
        .and_then(|details| details.his.as_ref());
    assert!(matches!(his, Some(His::Act(_))));

    let told = desk.room.read(|mailroom| {
        let sent = mailroom.inbox("local_manager").unread().next().cloned();
        sent.expect("a line for the manager")
    });
    assert_eq!(told.address, MANAGER);
    assert_eq!(told.wake, Some(Wake::Ride));
    assert!(
        told.text.contains(&format!("co wait done {}", item.n)),
        "{}",
        told.text
    );
}

/// Breaks: leave the author without a word; say it again at the next event; tell the managers; or say it of a request
/// that a member put on the list.
#[test]
fn the_author_of_a_line_that_does_not_say_what_gets_better_hears_so_once() {
    let told = |desk: &Desk, member: &str| -> Vec<Sent> {
        let unread =
            |mailroom: &Mailroom| mailroom.inbox(member).unread().cloned().collect();
        desk.room.read(unread)
    };
    let mut desk = Desk::open(Whose::Unsaid);
    desk.sends("M-900001", [AUTHOR, "local_lead"], None);
    for _ in 0..2 {
        assert_eq!(desk.passes(1).1, []);
        desk.hears();
    }
    let heard = told(&desk, AUTHOR);
    let [notice] = &heard[..] else {
        panic!("one notice: {heard:?}")
    };
    let again =
        format!("co msg send local_lead --merge {URL} --sha {HEAD} --body-file -");
    assert!(notice.text.contains(&again), "{}", notice.text);
    assert!(What::said(&notice.text).is_some(), "{}", notice.text);
    assert_eq!(told(&desk, "local_manager"), []);

    let mut by_hand = Desk::open(owners(HEAD)).passes(0).1.remove(0);
    by_hand.button = None;
    let mut listed = Desk::open(Whose::Unsaid);
    listed.sends("M-900001", [AUTHOR, "local_lead"], None);
    listed.add(by_hand);
    assert_eq!(listed.passes(1).0, 1);
    assert_eq!(told(&listed, AUTHOR), []);
}

/// The author of a line whose merge has faulty files reads them once, though main moves between the looks, and the
/// owner's list gets nothing. Breaks: tell the author nothing, and the line waits unseen; or tell a repeat by the whole
/// text, and each commit of main tells it again.
#[test]
fn the_author_of_a_line_whose_merge_is_faulty_reads_the_faults_once() {
    let fault = |main: &str| {
        format!(
            "`co settings check` finds at the merge with main {main}:\n- a stale command"
        )
    };
    let mut desk = Desk::open(Whose::Faulty(fault("0123abc")));
    desk.sends("M-900001", [AUTHOR, "local_lead"], None);
    for main in ["0123abc", "4567def"] {
        desk.says(Ok(Whose::Faulty(fault(main))));
        assert_eq!(desk.passes(1).1, []);
        desk.hears();
    }
    let fault = fault("0123abc");
    let heard: Vec<Sent> = desk
        .room
        .read(|mailroom: &Mailroom| mailroom.inbox(AUTHOR).unread().cloned().collect());
    let [notice] = &heard[..] else {
        panic!("one notice: {heard:?}")
    };
    assert!(notice.text.contains(&fault), "{}", notice.text);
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
        (desk.news.clone(), Arc::clone(&desk.duty.turns)),
    );
    assert_eq!(desk.passes(1), (0, vec![]));

    desk.head().sha = commit_id(LATER);
    desk.says(Ok(owners(LATER)));
    desk.lines("M-900002", LATER);
    let (_, listed) = desk.passes(1);
    assert_eq!(listed.len(), 1);
    assert_ne!(listed[0].n, n);
}

/// Breaks: follow the last line whoever sent it, or the first, and the merge whose author asked before their lead is never offered.
#[test]
fn a_later_line_of_another_member_does_not_hide_the_authors() {
    let mut desk = Desk::open(owners(HEAD));
    desk.adds_line("local_lead", "M-900002", HEAD, None);
    assert_eq!(desk.passes(0).1.len(), 1);

    let mut first = Desk::open(owners(HEAD));
    first.adds_line("local_lead", "M-900002", HEAD, None);
    first.lines("M-900003", HEAD);
    assert_eq!(first.passes(0).1.len(), 1);
}

/// Breaks: leave the older item, and the owner presses a merge that is refused; follow only the requests with an open
/// line; hear only of repositories with one; take off an item whose press still
/// runs; or leave it there once that press failed.
#[test]
fn a_new_commit_takes_the_older_merge_off_the_list() {
    let mut desk = Desk::open(owners(HEAD));
    assert_eq!(desk.passes(0).1.len(), 1);
    desk.head().sha = commit_id(LATER);
    desk.hears();
    assert_eq!(desk.passes(1), (0, vec![]));

    let mut answered = Desk::open(owners(HEAD));
    answered.passes(0);
    answered.answers("M-900001");
    assert_eq!(answered.passes(1).1.len(), 1);
    answered.head().sha = commit_id(LATER);
    answered.hears();
    assert_eq!(answered.passes(1), (0, vec![]));

    let mut pressed = Desk::open(owners(HEAD));
    let item = pressed.passes(0).1.remove(0);
    pressed.presses(&item);
    pressed.head().sha = commit_id(LATER);
    pressed.hears();
    assert_eq!(pressed.passes(1).1.len(), 1);
    pressed.fails(item.n);
    assert_eq!(pressed.passes(1).1, []);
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
        finder: None,
    };
    desk.add(Record::PrHeld(hold));
    assert_eq!(desk.passes(0).1, []);
    desk.add(Record::PrUnheld(PrUnhold {
        pr: pr.clone(),
        holder: "local_lead".to_owned(),
        by: "local_lead".to_owned(),
        at: desk.now.into(),
        finder: None,
        yes: None,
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

/// Breaks, each in turn: leave the older one there, and the newer merge is never offered; take one off whose press
/// runs, or miss that it failed; one for the same commit, or one that does something else; or tell the managers of no number.
#[test]
fn a_new_merge_takes_the_place_of_a_members_button_for_an_older_commit() {
    let of = |act: Option<Act>| Awaited {
        n: 7,
        by: "local_lead".to_owned(),
        at: NOW.parse::<Timestamp>().expect("a moment").into(),
        what: "Merge it".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        link: Some(URL.parse().expect("a pull request")),
        run: None,
        details: None,
        button: act,
    };
    let Whose::Owner(older) = owners(LATER) else {
        panic!("the owner's");
    };
    let pr: PullRequestRef = URL.parse().expect("a pull request");
    let approve = |head: &str| Act::Approve {
        pr: pr.clone(),
        head: head.parse().expect("a commit"),
    };
    let rerun = Act::ApproveRun {
        run: "https://github.com/o/r/actions/runs/5"
            .parse()
            .expect("a run"),
        attempt: 1,
        environment: "production".to_owned(),
        head: LATER.parse().expect("a commit"),
    };

    for past in [older.act.clone(), approve(LATER)] {
        let mut desk = Desk::open(owners(HEAD));
        desk.add(Record::from(of(Some(past))));
        let listed = desk.passes(0).1;
        assert_eq!(listed.iter().map(|item| item.n).collect::<Vec<_>>(), [8]);
        let told = desk.room.read(|mailroom| {
            let sent = mailroom.inbox("local_manager").unread().next().cloned();
            sent.expect("a line for the manager")
        });
        assert!(told.text.contains("in place of item 7"), "{}", told.text);
    }
    for stays in [None, Some(approve(HEAD)), Some(rerun)] {
        let mut desk = Desk::open(owners(HEAD));
        let own = of(stays);
        desk.add(Record::from(own.clone()));
        assert_eq!(desk.passes(0).1, [own]);
    }
    let mut pressed = Desk::open(owners(HEAD));
    let own = of(Some(older.act));
    pressed.add(Record::from(own.clone()));
    pressed.presses(&own);
    assert_eq!(pressed.passes(0).1, [own]);
    pressed.fails(7);
    let listed = pressed.passes(1).1;
    assert_eq!(listed.iter().map(|item| item.n).collect::<Vec<_>>(), [8]);
}

/// Breaks: leave the build of what the lints alone keep in its usual turn; ask for that of a line that waits for more; or
/// look at it again only after hours, though no event tells of the build.
#[test]
fn a_line_that_the_lints_alone_keep_has_its_head_built_first() {
    let mut desk = Desk::open(Whose::NotYet);
    let asks = desk.tasks.suite().root().join("index-asks.json");
    desk.passes(0);
    assert!(!asks.exists());
    desk.says(Ok(Whose::Unread));
    desk.hears();
    desk.passes(1);
    let asked = fs::read_to_string(asks).expect("the asks");
    assert!(asked.contains(URL) && asked.contains(HEAD), "{asked}");
    assert_eq!(desk.passes(9).0, 0);
    assert_eq!(desk.passes(1).0, 1);
}

/// GitHub is asked again for what can have changed the answer. Breaks: ask at each pass; hear no event, or none that
/// names only a commit; leave the verdicts out, or the holds on what it joins; ask every ten
/// minutes what an event tells; or ask again at
/// once after a read that was refused.
#[test]
fn github_is_asked_again_only_after_a_change_or_a_while() {
    let mut desk = Desk::open(Whose::NotYet);
    assert_eq!(desk.passes(0).0, 1);
    assert_eq!(desk.passes(1).0, 0);
    desk.hears();
    assert_eq!(desk.passes(1).0, 1);
    desk.hears_of(None, Some(LATER));
    assert_eq!(desk.passes(1).0, 0);
    desk.hears_of(None, Some(HEAD));
    assert_eq!(desk.passes(1).0, 1);
    assert_eq!(desk.passes(5 * 60).0, 0);
    desk.says(Ok(Whose::Untold));
    assert_eq!(desk.passes(60).0, 1);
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
    let approve = verdict_of("developer", Decision::Approve);
    desk.tasks
        .append(TASK, &session("local_peer"), approve.into(), None)
        .expect("a verdict");
    assert_eq!(desk.passes(1).0, 1);
    desk.lines("M-900002", HEAD);
    assert_eq!(desk.passes(1).0, 1);

    let joined = PullRequestRef {
        number: 8,
        ..URL.parse().expect("a pull request")
    };
    desk.add(Record::PrHeld(PrHold {
        pr: joined.clone(),
        by: "local_lead".to_owned(),
        at: desk.now.into(),
        reason: "The index is missing.".to_owned(),
        finder: None,
    }));
    assert_eq!(desk.passes(1).0, 1);
    desk.add(Record::PrUnheld(PrUnhold {
        pr: joined,
        holder: "local_lead".to_owned(),
        by: "local_lead".to_owned(),
        at: desk.now.into(),
        finder: None,
        yes: None,
    }));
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
    desk.adds_line(
        AUTHOR,
        "M-900002",
        HEAD,
        Some(ByItself { after: vec![first] }),
    );
    assert_eq!(desk.passes(0).0, 1);
    desk.hears_of(Some(7), None);
    assert_eq!(desk.passes(1).0, 0);
    desk.hears_of(Some(8), None);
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
    let mut desk = Desk::open(Whose::Untold);
    desk.passes(0);
    assert_eq!(desk.duty.every(desk.now), Duration::from_secs(10 * 60));
    let overdue = desk.now + Duration::from_secs(11 * 60);
    assert_eq!(desk.duty.every(overdue), Duration::from_secs(60));
    desk.says(Ok(Whose::Company));
    desk.passes(10);
    assert!(desk.duty.every(desk.now) > Duration::from_secs(60 * 60));

    let mut news = desk.duty.news().expect("the news").expect("a bell");
    let (rings, rung) = mpsc::channel();
    let hearing =
        thread::spawn(move || while news.wait().is_ok() && rings.send(()).is_ok() {});
    let rang = |what: &str| {
        let ring = rung.recv_timeout(Duration::from_secs(20));
        assert!(ring.is_ok(), "no ring: {what}");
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
        finder: None,
    }));
    rang("a hold");
    desk.room.moved(Part::Store);
    rang("a change of the tasks");
    drop(rung);
    desk.hears();
    hearing.join().expect("the bell's thread");
}

/// Break: end the pass with an error where the request's account has its limit used up, or never look at it again.
#[test]
fn a_request_of_a_paused_account_is_offered_once_its_limit_is_back() {
    let mut desk = Desk::open(owners(HEAD));
    let github = Arc::get_mut(&mut desk.duty.github).expect("no pass runs");
    github.paused.insert("ada".to_owned());
    assert_eq!(desk.passes(0), (0, Vec::new()));
    let github = Arc::get_mut(&mut desk.duty.github).expect("no pass runs");
    github.paused.clear();
    assert_eq!(desk.passes(10).1.len(), 1);
}

/// Breaks: tell the managers nothing, and the merge waits unseen; say it again at the next event; leave out that the first
/// call only prints; or say so of a decision that links the request.
#[test]
fn the_managers_hear_once_of_a_merge_that_the_owner_decided() {
    for links in [true, false] {
        let mut desk = Desk::open(decided(links));
        desk.sends("M-900001", [AUTHOR, "local_lead"], None);
        for _ in 0..2 {
            assert_eq!(desk.passes(1).1, []);
            desk.hears();
        }
        let notices = desk.notices();
        let [notice] = &notices[..] else {
            panic!("one notice: {notices:?}")
        };
        let command = "`co pr merge --re M-900001 --decision P-0007`";
        assert!(notice.contains(command), "{notice}");
        assert!(notice.contains("settles: it may merge"), "{notice}");
        assert_eq!(notice.contains("the first call merges nothing"), !links);
    }
}

/// Breaks: tell the managers nothing; say it again at the next event; leave out how they hand it to the owner; or name a
/// merge that GitHub refuses them.
#[test]
fn the_managers_hear_once_of_a_merge_that_they_judge() {
    for lacks_approval in [true, false] {
        let mut desk = Desk::open(judged(lacks_approval));
        desk.sends("M-900001", [AUTHOR, "local_lead"], None);
        for _ in 0..2 {
            assert_eq!(desk.passes(1).1, []);
            desk.hears();
        }
        let notices = desk.notices();
        let [notice] = &notices[..] else {
            panic!("one notice: {notices:?}")
        };
        assert!(
            notice.contains("Parcels arrive on Sundays too."),
            "{notice}"
        );
        assert!(notice.contains("`co pr hand-up"), "{notice}");
        let merges = notice.contains("`co pr merge --re M-900001`");
        assert_eq!(merges, !lacks_approval, "{notice}");
    }
}

/// Breaks: leave a merge on the owner's list that a manager judges now or that the company merges; or keep the list closed to
/// that head once the manager hands it up.
#[test]
fn a_merge_that_is_not_the_owners_leaves_their_list_until_it_is_handed_up() {
    for whose in [judged(false), Whose::Company] {
        let mut desk = Desk::open(owners(HEAD));
        desk.sends("M-900001", [AUTHOR, "local_lead"], None);
        assert_eq!(desk.passes(1).1.len(), 1);
        desk.says(Ok(whose));
        desk.hears();
        assert_eq!(desk.passes(1).1, []);
        desk.says(Ok(owners(HEAD)));
        desk.hands_up(Some("it decides how names work"));
        assert_eq!(desk.passes(1).1.len(), 1);
    }
}

/// Breaks: take a merge that the company merges off the owner's list while its press runs; or leave it there once that failed.
#[test]
fn a_merge_of_the_company_leaves_the_owners_list_once_its_press_ended() {
    let mut desk = Desk::open(owners(HEAD));
    desk.sends("M-900001", [AUTHOR, "local_lead"], None);
    let listed = desk.passes(1).1;
    desk.presses(&listed[0]);
    desk.says(Ok(Whose::Company));
    desk.hears();
    assert_eq!(desk.passes(1).1, listed);
    desk.fails(listed[0].n);
    assert_eq!(desk.passes(1).1, []);
}

/// Break: ask the open task alone whether the owner is asked, and a take-back in a closed one brings no read.
#[test]
fn a_take_back_in_a_closed_task_brings_a_read() {
    let mut desk = Desk::open(owners(HEAD));
    desk.hands_up(Some("it decides how names work"));
    let closes = step(Step::Done, "stopped: the review was sent");
    let manager = session("local_manager");
    desk.tasks
        .append(TASK, &manager, closes, None)
        .expect("the end");
    desk.tasks.staffed();
    assert_eq!(desk.passes(0).0, 1);
    assert_eq!(desk.passes(1).0, 0);
    desk.hands_up(None);
    assert_eq!(desk.passes(1).0, 1);
}

/// Breaks: leave the button that stood there before the decision was named, and the owner is asked for what they decided; take
/// it off while its press runs; or keep the list closed to that head once a reviewer says no.
#[test]
fn a_merge_that_a_decision_carries_leaves_the_owners_list_until_it_does_not() {
    let mut desk = Desk::open(owners(HEAD));
    desk.sends("M-900001", [AUTHOR, "local_lead"], None);
    let item = desk.passes(1).1.remove(0);
    desk.names();
    desk.says(Ok(decided(true)));
    assert_eq!(desk.passes(1).1, []);
    desk.says(Ok(owners(HEAD)));
    desk.hears();
    let again = desk.passes(1).1;
    let [back] = &again[..] else {
        panic!("one item: {again:?}")
    };
    assert_ne!(back.n, item.n);

    desk.presses(back);
    desk.says(Ok(decided(true)));
    desk.hears();
    assert_eq!(desk.passes(1).1, again);
}

/// Break: leave out the decision that a request names, and one named after its merge line changes nothing for hours.
#[test]
fn a_decision_named_after_the_line_brings_a_read() {
    let mut desk = Desk::open(Whose::NotYet);
    assert_eq!(desk.passes(0).0, 1);
    assert_eq!(desk.passes(1).0, 0);
    let named = PrDecided {
        url: URL
            .parse::<PullRequestRef>()
            .expect("a pull request")
            .into(),
        decision: "P-0007".parse().expect("a decision"),
    };
    desk.tasks
        .append(TASK, &session(AUTHOR), named.into(), None)
        .expect("the decision");
    assert_eq!(desk.passes(1).0, 1);
}
