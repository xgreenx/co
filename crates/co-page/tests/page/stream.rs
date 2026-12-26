//! `page.stream`: the whole state at first, then each change alone, and nothing that the page hides.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use co_core::daemon::{Route, Serves};
use co_core::{At, Presence, Refusal, RowCancelled};
use co_ledger::stages::Stages;
use co_messages::messages::room::Part;
use co_messages::word::Word;
use co_page::members::{Crew, Member, MembersRoute};
use co_page::stream::{Changes, Entry, Held, Key, Source, Stream, StreamRoute, Streams, Topic};
use co_page::table::TableRoute;
use co_store::Stage;

use co_fixtures::tasks::linked;

use crate::day::{HIDDEN, at};
use crate::mail::Desk;
use crate::table::{plan, standing};
use crate::talk::task;

const BEGAN: &str = "2026-01-01T00:00:00Z";
const UNTOLD: &str = "GitHub is still being read";

/// The route over a company whose plan the test writes.
struct Page {
    desk: Desk,
    streams: Streams,
}

impl Page {
    /// T-0001 has `rows`, which stand at `stages`.
    fn open(rows: &[&str], stages: Result<Stages, &'static str>) -> Page {
        let desk = Desk::open(BEGAN);
        desk.said.page.write("T-0001", "plan.md", &plan(rows));
        let table = Arc::new(desk.work_table(stages));
        Page {
            streams: Streams::of(vec![table], Arc::clone(&desk.said.mail.room), at(0)),
            desk,
        }
    }

    /// The plan of T-0001 has `rows` now, and the daemon heard it.
    fn write(&self, rows: &[&str]) {
        self.desk.said.page.write("T-0001", "plan.md", &plan(rows));
        self.desk.said.mail.room.moved(Part::Store);
    }

    fn ask(&self, known: Option<&Held>, poll: Duration) -> Result<Changes, String> {
        self.asks(known, None, poll)
    }

    /// What a caller of `topics` hears, all where it names none.
    fn asks(&self, known: Option<&Held>, topics: Option<&[Topic]>, poll: Duration) -> Result<Changes, String> {
        let answer = self.streams.serve(Stream {
            known: known.cloned(),
            topics: topics.map(|topics| topics.iter().copied().collect()),
            poll,
        });
        answer.map_err(|refusal| refusal.to_string())
    }

    fn since(&self, known: Option<&Held>) -> Changes {
        self.ask(known, StreamRoute::POLL).expect("the changes")
    }
}

fn row(name: &str) -> Key {
    Key::Row(format!("T-0001/{name}").parse().expect("a key"))
}

fn keys(changes: &Changes) -> Vec<Key> {
    changes.set.iter().map(Entry::key).collect()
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
        keys(&first),
        [Key::Table, Key::Order, epic("T-0001"), row("Menu"), row("Oven")]
    );

    page.write(&[menu, "Oven | dev-1 | any | 8 | | | | open"]);
    let next = page.since(Some(&first.held));
    assert_eq!(
        (next.whole, keys(&next), &next.gone[..]),
        (false, vec![row("Oven")], &[][..])
    );
    let [Entry::Row(oven)] = &next.set[..] else {
        panic!("one row: {:?}", next.set)
    };
    assert_eq!(oven.points.map(u8::from), Some(8));

    let still = page.ask(Some(&next.held), Duration::ZERO).expect("an answer");
    assert_eq!(
        (still.held, still.whole, still.set, still.gone),
        (next.held, false, vec![], vec![])
    );
}

/// Breaks: send each row whose place moved; or keep one that is done.
#[test]
fn a_row_that_is_done_goes_and_only_the_orders_move() {
    let [menu, oven, lamp] = ["Menu", "Oven", "Lamp"].map(|name| format!("{name} | dev-1 | any | 3 | | | | open"));
    let page = Page::open(&[&menu, &oven, &lamp], Err(UNTOLD));
    let first = page.since(None);

    page.write(&["Menu | dev-1 | any | 3 | | | | done", &oven, &lamp]);
    let next = page.since(Some(&first.held));

    assert_eq!(keys(&next), [Key::Order, Key::Epic(task("T-0001"))]);
    assert_eq!(next.gone, [row("Menu")]);
    let rows = ["T-0001/Oven", "T-0001/Lamp"].map(|key| Some(key.parse().expect("a key")));
    let [Entry::Order(order), Entry::Epic(epic)] = &next.set[..] else {
        panic!("two orders: {:?}", next.set)
    };
    assert_eq!((&order[..], &epic.rows[..]), (&rows[..], &rows[..]));
}

/// Breaks: answer the last change alone; name an entry as gone that came back; or take the number of a daemon that ran
/// before for one of this.
#[test]
fn whoever_was_away_gets_all_it_missed_and_from_another_daemon_the_whole() {
    let open = |name: &str, points: u8| format!("{name} | dev-1 | any | {points} | | | | open");
    let page = Page::open(&[&open("Menu", 1), &open("Oven", 1), &open("Lamp", 1)], Err(UNTOLD));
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
    assert_eq!(keys(&missed), [Key::Order, epic, row("Menu"), row("Oven")]);
    assert_eq!((missed.whole, &missed.gone[..]), (false, &[row("Lamp")][..]));

    let earlier = Held {
        started: at(1),
        ..first.held
    };
    let whole = page.since(Some(&earlier));
    assert_eq!((whole.whole, whole.set.len(), whole.gone), (true, 5, vec![]));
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
    assert_eq!((far.whole, far.set.len(), far.gone.len()), (true, 4, 0));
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
        self.answer.lock().expect("the answer").clone().map_err(Refusal::new)
    }
}

/// The table and the staff, each as the test sets it.
struct Company {
    page: Page,
    table: Arc<Kept<TableRoute>>,
    staff: Arc<Kept<MembersRoute>>,
}

impl Company {
    /// An empty table, and `members` on the staff.
    fn of(members: &[&str]) -> Company {
        let desk = Desk::open(BEGAN);
        let table = Kept::of(desk.work_table(Err(UNTOLD)).serve(()).expect("a table"));
        let staff = Kept::of(crew(members));
        let sources: Vec<Arc<dyn Source>> = vec![table.clone(), staff.clone()];
        let streams = Streams::of(sources, Arc::clone(&desk.said.mail.room), at(0));
        Company {
            page: Page { desk, streams },
            table,
            staff,
        }
    }

    fn moved(&self, part: Part) {
        self.page.desk.said.mail.room.moved(part);
    }
}

/// `members`, each at work.
fn crew(members: &[&str]) -> Crew {
    let member = |name: &&str| Member {
        name: name.parse().expect("a name"),
        role: None,
        state: Presence::Working,
        since: None,
        stands: None,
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
            Part::Served,
            Part::Line,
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
                    assert_eq!(keys(&waiting.join().expect("an answer")), [Key::Table], "{part:?}");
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
        at: at(90),
    };
    let rows = [
        "Lamp of T-0008 | dev-1 | any | 8 | A lamp. | | | open",
        "Till | dev-1 | any | 5 | You pay by card. | | | open",
        "Door of T-0008 | dev-1 | any | 2 | A door. | | | dropped",
        "Menu | dev-1 | T-0008 | 3 | As in T-0008. | | | open",
    ];
    let page = Page::open(&rows, Ok(stages));
    page.desk.said.page.log("T-0008", 2, "local_dev", linked(HIDDEN));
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
    page.desk.said.page.log("T-0001", 60, "owner", cancelled.into());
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
    ] = &first.set[..]
    else {
        panic!("{:?}", first.set)
    };
    let place = [None, Some("T-0001/Till".parse().expect("a key"))];
    assert_eq!((&order[..], &epic.rows[..]), (&place[..], &place[..]));
    assert_eq!(
        (till.said.comments, &till.next, &till.requests[..]),
        (0, &None, &[][..])
    );
    assert_eq!((head.hidden, &epic.facts.cancelled[..]), (3, &[][..]));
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
        topics: Some([Topic::Table, Topic::Staff].into()),
        poll: Duration::ZERO,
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
                assert!(keys(&first).contains(&Key::Staff) && keys(&first).contains(&member("ada")));
                let held = thread::scope(|scope| {
                    let waiting = scope.spawn(|| page.since(Some(&first.held)));
                    let mut now = crew(&["ada", "bo"]);
                    now.members[1].state = Presence::Idle;
                    company.staff.is(Ok(now));
                    company.moved(part);
                    let next = waiting.join().expect("an answer");
                    assert_eq!((keys(&next), next.whole), (vec![member("bo")], false), "{part:?}");
                    next.held
                });
                company.staff.is(Ok(crew(&["ada"])));
                company.moved(part);
                let left = page.since(Some(&held));
                assert_eq!((keys(&left), left.gone), (vec![Key::Staff], vec![member("bo")]));
            });
        }
    });
}

/// Breaks: work out a topic that nobody asked for, or one of which nothing moved; or wake a caller for what it did not ask.
#[test]
fn a_topic_is_worked_out_once_it_moved_and_only_for_those_who_ask() {
    let company = Company::of(&["ada"]);
    let table = Some(&[Topic::Table][..]);
    let first = company.page.asks(None, table, Duration::ZERO).expect("the table");
    assert!(keys(&first).iter().all(|key| *key != Key::Staff));
    assert_eq!((company.table.asked(), company.staff.asked()), (1, 0));

    let all = company.page.since(None);
    assert_eq!((company.table.asked(), company.staff.asked()), (1, 1));
    company.staff.is(Ok(crew(&["ada", "bo"])));
    company.moved(Part::Staff);
    assert!(keys(&company.page.since(Some(&all.held))).contains(&member("bo")));
    assert_eq!((company.table.asked(), company.staff.asked()), (1, 2));

    let still = company
        .page
        .asks(Some(&first.held), table, Duration::ZERO)
        .expect("an answer");
    assert_eq!((still.whole, still.set, still.gone), (false, vec![], vec![]));
    assert!(still.held.change > first.held.change, "it holds the present state");
}

/// Break: take the state of one topic for that of others, and what was there before is never sent.
#[test]
fn whoever_asks_for_other_topics_gets_the_whole_of_those() {
    let company = Company::of(&["ada"]);
    let ask = |known: Option<&Held>, topics: &[Topic]| {
        let answer = company.page.asks(known, Some(topics), Duration::ZERO);
        answer.expect("an answer")
    };
    let table = ask(None, &[Topic::Table]);
    let both = ask(Some(&table.held), &[Topic::Table, Topic::Staff]);
    assert!(both.whole && keys(&both).contains(&Key::Table) && keys(&both).contains(&Key::Staff));
    let staff = ask(Some(&both.held), &[Topic::Staff]);
    assert_eq!((keys(&staff), staff.whole), (vec![Key::Staff, member("ada")], true));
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
    let of_staff = |changes: &Changes| -> Vec<Key> {
        let staff = |key: &Key| matches!(key, Key::Staff | Key::Member(_) | Key::Unread(_));
        keys(changes).into_iter().filter(staff).collect()
    };
    assert_eq!(of_staff(&first), vec![unread.clone()]);
    assert!(keys(&first).contains(&Key::Table));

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
    assert_eq!((keys(&lost), lost.gone), (vec![unread], vec![]), "what was read stays");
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
    assert!(!keys(&next).contains(&member("ada")) && keys(&next).contains(&Key::Unread(Topic::Staff)));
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
        seen.extend(keys(&next));
        held = next.held;
    }
    assert_eq!(seen, [Key::Staff, member("di")], "the changes come as one");
}
