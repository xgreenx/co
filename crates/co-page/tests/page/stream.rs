//! `page.stream`: the whole state at first, then each change alone, and nothing that the page hides.

use std::{
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    Event,
    Presence,
    Refusal,
    RowCancelled,
    daemon::{
        Route,
        Serves,
    },
};
use co_disk::KindName;
use co_fixtures::clock::Hands;
use co_github::{
    Part as Costs,
    Size,
};
use co_ledger::{
    gripes::Minutes,
    stages::Stages,
};
use co_messages::{
    button::Mark,
    envelope::Sort,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            Awaited,
            MessageId,
            Record,
        },
        room::{
            Part,
            Room,
        },
    },
    traffic::{
        Moved as Message,
        Moves,
        OpenAsk,
        Start,
        TrafficRoute,
        Waits as Waiting,
    },
    word::Word,
};
use co_page::{
    day::{
        Ask as DayAsk,
        Day,
        DayRoute,
        Did,
        Happened,
    },
    disk::{
        DiskFacts,
        DiskRoute,
        DiskStands,
        ShownKind,
    },
    gripes::{
        Griped,
        GripesRoute,
        ShownGripe,
        Stands,
    },
    link::{
        PrLink,
        SizedPr,
    },
    mail::{
        Mail,
        MailRoute,
        TaskMail,
    },
    members::{
        Crew,
        Member,
        MembersRoute,
    },
    merges::{
        HeldRequest,
        Merges,
        MergesRoute,
    },
    notes::{
        Learned,
        NotesRoute,
    },
    roles::{
        RolesRoute,
        Setups,
    },
    runs::{
        How,
        QueuedRun,
        RunEnd,
        RunsRoute,
        TestRuns,
        Tested,
        TestedRequest,
    },
    stream::{
        Changes,
        Entry,
        Held,
        Key,
        Lately,
        Moved,
        OpenMail,
        OpenWork,
        ReadsAhead,
        RecentDay,
        Source,
        Stream,
        StreamRoute,
        Streams,
        Told,
        Topic,
    },
    switches::{
        Switches,
        SwitchesRoute,
    },
    table::TableRoute,
    tasks::{
        Decided,
        OpenTask,
        RowMore,
        Stand,
        TaskMore,
        TasksRoute,
    },
    waits::WaitsRoute,
    wishes::{
        Wishes,
        WishesRoute,
    },
};
use co_shown::Line;
use co_store::{
    Stage,
    store::StoreError,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::Serialize;

use co_fixtures::tasks::linked;

use crate::{
    day::{
        HIDDEN,
        OPEN,
        Page as Waits,
        at,
        verdict,
    },
    mail::Desk,
    table::{
        plan,
        standing,
    },
    talk::{
        question,
        task,
    },
    waits::{
        NOW,
        item,
        later,
    },
};

const BEGAN: &str = "2026-01-01T00:00:00Z";
const UNTOLD: &str = "GitHub is still being read";
const ALL: [Topic; 7] = [
    Topic::Table,
    Topic::Staff,
    Topic::Runs,
    Topic::Merges,
    Topic::Mail,
    Topic::Waits,
    Topic::Disk,
];

/// The route over a company whose plan the test writes.
struct Page {
    desk: Desk,
    streams: Streams,
    /// The streams' clock.
    clock: Hands,
}

/// What a caller of some topics hears of them all, side by side.
#[derive(Debug, Serialize)]
struct Heard {
    held: Held,
    /// Whether each topic in it is whole.
    whole: bool,
    set: Vec<Entry>,
    gone: Vec<Key>,
}

impl From<Changes> for Heard {
    fn from(Changes { held, topics }: Changes) -> Heard {
        let whole = !topics.is_empty() && topics.values().all(|change| change.whole);
        let (mut set, mut gone) = (Vec::new(), Vec::new());
        for change in topics.into_values() {
            set.extend(change.set);
            gone.extend(change.gone);
        }
        Heard {
            held,
            whole,
            set,
            gone,
        }
    }
}

impl Page {
    /// T-0001 has `rows`, which stand at `stages`.
    fn open(rows: &[&str], stages: Result<Stages, &'static str>) -> Page {
        let desk = Desk::open(BEGAN);
        desk.said.page.write("T-0001", "plan.md", &plan(rows));
        let work = OpenWork {
            table: Arc::new(desk.work_table(stages)),
            open: Arc::new(desk.said.page.tasks()),
        };
        Page::telling(vec![Arc::new(work)], desk)
    }

    /// What `sources` tell, from the moment 0 on.
    fn telling(sources: Vec<Arc<dyn Source>>, desk: Desk) -> Page {
        let clock = Hands::at(at(0).into());
        let room = Arc::clone(&desk.said.mail.room);
        Page {
            streams: Streams::of(sources, room, Arc::new(clock.clone())),
            desk,
            clock,
        }
    }

    /// The plan of T-0001 has `rows` now, and the daemon heard it.
    fn write(&self, rows: &[&str]) {
        self.desk.said.page.write("T-0001", "plan.md", &plan(rows));
        self.desk.said.mail.room.moved(Part::Store);
    }

    fn ask(&self, known: Option<&Held>, poll: Duration) -> Result<Heard, String> {
        self.asks(known, &ALL, poll)
    }

    /// What a caller of `topics` hears.
    fn asks(
        &self,
        known: Option<&Held>,
        topics: &[Topic],
        poll: Duration,
    ) -> Result<Heard, String> {
        let answer = self.streams.serve(Stream {
            known: known.cloned(),
            topics: topics.iter().copied().collect(),
            poll,
            anew: false,
        });
        answer
            .map(Heard::from)
            .map_err(|refusal| refusal.to_string())
    }

    /// What a caller of `topics` hears now, each by itself.
    fn each(&self, known: Option<&Held>, topics: &[Topic]) -> Changes {
        let answer = self.streams.serve(Stream {
            known: known.cloned(),
            topics: topics.iter().copied().collect(),
            poll: Duration::ZERO,
            anew: true,
        });
        answer.expect("the changes")
    }

    fn since(&self, known: Option<&Held>) -> Heard {
        self.ask(known, StreamRoute::POLL).expect("the changes")
    }
}

fn row(name: &str) -> Key {
    Key::Row(format!("T-0001/{name}").parse().expect("a key"))
}

impl Heard {
    /// The key of each entry set, in their order.
    fn keys(&self) -> Vec<Key> {
        self.set.iter().map(Entry::key).collect()
    }
}

/// Breaks: send the whole again after a change; send a row that stayed as it was; or send nothing at first.
#[test]
fn a_change_of_one_row_sends_that_row_alone() {
    let (menu, oven) = (
        "Menu | dev-1 | any | 3 | | | | open",
        "Oven | dev-1 | any | 5 | | | | open",
    );
    let page = Page::open(&[menu, oven], Err(UNTOLD));
    let first = page.since(None);
    let epic = |id: &str| Key::Epic(task(id));
    assert!(first.whole);
    assert_eq!(
        first.keys(),
        [
            Key::Table,
            Key::Order,
            epic("T-0001"),
            row("Menu"),
            row("Oven"),
            Key::Last(task("T-0001")),
            Key::Decided(task("T-0001")),
            Key::Requests(task("T-0001"))
        ]
    );

    page.write(&[menu, "Oven | dev-1 | any | 5 | It bakes. | | | open"]);
    let next = page.since(Some(&first.held));
    assert_eq!(
        (next.whole, next.keys(), &next.gone[..]),
        (false, vec![row("Oven")], &[][..])
    );
    let [Entry::Row(oven)] = &next.set[..] else {
        panic!("one row: {:?}", next.set)
    };
    let plain = oven.facts.plain.as_ref().map(|plain| plain.what.as_str());
    assert_eq!(plain, Some("It bakes."));

    // Its epic's sums move with its points.
    page.write(&[menu, "Oven | dev-1 | any | 8 | It bakes. | | | open"]);
    let heavier = page.since(Some(&next.held));
    assert_eq!(heavier.keys(), [epic("T-0001"), row("Oven")]);
    let Entry::Epic(shop) = &heavier.set[0] else {
        panic!("the epic: {:?}", heavier.set)
    };
    let points = shop.more.as_ref().and_then(|more| more.points);
    assert_eq!(points.map(|points| points.open), Some(11));
    let next = heavier;

    let still = page
        .ask(Some(&next.held), Duration::ZERO)
        .expect("an answer");
    assert_eq!(
        (still.held, still.whole, still.set, still.gone),
        (next.held, false, vec![], vec![])
    );
}

/// Breaks: send each row whose place moved; or keep one that is done.
#[test]
fn a_row_that_is_done_goes_and_only_the_orders_move() {
    let [menu, oven, lamp] = ["Menu", "Oven", "Lamp"]
        .map(|name| format!("{name} | dev-1 | any | 3 | | | | open"));
    let page = Page::open(&[&menu, &oven, &lamp], Err(UNTOLD));
    let first = page.since(None);

    page.write(&["Menu | dev-1 | any | 3 | | | | done", &oven, &lamp]);
    let next = page.since(Some(&first.held));

    assert_eq!(next.keys(), [Key::Order, Key::Epic(task("T-0001"))]);
    assert_eq!(next.gone, [row("Menu")]);
    let rows =
        ["T-0001/Oven", "T-0001/Lamp"].map(|key| Some(key.parse().expect("a key")));
    let [Entry::Order(order), Entry::Epic(epic)] = &next.set[..] else {
        panic!("two orders: {:?}", next.set)
    };
    assert_eq!((&order[..], &epic.rows[..]), (&rows[..], &rows[..]));
}

/// Breaks: answer the last change alone; name an entry as gone that came back; or take the number of a daemon that ran
/// before for one of this.
#[test]
fn whoever_was_away_gets_all_it_missed_and_from_another_daemon_the_whole() {
    let open =
        |name: &str, points: u8| format!("{name} | dev-1 | any | {points} | | | | open");
    let page = Page::open(
        &[&open("Menu", 1), &open("Oven", 1), &open("Lamp", 1)],
        Err(UNTOLD),
    );
    let first = page.since(None);
    page.write(&[&open("Menu", 2), &open("Lamp", 1)]);
    let second = page.since(Some(&first.held));
    assert_eq!(second.gone, [row("Oven")]);
    page.write(&[&open("Menu", 2), &open("Oven", 1)]);
    let third = page.since(Some(&second.held));
    assert_eq!(third.gone, [row("Lamp")]);

    let missed = page.since(Some(&first.held));
    let epic = Key::Epic(task("T-0001"));
    assert_eq!(missed.held, third.held);
    assert_eq!(missed.keys(), [Key::Order, epic, row("Menu"), row("Oven")]);
    assert_eq!(
        (missed.whole, &missed.gone[..]),
        (false, &[row("Lamp")][..])
    );

    let earlier = Held {
        started: at(1),
        ..first.held
    };
    let whole = page.since(Some(&earlier));
    assert_eq!(
        (whole.whole, whole.set.len(), whole.gone),
        (true, 8, vec![])
    );
}

/// Break: send a caller the changes though some of the entries that went are forgotten, and it shows them for ever.
#[test]
fn whoever_holds_a_state_from_before_a_forgotten_entry_gets_the_whole() {
    let rows: Vec<String> = (0..1002)
        .map(|n| format!("R{n} | dev-1 | any | 1 | | | | open"))
        .collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let page = Page::open(&rows, Err(UNTOLD));
    let first = page.since(None);
    page.write(&rows[..1001]);
    let second = page.since(Some(&first.held));
    assert_eq!((second.whole, second.gone.len()), (false, 1));
    page.write(&rows[..1]);

    let near = page.since(Some(&second.held));
    assert_eq!((near.whole, near.gone.len()), (false, 1000));
    let far = page.since(Some(&first.held));
    assert_eq!((far.whole, far.set.len(), far.gone.len()), (true, 7, 0));
}

/// An answer that the test changes, and how often it was asked for.
struct Kept<R: Route> {
    answer: Mutex<Result<R::Answer, &'static str>>,
    asked: AtomicUsize,
}

impl<R: Route> Kept<R> {
    fn of(answer: R::Answer) -> Arc<Kept<R>> {
        Arc::new(Kept {
            answer: Mutex::new(Ok(answer)),
            asked: AtomicUsize::new(0),
        })
    }

    fn is(&self, answer: Result<R::Answer, &'static str>) {
        *self.answer.lock().expect("the answer") = answer;
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl<R> Serves for Kept<R>
where
    R: Route<Answer: Clone + Send> + Send + Sync,
{
    type Route = R;
    type Error = Refusal;

    fn serve(&self, _: R::Ask) -> Result<R::Answer, Refusal> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.answer
            .lock()
            .expect("the answer")
            .clone()
            .map_err(Refusal::new)
    }
}

impl ReadsAhead for Kept<TasksRoute> {
    fn read_ahead(&self) {}
}

/// Each topic, as the test sets it.
struct Company {
    page: Page,
    /// What the table is worked out from.
    work: Arc<dyn Source>,
    table: Arc<Kept<TableRoute>>,
    open: Arc<Kept<TasksRoute>>,
    staff: Arc<Kept<MembersRoute>>,
    runs: Arc<Kept<RunsRoute>>,
    merges: Arc<Kept<MergesRoute>>,
    mail: Arc<Kept<MailRoute>>,
    messages: Arc<Kept<TrafficRoute>>,
    waits: Arc<Kept<WaitsRoute>>,
    disk: Arc<Kept<DiskRoute>>,
}

impl Company {
    /// An empty table, and `members` on the staff.
    fn of(members: &[&str]) -> Company {
        Company::with(members, Desk::open(BEGAN))
    }

    /// The table of `desk`, `members` on the staff, and nothing else.
    fn with(members: &[&str], desk: Desk) -> Company {
        let table = Kept::of(desk.work_table(Err(UNTOLD)).serve(()).expect("a table"));
        let open = Kept::of(desk.said.page.tasks().serve(()).expect("the tasks"));
        let staff = Kept::of(crew(members));
        let runs = Kept::of(TestRuns {
            since: at(0),
            requests: Vec::new(),
            here: Some(Vec::new()),
        });
        let merges = Kept::of(no_merges());
        let mail = Kept::of(Mail { tasks: Vec::new() });
        let messages = Kept::of(asked(&[]));
        let waits = Kept::of(Waits::open().waits_with(Vec::new(), None));
        let disk = Kept::of(no_disk());
        let work = Arc::new(OpenWork {
            table: table.clone(),
            open: open.clone(),
        });
        let sources: Vec<Arc<dyn Source>> = vec![
            work.clone(),
            staff.clone(),
            runs.clone(),
            merges.clone(),
            Arc::new(OpenMail {
                unread: mail.clone(),
                messages: messages.clone(),
                clock: Arc::new(Hands::at(at(0).into())),
            }),
            waits.clone(),
            disk.clone(),
        ];
        Company {
            page: Page::telling(sources, desk),
            work,
            table,
            open,
            staff,
            runs,
            merges,
            mail,
            messages,
            waits,
            disk,
        }
    }

    /// What a caller that holds all hears once `part` moved.
    fn news(&self, part: Part, change: impl FnOnce(&Company)) -> Heard {
        let first = self.page.since(None);
        change(self);
        self.moved(part);
        self.page.since(Some(&first.held))
    }

    fn moved(&self, part: Part) {
        self.page.desk.said.mail.room.moved(part);
    }

    /// Changes what the open tasks say.
    fn tasks(&self, change: impl FnOnce(&mut Vec<OpenTask>)) {
        let mut open = self.open.answer.lock().expect("the tasks");
        change(&mut open.as_mut().expect("the tasks").tasks);
    }
}

/// A disk nobody looked at.
fn no_disk() -> DiskStands {
    DiskStands {
        facts: DiskFacts {
            looked_at: None,
            looking: false,
            failed: None,
            free: 7,
            docker_off: false,
            users_unknown: None,
            by_settings: false,
            freeing: None,
            run: None,
            run_failed: None,
            docker: None,
        },
        kinds: Vec::new(),
    }
}

fn no_merges() -> Merges {
    Merges {
        switched: None,
        repos: Some(Vec::new()),
        holds: Vec::new(),
        hidden: 0,
        merged: Vec::new(),
        merged_days: 7,
        merged_more: 0,
        merged_hidden: 0,
    }
}

/// The open asks: each message by its number, with who owes the answer and how it stands.
fn asked(asks: &[(u32, &str, Waiting)]) -> Moves {
    let ask = |&(n, to, state): &(u32, &str, Waiting)| OpenAsk {
        id: message(n),
        since: at(4),
        from: "ada".parse().expect("a name"),
        to: to.parse().expect("a name"),
        read: None,
        review: false,
        state,
        task: None,
    };
    Moves {
        asks: asks.iter().map(ask).collect(),
        messages: Vec::new(),
        more: false,
    }
}

fn message(n: u32) -> MessageId {
    format!("M-{n:04}").parse().expect("a message's id")
}

/// `members`, each at work.
fn crew(members: &[&str]) -> Crew {
    let member = |name: &&str| Member {
        name: name.parse().expect("a name"),
        role: None,
        state: Presence::Working,
        since: None,
        stands: None,
        holds: None,
    };
    Crew {
        members: members.iter().map(member).collect(),
    }
}

fn member(name: &str) -> Key {
    Key::Member(name.parse().expect("a name"))
}

/// Break: leave out a part, and what it changed shows only once another one moves.
#[test]
fn each_part_the_table_comes_from_ends_a_wait() {
    thread::scope(|scope| {
        for part in [
            Part::Store,
            Part::Prs,
            Part::Looks,
            Part::Movers,
            Part::Served,
            Part::Line,
            Part::Seats,
            Part::Answers,
        ] {
            scope.spawn(move || {
                let Company { page, table, .. } = &Company::of(&[]);
                let first = page.since(None);
                thread::scope(|scope| {
                    let waiting = scope.spawn(|| page.since(Some(&first.held)));
                    if let Ok(table) = &mut *table.answer.lock().expect("the table") {
                        table.hidden += 1;
                    }
                    page.desk.said.mail.room.moved(part);
                    assert_eq!(
                        waiting.join().expect("an answer").keys(),
                        [Key::Table],
                        "{part:?}"
                    );
                });
            });
        }
    });
}

/// Break: wait on after the changes are heard no more, and an old page passes for the present one.
#[test]
fn an_ask_is_refused_once_the_changes_are_heard_no_more_a_waiting_one_too() {
    let page = Page::open(&[], Err(UNTOLD));
    let first = page.since(None);
    let waited = thread::scope(|scope| {
        let waiting = scope.spawn(|| page.ask(Some(&first.held), StreamRoute::POLL));
        page.desk.said.mail.room.deafen();
        waiting.join().expect("an answer")
    });
    assert!(waited.is_err(), "{waited:?}");
    assert!(page.ask(None, Duration::ZERO).is_err(), "a first ask too");
}

/// While nothing moves, the refusal is the one answer that comes.
#[test]
fn an_ask_past_the_last_place_is_refused_until_one_ends() {
    let page = Page::open(&[], Err(UNTOLD));
    let first = page.since(None);
    let (answers, answered) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..=StreamRoute::WAITS {
            let (answers, page, held) = (answers.clone(), &page, &first.held);
            scope.spawn(move || answers.send(page.ask(Some(held), StreamRoute::POLL)));
        }
        let refused = answered.recv().expect("an answer");
        assert!(refused.is_err(), "{refused:?}");
        page.write(&["Menu | dev-1 | any | 3 | | | | open"]);
        for _ in 0..StreamRoute::WAITS {
            assert!(answered.recv().expect("an answer").is_ok());
        }
    });
    assert!(
        page.ask(Some(&first.held), Duration::ZERO).is_ok(),
        "the places are free again"
    );
}

/// Break: hand on what the page's list hides: a listed task, a row that names one, open or cancelled, a listed request, or
/// a next step or a comment that names one.
#[test]
fn nothing_that_the_page_hides_is_in_the_stream() {
    let mut till = standing(Stage::InReview, "waits for T-0008", &[HIDDEN]);
    till.steps = None;
    let stages = Stages {
        rows: [("T-0001/Till".parse().expect("a key"), till)].into(),
        failed: Some("T-0008 is not read yet".to_owned()),
        before: [].into(),
        at: Some(at(90)),
    };
    let rows = [
        "Lamp of T-0008 | dev-1 | any | 8 | A lamp. | | | open",
        "Till | dev-1 | any | 5 | You pay by card. | | | open",
        "Door of T-0008 | dev-1 | any | 2 | A door. | | | dropped",
        "Menu | dev-1 | T-0008 | 3 | As in T-0008. | | | open",
    ];
    let page = Page::open(&rows, Ok(stages));
    page.desk
        .said
        .page
        .log("T-0008", 2, "local_dev", linked(HIDDEN));
    page.desk.said.page.write(
        "T-0008",
        "plan.md",
        &plan(&["Safe | dev-1 | any | 3 | A safe. | | | open"]),
    );
    let cancelled = RowCancelled {
        row: "Door".into(),
        state: Some("open".to_owned()),
        word: "W-0007".parse().expect("a word"),
    };
    page.desk
        .said
        .page
        .log("T-0001", 60, "owner", cancelled.into());
    let word = Word::About {
        task: task("T-0001"),
        row: Some("Till".parse().expect("a row")),
        text: format!("Is it as in {HIDDEN}?"),
    };
    page.desk.said.say(4, word);

    let first = page.since(None);

    let text = serde_json::to_string(&first).expect("JSON");
    for hidden in [
        "T-0008", "pull/71", "Lamp", "lamp", "Door", "door", "Menu", "Safe", "safe",
    ] {
        assert!(!text.contains(hidden), "{hidden} stands in {text}");
    }
    let [
        Entry::Table(head),
        Entry::Order(order),
        Entry::Epic(epic),
        Entry::Row(till),
        Entry::Last(_),
        Entry::Decided(_),
        Entry::Requests(_),
    ] = &first.set[..]
    else {
        panic!("{:?}", first.set)
    };
    let place = [None, Some("T-0001/Till".parse().expect("a key"))];
    assert_eq!((&order[..], &epic.rows[..]), (&place[..], &place[..]));
    assert_eq!(
        (
            till.facts.said.comments,
            &till.facts.next,
            &till.facts.requests[..]
        ),
        (0, &None, &[][..])
    );
    assert_eq!((head.hidden, &epic.facts.cancelled[..]), (3, &[][..]));
}

/// Break: tell when a request's last event came in its task's entry, and each one sends all the task's decisions again.
#[test]
fn a_review_that_moves_no_request_on_sends_the_time_of_the_last_event_alone() {
    let page = Page::open(&["Menu | dev-1 | any | 3 | | | | open"], Err(UNTOLD));
    // Through the store: the kept staff follows its journal.
    let review = |second| {
        let event = Event {
            at: at(second),
            session: "local_dev".into(),
            body: verdict(OPEN).into(),
        };
        let line = event.to_json().expect("a line");
        let store = page.desk.said.page.store();
        let written: Result<(), StoreError> = store
            .write(|write| write.add_lines("T-0001", slice::from_ref(&line), "verdict"));
        written.expect("a review");
        page.desk.said.mail.room.moved(Part::Store);
    };
    page.desk
        .said
        .page
        .log("T-0001", 60, "local_dev", linked(OPEN));
    review(61);
    let first = page.since(None);
    let requests = first.set.iter().find_map(|entry| match entry {
        Entry::Requests(requests) => Some(requests.prs.len()),
        _ => None,
    });
    assert_eq!(requests, Some(1));
    review(62);
    assert_eq!(
        page.since(Some(&first.held)).keys(),
        [Key::Last(task("T-0001"))]
    );
}

/// T-0001 with two rows and 200 decisions of the owner, and `members` on the staff.
fn decided(members: &[&str]) -> Company {
    let desk = Desk::open(BEGAN);
    let rows = [
        "Menu | dev-1 | any | 3 | | | | open",
        "Oven | dev-1 | any | 5 | | | | open",
    ];
    desk.said.page.write("T-0001", "plan.md", &plan(&rows));
    let company = Company::with(members, desk);
    company.tasks(|tasks| {
        let decided = (1..=200).map(|n| Decided {
            id: format!("P-{n:04}").parse().expect("a decision's id"),
            day: "2026-01-01".parse().expect("a day"),
            text: None,
            rows: Vec::new(),
        });
        tasks[0].lists.decisions = decided.collect();
    });
    company
}

/// How long `answer` is on its way to the page.
fn size(answer: &impl Serialize) -> usize {
    serde_json::to_string(answer).expect("JSON").len()
}

/// Break: tell the decisions in the task's entry, and each move of a row, which moves its task's sums, sends them all.
#[test]
fn a_row_that_moves_costs_about_its_own_row() {
    let company = decided(&[]);
    let first = company.page.each(None, &[Topic::Table]);
    company.tasks(|tasks| {
        tasks[0].rows[1].more.state = Stand::Held;
        tasks[0].more.filled = None;
    });
    company.moved(Part::Store);
    let moved = company.page.each(Some(&first.held), &[Topic::Table]);
    let table = &moved.topics[&Topic::Table];
    let keys: Vec<Key> = table.set.iter().map(Entry::key).collect();
    assert_eq!(
        (table.whole, keys),
        (false, vec![Key::Epic(task("T-0001")), row("Oven")])
    );
    let (all, one) = (size(&first), size(&moved));
    assert!(all > 8_000 && one < 2_000, "{one} of {all} bytes");
}

/// Breaks: send what is held again with a topic that is new; leave a new one out that holds nothing; or call one changed
/// that is not.
#[test]
fn another_view_brings_the_topics_that_were_not_held() {
    let company = decided(&["ada"]);
    let table = company.page.each(None, &[Topic::Table]);
    let both = company.page.each(
        Some(&table.held),
        &[Topic::Table, Topic::Staff, Topic::Mail],
    );
    let told: Vec<(Topic, bool, usize)> = both
        .topics
        .iter()
        .map(|(topic, change)| (*topic, change.whole, change.set.len()))
        .collect();
    assert_eq!(told, [(Topic::Staff, true, 2), (Topic::Mail, true, 0)]);
    assert_eq!(
        both.held.topics,
        [Topic::Table, Topic::Staff, Topic::Mail].into()
    );
    let (whole, view) = (size(&table), size(&both));
    assert!(whole > 8_000 && view < 1_000, "{view} beside {whole} bytes");

    let staff = company.page.each(Some(&both.held), &[Topic::Staff]);
    assert_eq!(
        (staff.topics, staff.held.topics),
        ([].into(), [Topic::Staff].into())
    );

    let earlier = Held {
        started: at(1),
        ..both.held
    };
    let anew = company
        .page
        .each(Some(&earlier), &[Topic::Staff, Topic::Mail]);
    assert!(anew.topics.len() == 2 && anew.topics.values().all(|change| change.whole));
}

/// Breaks: name an entry that went in each topic; or say of a topic that does not read that another one doesn't.
#[test]
fn what_went_and_what_does_not_read_stands_in_its_topic() {
    let company = decided(&["ada", "bo"]);
    let topics = [Topic::Table, Topic::Staff];
    let first = company.page.each(None, &topics);
    company.staff.is(Ok(crew(&["ada"])));
    let left = company.page.each(Some(&first.held), &topics);
    assert_eq!(left.topics.keys().collect::<Vec<_>>(), [&Topic::Staff]);
    assert_eq!(left.topics[&Topic::Staff].gone, [member("bo")]);

    company.staff.is(Err("no session reads"));
    let lost = company.page.each(Some(&left.held), &topics);
    assert_eq!(lost.topics.keys().collect::<Vec<_>>(), [&Topic::Staff]);
    assert_eq!(
        lost.topics[&Topic::Staff].set,
        [Entry::Unread(Topic::Staff)]
    );
}

/// Break: send nothing where a list alone changed, or its task with it.
#[test]
fn a_list_that_changed_comes_alone() {
    let company = decided(&[]);
    let news = company.news(Part::Store, |company| {
        company.tasks(|tasks| tasks[0].lists.decisions.truncate(1));
    });
    let [Entry::Decided(decided)] = &news.set[..] else {
        panic!("one list: {news:?}")
    };
    assert_eq!(decided.decisions.len(), 1);
}

/// Break: write the fields of the missing half flat beside the others, where a row reads back with an empty one.
#[test]
fn a_row_whose_other_half_is_not_read_yet_says_so_to_its_reader() {
    let desk = Desk::open(BEGAN);
    let rows = ["Menu | dev-1 | any | 3 | | | | open"];
    desk.said.page.write("T-0001", "plan.md", &plan(&rows));
    let company = Company::with(&[], desk);
    let mut open = company.open.answer.lock().expect("the tasks");
    open.as_mut().expect("the tasks").tasks.clear();
    drop(open);
    let told = company.page.each(None, &[Topic::Table]);
    let table = &told.topics[&Topic::Table].set;
    let [_, _, Entry::Epic(epic), Entry::Row(menu), ..] = &table[..] else {
        panic!("{told:?}");
    };
    assert_eq!((&epic.more, &menu.more), (&None, &None));
    let text = serde_json::to_string(&told).expect("JSON");
    assert_eq!(
        serde_json::from_str::<Changes>(&text).expect("the changes"),
        told
    );
}

/// Break: read an ask with a field that no caller sends.
#[test]
fn a_held_state_reads_back_as_it_was_written() {
    let started: At = at(3);
    let ask = Stream {
        known: Some(Held {
            started,
            change: 7,
            topics: [Topic::Staff].into(),
        }),
        topics: [Topic::Table, Topic::Staff].into(),
        poll: Duration::ZERO,
        anew: true,
    };
    let text = serde_json::to_string(&ask).expect("JSON");
    assert_eq!(serde_json::from_str::<Stream>(&text).expect("an ask"), ask);
}

/// Break: leave out a part, and what it changed shows only once another one moves.
#[test]
fn each_part_the_staff_comes_from_ends_a_wait_and_the_member_comes_alone() {
    thread::scope(|scope| {
        for part in [Part::Staff, Part::Store, Part::Runs] {
            scope.spawn(move || {
                let company = Company::of(&["ada", "bo"]);
                let page = &company.page;
                let first = page.since(None);
                assert!(
                    first.keys().contains(&Key::Staff)
                        && first.keys().contains(&member("ada"))
                );
                let held = thread::scope(|scope| {
                    let waiting = scope.spawn(|| page.since(Some(&first.held)));
                    let mut now = crew(&["ada", "bo"]);
                    now.members[1].state = Presence::Idle;
                    company.staff.is(Ok(now));
                    company.moved(part);
                    let next = waiting.join().expect("an answer");
                    assert_eq!(
                        (next.keys(), next.whole),
                        (vec![member("bo")], false),
                        "{part:?}"
                    );
                    next.held
                });
                company.staff.is(Ok(crew(&["ada"])));
                company.moved(part);
                let left = page.since(Some(&held));
                assert_eq!(
                    (left.keys(), left.gone),
                    (vec![Key::Staff], vec![member("bo")])
                );
            });
        }
    });
}

/// Breaks: work out a topic that nobody asked for, or one of which nothing moved; or wake a caller for what it did not ask.
#[test]
fn a_topic_is_worked_out_once_it_moved_and_only_for_those_who_ask() {
    let company = Company::of(&["ada"]);
    let table = &[Topic::Table];
    let first = company
        .page
        .asks(None, table, Duration::ZERO)
        .expect("the table");
    assert!(first.keys().iter().all(|key| *key != Key::Staff));
    assert_eq!((company.table.asked(), company.staff.asked()), (1, 0));

    let all = company.page.since(None);
    assert_eq!((company.table.asked(), company.staff.asked()), (1, 1));
    company.staff.is(Ok(crew(&["ada", "bo"])));
    company.moved(Part::Staff);
    assert!(
        company
            .page
            .since(Some(&all.held))
            .keys()
            .contains(&member("bo"))
    );
    assert_eq!((company.table.asked(), company.staff.asked()), (1, 2));

    let still = company
        .page
        .asks(Some(&first.held), table, Duration::ZERO)
        .expect("an answer");
    assert_eq!(
        (still.whole, still.set, still.gone),
        (false, vec![], vec![])
    );
    assert!(
        still.held.change > first.held.change,
        "it holds the present state"
    );
}

/// Breaks: refuse all for one topic that does not read; say nothing of it, and an empty staff passes for the present one;
/// or drop what was read before.
#[test]
fn a_topic_that_does_not_read_is_called_unread_and_the_others_go_on() {
    let company = Company::of(&["ada"]);
    let page = &company.page;
    let unread = Key::Unread(Topic::Staff);
    company.staff.is(Err("no session reads"));
    let first = page.since(None);
    let of_staff = |changes: &Heard| -> Vec<Key> {
        let staff =
            |key: &Key| matches!(key, Key::Staff | Key::Member(_) | Key::Unread(_));
        changes.keys().into_iter().filter(staff).collect()
    };
    assert_eq!(of_staff(&first), vec![unread.clone()]);
    assert!(first.keys().contains(&Key::Table));

    company.staff.is(Ok(crew(&["ada"])));
    company.moved(Part::Staff);
    let read = page.since(Some(&first.held));
    assert_eq!(
        (of_staff(&read), &read.gone),
        (vec![Key::Staff, member("ada")], &vec![unread.clone()])
    );

    company.staff.is(Err("no session reads"));
    company.moved(Part::Staff);
    let lost = page.since(Some(&read.held));
    assert_eq!(
        (lost.keys(), lost.gone),
        (vec![unread], vec![]),
        "what was read stays"
    );
}

/// Break: keep what was read before for a topic that does not read now, and a name that the page never shows any more
/// stays on it.
#[test]
fn nothing_stays_from_before_the_page_showed_less() {
    let company = Company::of(&["ada"]);
    let first = company.page.since(None);
    company.staff.is(Err("no session reads"));
    company.moved(Part::Unnamed);
    let next = company.page.since(Some(&first.held));
    assert!(next.whole, "whatever else the caller holds goes");
    assert!(
        !next.keys().contains(&member("ada"))
            && next.keys().contains(&Key::Unread(Topic::Staff))
    );
}

/// Break: forget what moved while a topic rests, and the last change of several comes with the next one.
#[test]
fn the_last_change_of_several_comes_once_the_topic_has_rested() {
    let company = Company::of(&["ada"]);
    let mut held = company.page.since(None).held;
    for name in ["bo", "cy", "di"] {
        company.staff.is(Ok(crew(&["ada", name])));
        company.moved(Part::Staff);
    }
    let mut seen = Vec::new();
    while !seen.contains(&member("di")) {
        let next = company.page.since(Some(&held));
        seen.extend(next.keys());
        held = next.held;
    }
    assert_eq!(seen, [Key::Staff, member("di")], "the changes come as one");
}

/// Whoever pressed a button may see nothing from before the press. Breaks: have such an ask wait until the topic has
/// rested, or look only where something moved; or work out a topic that it does not name.
#[test]
fn an_ask_for_a_new_look_waits_for_no_rest() {
    let company = Company::of(&["ada"]);
    let first = company.page.since(None);
    let anew = |topic| Heard::from(company.page.each(None, &[topic])).keys();
    company.staff.is(Ok(crew(&["ada", "bo"])));
    assert!(!anew(Topic::Mail).contains(&member("bo")));
    let old = company
        .page
        .ask(Some(&first.held), Duration::ZERO)
        .expect("no change");
    assert_eq!(old.keys(), [], "nobody told of a move");
    assert!(anew(Topic::Staff).contains(&member("bo")));

    company.staff.is(Ok(crew(&["ada", "cy"])));
    company.moved(Part::Staff);
    assert!(anew(Topic::Staff).contains(&member("cy")), "it rests now");
}

type Change<T> = fn(&mut T);

/// Break: leave a fact out of the entries, or send a neighbour with it; or send a task whole at each event in it, which
/// moves the time of its last one.
#[test]
fn each_fact_that_the_table_lacks_is_told_alone() {
    let task_facts: [(&str, Change<TaskMore>); 5] = [
        ("merges", |task| task.merges_without_owner ^= true),
        ("filled", |task| task.filled = None),
        ("points", |task| task.points = None),
        ("chain", |task| task.chain = None),
        ("placed", |task| task.placed = Some(at(500))),
    ];
    let row_facts: [(&str, Change<RowMore>); 3] = [
        ("state", |row| row.state = Stand::Held),
        ("taken", |row| row.taken = Some(at(500))),
        ("written", |row| row.written = Some(at(500))),
    ];
    let desk = || {
        let desk = Desk::open(BEGAN);
        let rows = [
            "Menu | dev-1 | any | 3 | | | | open",
            "Oven | dev-1 | any | 5 | | | | open",
        ];
        desk.said.page.write("T-0001", "plan.md", &plan(&rows));
        Company::with(&[], desk)
    };
    for (fact, change) in task_facts {
        let news = desk().news(Part::Store, |company| {
            let mut open = company.open.answer.lock().expect("the tasks");
            change(&mut open.as_mut().expect("the tasks").tasks[0].more);
        });
        assert_eq!(news.keys(), [Key::Epic(task("T-0001"))], "{fact}");
    }
    let grown = desk().news(Part::Store, |company| {
        let mut open = company.open.answer.lock().expect("the tasks");
        open.as_mut().expect("the tasks").tasks[0].last = at(500);
    });
    assert_eq!(grown.keys(), [Key::Last(task("T-0001"))]);
    for (fact, change) in row_facts {
        let news = desk().news(Part::Store, |company| {
            let mut open = company.open.answer.lock().expect("the tasks");
            change(&mut open.as_mut().expect("the tasks").tasks[0].rows[1].more);
        });
        assert_eq!(news.keys(), [row("Oven")], "{fact}");
    }
}

/// A run of the queue that `ended` so.
fn run(id: u64, ended: Option<How>) -> QueuedRun {
    QueuedRun {
        id,
        owner: None,
        what: None,
        added: at(1),
        started: Some(at(2)),
        ended: ended.map(|how| RunEnd { at: at(3), how }),
    }
}

fn link(number: u64) -> PrLink {
    PrLink {
        owner: "ada".to_owned(),
        repo: "shop".to_owned(),
        number,
    }
}

/// Breaks: send the other runs with the one that ended; or send every request at each look at GitHub, which renews the
/// time of its read alone.
#[test]
fn the_end_of_a_run_and_a_look_at_github_send_one_entry_each() {
    let tested = |number, read| TestedRequest {
        tested: Tested {
            pr: link(number),
            title: None,
            owner: None,
            task: None,
            through: false,
            checks: Vec::new(),
        },
        read: at(read),
    };
    let tests = |read, ended| {
        Ok(TestRuns {
            since: at(0),
            requests: vec![tested(1, read), tested(2, read)],
            here: Some(vec![run(7, None), run(8, ended)]),
        })
    };
    let company = Company::of(&[]);
    company.runs.is(tests(5, None));
    let ended = company.news(Part::Runs, |company| {
        company.runs.is(tests(5, Some(How::Passed)))
    });
    assert_eq!((ended.keys(), ended.gone), (vec![Key::Run(8)], vec![]));

    let looked = company.news(Part::Runs, |company| {
        company.runs.is(tests(9, Some(How::Passed)))
    });
    assert_eq!(looked.keys(), [Key::TestsRead]);
}

/// Break: leave the store out of what the tests and the unread counts come from, and a title or a word that it changed
/// shows only once a run or an answer comes.
#[test]
fn a_write_to_the_store_tells_the_tests_and_the_counts_too() {
    let company = Company::of(&[]);
    let news = company.news(Part::Store, |company| {
        if let Ok(runs) = &mut *company.runs.answer.lock().expect("the runs") {
            runs.here = Some(vec![run(7, None)]);
        }
        let mail = TaskMail {
            task: task("T-0001"),
            unread: 1,
            rows: Vec::new(),
        };
        company.mail.is(Ok(Mail { tasks: vec![mail] }));
    });
    assert_eq!(news.keys(), [Key::Run(7), Key::Mail(task("T-0001"))]);
}

/// Breaks: send the other holds with a new one; take two members' holds of one request for one; or keep one that is over.
#[test]
fn a_hold_and_its_end_send_one_entry_each() {
    let hold = |by: &str| HeldRequest {
        pr: SizedPr {
            pr: link(1),
            size: None,
        },
        by: Some(by.parse().expect("a name")),
        since: at(4),
        reason: None,
    };
    let holds = |by: &[&str]| {
        Ok(Merges {
            holds: by.iter().map(|by| hold(by)).collect(),
            ..no_merges()
        })
    };
    let key = |by: &str| Key::Hold(link(1), at(4), Some(by.parse().expect("a name")));
    let company = Company::of(&[]);
    company.merges.is(holds(&["ada"]));
    let held = company.news(Part::Store, |company| {
        company.merges.is(holds(&["ada", "bo"]))
    });
    assert_eq!((held.keys(), held.gone), (vec![key("bo")], vec![]));

    let over = company.news(Part::Store, |company| company.merges.is(holds(&["bo"])));
    assert_eq!((over.keys(), over.gone), (vec![], vec![key("ada")]));
}

/// Breaks: hear of no look at GitHub or of no read of a title, and the size waits for the next change of the store; or
/// take a request with another size for another hold, and its line goes and comes.
#[test]
fn a_size_that_comes_sends_its_hold_anew() {
    let holds = |files: Option<u64>| {
        let size = files.map(|files| Size {
            files,
            added: 523,
            removed: 160,
        });
        let hold = HeldRequest {
            pr: SizedPr { pr: link(1), size },
            by: None,
            since: at(4),
            reason: None,
        };
        Ok(Merges {
            holds: vec![hold],
            ..no_merges()
        })
    };
    let company = Company::of(&[]);
    company.merges.is(holds(None));
    for (part, files) in [(Part::Looks, 4), (Part::Prs, 5)] {
        let sized = company.news(part, |company| company.merges.is(holds(Some(files))));
        assert_eq!(
            (sized.keys(), sized.gone),
            (vec![Key::Hold(link(1), at(4), None)], vec![]),
            "{part:?}"
        );
    }
}

/// Break: hear of no look at GitHub, and the size of an item's request waits for the next change of the list.
#[test]
fn a_look_at_github_brings_an_item_the_size_of_its_request() {
    let asks = |size: Option<Size>| {
        let mut waits =
            Waits::open().waits_with(vec![item(1, "Pick a name").into()], None);
        waits.items[0].requests = vec![SizedPr { pr: link(1), size }];
        Ok(waits)
    };
    let company = Company::of(&[]);
    company.waits.is(asks(None));
    let size = Size {
        files: 4,
        added: 523,
        removed: 160,
    };
    let sized = company.news(Part::Looks, |company| company.waits.is(asks(Some(size))));
    assert_eq!(sized.keys(), [Key::Item(1)]);
}

/// Breaks: send the counts of the other tasks with one that moved; or leave the count of a task that is read.
#[test]
fn the_count_of_one_task_comes_alone_and_goes_once_all_is_read() {
    let unread = |tasks: &[(&str, usize)]| {
        let of = |(id, unread): &(&str, usize)| TaskMail {
            task: task(id),
            unread: *unread,
            rows: Vec::new(),
        };
        Ok(Mail {
            tasks: tasks.iter().map(of).collect(),
        })
    };
    let company = Company::of(&[]);
    company.mail.is(unread(&[("T-0001", 1), ("T-0002", 4)]));
    let more = company.news(Part::Answers, |company| {
        company.mail.is(unread(&[("T-0001", 2), ("T-0002", 4)]));
    });
    assert_eq!(
        (more.keys(), more.gone),
        (vec![Key::Mail(task("T-0001"))], vec![])
    );

    let read = company.news(Part::Answers, |company| {
        company.mail.is(unread(&[("T-0002", 4)]))
    });
    assert_eq!(
        (read.keys(), read.gone),
        (vec![], vec![Key::Mail(task("T-0001"))])
    );
}

/// Breaks: send the other asks with one that moved; keep one that is answered; or take the two members who owe the answer
/// to one message for one.
#[test]
fn an_ask_that_moves_comes_alone_and_goes_once_it_is_answered() {
    let ask = |n, to: &str| Key::Ask(message(n), to.parse().expect("a name"));
    let company = Company::of(&[]);
    let first = [
        (1, "bo", Waiting::Waiting),
        (1, "cy", Waiting::Waiting),
        (2, "bo", Waiting::Waiting),
    ];
    company.messages.is(Ok(asked(&first)));
    let parked = company.news(Part::Store, |company| {
        let now = [first[0], (1, "cy", Waiting::Parked), first[2]];
        company.messages.is(Ok(asked(&now)));
    });
    assert_eq!((parked.keys(), parked.gone), (vec![ask(1, "cy")], vec![]));

    let answered = company.news(Part::Store, |company| {
        company.messages.is(Ok(asked(&[first[0]])))
    });
    assert_eq!(
        (answered.keys(), answered.gone),
        (vec![], vec![ask(1, "cy"), ask(2, "bo")])
    );
}

/// Break: keep both entries of one name, and each look finds the one or the other changed.
#[test]
fn two_members_of_one_name_owe_one_answer_without_a_change_at_each_look() {
    let company = Company::of(&[]);
    let both = [(1, "bo", Waiting::Waiting), (1, "bo", Waiting::Parked)];
    company.messages.is(Ok(asked(&both)));
    let first = company.page.each(None, &[Topic::Mail]);
    assert_eq!(first.topics[&Topic::Mail].set.len(), 1);
    let again = company.page.each(Some(&first.held), &[Topic::Mail]);
    assert_eq!(again.topics, [].into());
}

/// Breaks: leave out a part, and what it changed shows only once another one moves; send the other items with one; or keep
/// one that is off the list.
#[test]
fn each_part_the_waiting_list_comes_from_ends_a_wait_and_the_item_comes_alone() {
    let holds = |items: &[(u32, &str)]| {
        let records = items
            .iter()
            .map(|(n, what)| item(*n, what).into())
            .collect();
        Ok(Waits::open().waits_with(records, None))
    };
    for part in [Part::Store, Part::Buttons, Part::Conflicts, Part::Answers] {
        let company = Company::of(&[]);
        company
            .waits
            .is(holds(&[(1, "Pick a name"), (2, "Pick a day")]));
        let other = company.news(part, |company| {
            company
                .waits
                .is(holds(&[(1, "Pick a name"), (2, "Pick a shop")]));
        });
        assert_eq!(
            (other.keys(), other.gone),
            (vec![Key::Item(2)], vec![]),
            "{part:?}"
        );
        let off = company.news(part, |company| {
            company.waits.is(holds(&[(1, "Pick a name")]))
        });
        assert_eq!(
            (off.keys(), off.gone),
            (vec![Key::Waits], vec![Key::Item(2)]),
            "{part:?}"
        );
    }
}

/// Break: hear the parts alone, and an item that the manager adds shows only once a task changes.
#[test]
fn an_item_added_to_the_list_ends_a_wait() {
    let company = Company::of(&[]);
    let first = company.page.since(None);
    let list = Waits::open();
    company.waits.is(Ok(
        list.waits_with(vec![item(1, "Pick a name").into()], None)
    ));
    let room = &company.page.desk.said.mail.room;
    room.add(vec![Record::Awaited(question())])
        .expect("a question");
    assert_eq!(
        company.page.since(Some(&first.held)).keys(),
        [Key::Waits, Key::Item(1)]
    );
}

/// Break: wait for a move alone, and an item whose time has come stays among those put off.
#[test]
fn an_item_put_off_comes_back_though_nothing_moves() {
    let holds = |records: Vec<Record>| Ok(Waits::open().waits_with(records, None));
    let company = Company::of(&[]);
    company.waits.is(holds(vec![
        item(1, "Pick a name").into(),
        later(1, Some(NOW + 60)),
    ]));
    let until = Timestamp::from(at(NOW + 60));
    company
        .page
        .clock
        .set(until - SignedDuration::from_millis(200));
    let first = company.page.since(None);
    let head = |changes: &Heard| {
        changes.set.iter().find_map(|entry| match entry {
            Entry::Waits(head) => Some((head.items.clone(), head.later.len())),
            _ => None,
        })
    };
    assert_eq!(head(&first), Some((vec![], 1)));

    company.waits.is(holds(vec![item(1, "Pick a name").into()]));
    let back = company.page.since(Some(&first.held));
    assert_eq!(
        (back.keys(), head(&back)),
        (vec![Key::Waits], Some((vec![1], 0)))
    );
}

/// Break: send what goes of every kind once one changes.
#[test]
fn a_look_at_the_disk_sends_the_kinds_that_changed() {
    let kind = |kind, bytes| ShownKind {
        kind,
        name: "Things".to_owned(),
        ticked: true,
        up_to: false,
        bytes,
        things: 1,
        mark: Mark::of(&bytes).expect("a mark"),
        goes: Vec::new(),
        stays: Vec::new(),
    };
    let found = |builds, images| {
        Ok(DiskStands {
            kinds: vec![
                kind(KindName::Builds, builds),
                kind(KindName::Images, images),
            ],
            ..no_disk()
        })
    };
    let company = Company::of(&[]);
    company.disk.is(found(1, 5));
    let looked = company.news(Part::Disk, |company| company.disk.is(found(2, 5)));
    assert_eq!(
        (looked.keys(), looked.gone),
        (vec![Key::DiskKind(KindName::Builds)], vec![])
    );
}

/// Break: go by every message, and the table is worked out anew for each; go by the questions alone, and a row keeps its
/// old count of comments not read.
#[test]
fn the_table_goes_by_the_questions_and_the_owner_s_words() {
    let company = Company::of(&[]);
    let mail = &company.page.desk.said.mail;
    let moved = || {
        mail.room
            .read(|mailroom| company.work.moved(&mail.room, mailroom))
    };
    let before = moved();
    mail.room
        .add(vec![Record::Awaited(question())])
        .expect("an item");
    assert_eq!(moved(), before);
    let said = &company.page.desk.said;
    said.asks(Awaited { n: 2, ..question() });
    let asked = moved();
    assert_ne!(asked, before);
    let comment = "M-0001".parse().expect("an id");
    said.answer("W-0001".parse().expect("a word"), comment, "Done.");
    assert_ne!(moved(), asked);
}

/// The open tasks, and whom each read of them is counted for.
struct Counted {
    tasks: <TasksRoute as Route>::Answer,
    costs: Mutex<Vec<String>>,
}

impl Serves for Counted {
    type Route = TasksRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<<TasksRoute as Route>::Answer, Refusal> {
        self.costs
            .lock()
            .expect("the parts")
            .push(Costs::here().to_string());
        Ok(self.tasks.clone())
    }
}

impl ReadsAhead for Counted {
    fn read_ahead(&self) {}
}

/// The switches, and a word each time they are read ahead.
struct Ahead {
    switches: Arc<Kept<SwitchesRoute>>,
    began: mpsc::Sender<()>,
}

impl Source for Ahead {
    fn topic(&self) -> Topic {
        self.switches.topic()
    }

    fn moved(&self, room: &Room, mailroom: &Mailroom) -> Moved {
        self.switches.moved(room, mailroom)
    }

    fn begin(&self) {
        self.began.send(()).expect("the test listens");
    }

    fn tell(&self) -> Result<Told, Refusal> {
        self.switches.tell()
    }
}

/// After a start the messages take a while to open. Breaks: read nothing of a topic before they are open; read ahead at
/// each ask; or read ahead what nobody asked for.
#[test]
fn a_topic_is_read_ahead_once_while_the_messages_are_still_opened() {
    let folder = tempfile::tempdir().expect("a folder");
    let history = History {
        tasks: "0f1e2d".into(),
        log: Vec::new(),
    };
    let mailroom = Mailroom::start(&folder.path().join("messages"), &history, at(0));
    let room = Arc::new(Room::opening());
    let (began, begins) = mpsc::channel();
    let source = Ahead {
        switches: Kept::of(Switches {
            stopped: None,
            quiet: None,
        }),
        began,
    };
    let clock = Arc::new(Hands::at(at(0).into()));
    let streams = Streams::of(vec![Arc::new(source)], Arc::clone(&room), clock);
    let asks = |topic| Stream {
        known: None,
        topics: [topic].into(),
        poll: Duration::ZERO,
        anew: false,
    };
    let answer = thread::scope(|scope| {
        let first = scope.spawn(|| streams.serve(asks(Topic::Switches)));
        let ahead = begins.recv_timeout(Duration::from_secs(20));
        // Opened in any case: the ask waits for it.
        room.open(mailroom.expect("a start"));
        ahead.expect("read ahead before the messages are open");
        first.join().expect("the ask")
    });
    assert!(answer.expect("an answer").topics[&Topic::Switches].whole);
    for topic in [Topic::Switches, Topic::Table] {
        streams.serve(asks(topic)).expect("an answer");
    }
    assert!(begins.try_recv().is_err(), "read ahead again");
}

/// `co costs` shows it there. Break: read the open tasks on a thread that names no part.
#[test]
fn the_reads_beside_the_table_cost_the_route_that_asks() {
    let desk = Desk::open(BEGAN);
    let open = Arc::new(Counted {
        tasks: desk.said.page.tasks().serve(()).expect("the tasks"),
        costs: Mutex::default(),
    });
    let work = OpenWork {
        table: Arc::new(desk.work_table(Err(UNTOLD))),
        open: Arc::clone(&open),
    };
    Costs::route(StreamRoute::NAME)
        .does(|| work.tell())
        .expect("the open work");
    assert_eq!(
        *open.costs.lock().expect("the parts"),
        ["route page.stream"]
    );
}

/// The lists the page shows beside the table, each a topic of its own.
struct Lists {
    page: Page,
    switches: Arc<Kept<SwitchesRoute>>,
    notes: Arc<Kept<NotesRoute>>,
    gripes: Arc<Kept<GripesRoute>>,
    wishes: Arc<Kept<WishesRoute>>,
    roles: Arc<Kept<RolesRoute>>,
}

const LISTS: [Topic; 5] = [
    Topic::Switches,
    Topic::Notes,
    Topic::Gripes,
    Topic::Wishes,
    Topic::Roles,
];

impl Lists {
    /// Nothing switched, and the gripes `griped`; the other lists empty.
    fn of(griped: Vec<ShownGripe>) -> Lists {
        let switches = Kept::of(Switches {
            stopped: None,
            quiet: None,
        });
        let notes = Kept::of(Learned {
            notes: Vec::new(),
            waiting: 0,
            unread: 0,
        });
        let gripes = Kept::of(Griped { gripes: griped });
        let wishes = Kept::of(Wishes {
            wishes: Vec::new(),
            unread: 0,
        });
        let roles = Kept::of(Setups {
            roles: Vec::new(),
            unread: 0,
        });
        let sources: Vec<Arc<dyn Source>> = vec![
            switches.clone(),
            notes.clone(),
            gripes.clone(),
            wishes.clone(),
            roles.clone(),
        ];
        Lists {
            page: Page::telling(sources, Desk::open(BEGAN)),
            switches,
            notes,
            gripes,
            wishes,
            roles,
        }
    }

    /// What a caller of all lists that holds `held` hears once `part` moved.
    fn after(&self, held: &Held, part: Part) -> Heard {
        self.page.desk.said.mail.room.moved(part);
        self.next(held)
    }

    /// What such a caller hears next.
    fn next(&self, held: &Held) -> Heard {
        self.page
            .asks(Some(held), &LISTS, StreamRoute::POLL)
            .expect("the changes")
    }
}

fn gripe(n: u32, text: &Line) -> ShownGripe {
    ShownGripe {
        id: format!("G-{n:04}").parse().expect("a gripe's id"),
        text: text.clone(),
        times: 1,
        by: vec!["ada".parse().expect("a name")],
        lost: Minutes(5),
        since: at(n),
        stands: Stands::Open,
    }
}

/// Each list beside the table comes whole at first, then each change of it alone. Breaks: leave a list out of the
/// stream; send a whole list again for one gripe; or send a list that its part did not change.
#[test]
fn each_list_beside_the_table_sends_what_changed_alone() {
    let screen = Waits::open().days.screens.screen().expect("the judge");
    let text = Line::of("The queue of runs is long", &screen, &[]).expect("a line");
    let lists = Lists::of(vec![gripe(1, &text), gripe(2, &text)]);
    let first = lists
        .page
        .asks(None, &LISTS, Duration::ZERO)
        .expect("the whole");
    let gripes = |ns: &[u32]| {
        ns.iter()
            .map(|n| Key::Gripe(format!("G-{n:04}").parse().expect("a gripe's id")))
            .collect::<Vec<_>>()
    };
    assert!(first.whole);
    for key in [
        Key::Switches,
        Key::Notes,
        Key::Gripes,
        Key::Wishes,
        Key::Roles,
    ]
    .into_iter()
    .chain(gripes(&[1, 2]))
    {
        assert!(first.keys().contains(&key), "{key:?}");
    }

    lists.switches.is(Ok(Switches {
        stopped: Some(at(3)),
        quiet: None,
    }));
    let stopped = lists.after(&first.held, Part::Store);
    assert_eq!(stopped.keys(), [Key::Switches]);

    let mut named = gripe(2, &text);
    named.times = 2;
    lists.gripes.is(Ok(Griped {
        gripes: vec![gripe(1, &text), named],
    }));
    let griped = lists.after(&stopped.held, Part::Store);
    assert_eq!(griped.keys(), gripes(&[2]));

    lists.notes.is(Ok(Learned {
        notes: Vec::new(),
        waiting: 1,
        unread: 0,
    }));
    lists.wishes.is(Ok(Wishes {
        wishes: Vec::new(),
        unread: 1,
    }));
    // Each list is worked out by itself, so an answer may bring one of the two before the other.
    let mut stored = lists.after(&griped.held, Part::Store);
    let mut came = stored.keys();
    if came.len() == 1 {
        stored = lists.next(&stored.held);
        came.extend(stored.keys());
    }
    came.sort();
    assert_eq!(came, [Key::Notes, Key::Wishes]);

    lists.roles.is(Ok(Setups {
        roles: Vec::new(),
        unread: 1,
    }));
    let staffed = lists.after(&stored.held, Part::Staff);
    assert_eq!(staffed.keys(), [Key::Roles]);
}

fn said(n: u32, second: u32) -> Message {
    Message {
        id: message(n),
        at: at(second),
        from: "ada".parse().expect("a name"),
        to: vec!["bo".parse().expect("a name")],
        kind: Sort::Ask,
        re: None,
        task: None,
    }
}

/// The messages of the last half hour and the tasks' last minute come each once, and go as they leave their window
/// though nothing else moves. Breaks: send a message or an event again with the next one; keep one that left its
/// window; send the day for a change the tasks did not make; or keep the old name of a renamed member.
#[test]
fn messages_and_events_come_once_and_go_with_their_window() {
    let clock = Hands::at(at(10).into());
    let messages = Kept::of(Moves {
        asks: Vec::new(),
        messages: vec![said(1, 10)],
        more: false,
    });
    let happened = Happened {
        at: at(10),
        task: "T-0001".parse().expect("a task"),
        by: None,
        did: Did::Created,
    };
    let days = Kept::of(Day {
        events: vec![happened.clone(), happened.clone()],
        titles: Default::default(),
        next: None,
        unread: 0,
    });
    let sources: Vec<Arc<dyn Source>> = vec![
        Arc::new(Lately {
            messages: messages.clone(),
            clock: Arc::new(clock.clone()),
        }),
        Arc::new(RecentDay {
            days: days.clone(),
            clock: Arc::new(clock.clone()),
        }),
    ];
    let page = Page::telling(sources, Desk::open(BEGAN));
    let topics = [Topic::Messages, Topic::Day];
    let first = page.asks(None, &topics, Duration::ZERO).expect("the whole");
    let task = || "T-0001".parse().expect("a task");
    assert_eq!(
        first.keys(),
        [
            Key::Messages,
            Key::Message(message(1)),
            Key::Day,
            Key::Happened(task(), at(10), 0),
            Key::Happened(task(), at(10), 1),
        ]
    );

    days.is(Ok(Day {
        events: vec![happened.clone(), happened],
        titles: Default::default(),
        next: None,
        unread: 0,
    }));
    page.desk.said.mail.room.moved(Part::Store);
    let quiet = Heard::from(page.each(Some(&first.held), &topics));
    assert_eq!(quiet.keys(), []);

    messages.is(Ok(Moves {
        asks: Vec::new(),
        messages: vec![Message {
            from: "ada-lovelace".parse().expect("a name"),
            ..said(1, 10)
        }],
        more: false,
    }));
    page.desk.said.mail.room.moved(Part::Staff);
    let renamed = Heard::from(page.each(Some(&first.held), &topics));
    assert_eq!(renamed.keys(), [Key::Message(message(1))]);

    messages.is(Ok(Moves {
        asks: Vec::new(),
        messages: Vec::new(),
        more: false,
    }));
    // Out of the window once its last second is over.
    let out = at(10) + Lately::<Kept<TrafficRoute>>::WINDOW + Duration::from_secs(1);
    clock.set(out.into());
    let left = Heard::from(page.each(Some(&first.held), &topics));
    assert_eq!(left.gone, [Key::Message(message(1))]);
}

/// The messages between members as `msg.traffic` keeps them: those at `since` or later.
struct MessagesSince(Vec<Message>);

impl Serves for MessagesSince {
    type Route = TrafficRoute;
    type Error = Refusal;

    fn serve(&self, start: Start) -> Result<Moves, Refusal> {
        let Start::MessagesSince(since) = start else {
            return Err(Refusal::new("only the messages since a moment"));
        };
        let messages = self.0.iter().filter(|message| message.at >= since);
        Ok(Moves {
            asks: Vec::new(),
            messages: messages.cloned().collect(),
            more: false,
        })
    }
}

/// The tasks' events as `page.day` keeps them: those at `since` or later.
struct EventsSince(Vec<Happened>);

impl Serves for EventsSince {
    type Route = DayRoute;
    type Error = Refusal;

    fn serve(&self, ask: DayAsk) -> Result<Day, Refusal> {
        let since = ask
            .since
            .ok_or_else(|| Refusal::new("only the events since a moment"))?;
        let events = self.0.iter().filter(|event| event.at >= since);
        Ok(Day {
            events: events.cloned().collect(),
            titles: Default::default(),
            next: None,
            unread: 0,
        })
    }
}

/// A window is due again once its oldest entry left the answer, which keeps it for the whole second at the window's end,
/// since its moments are to the second. Breaks: be due at the oldest entry's moment and the window alone, so that the
/// topic is worked out anew at each rest of that second.
#[test]
fn a_window_is_due_again_once_its_oldest_entry_left_the_answer() {
    let clock = Hands::at(at(10).into());
    let happened = Happened {
        at: at(10),
        task: "T-0001".parse().expect("a task"),
        by: None,
        did: Did::Created,
    };
    let lately = Lately {
        messages: Arc::new(MessagesSince(vec![said(1, 10)])),
        clock: Arc::new(clock.clone()),
    };
    let day = RecentDay {
        days: Arc::new(EventsSince(vec![happened])),
        clock: Arc::new(clock.clone()),
    };
    let windows: [(&dyn Source, Duration); 2] = [
        (&lately, Lately::<MessagesSince>::WINDOW),
        (&day, RecentDay::<EventsSince>::WINDOW),
    ];
    for (source, window) in windows {
        clock.set(at(10).into());
        let next = source.tell().expect("the window").next.expect("due again");
        let edge = Timestamp::from(at(10) + window)
            .checked_add(SignedDuration::from_millis(500))
            .expect("a moment");
        clock.set(edge);
        let told = source.tell().expect("the window");
        assert_eq!(
            told.entries.len(),
            2,
            "the oldest stays: {:?}",
            source.topic()
        );
        assert!(
            Timestamp::from(next) > edge,
            "{:?} is due at {next}",
            source.topic()
        );
        clock.set(next.into());
        let told = source.tell().expect("the window");
        assert_eq!(
            told.entries.len(),
            1,
            "the oldest left: {:?}",
            source.topic()
        );
    }
}
