//! What the owner's words change in a task's log, each once, and what takes them back.

use std::{
    collections::BTreeSet,
    fs,
    num::NonZeroUsize,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    At,
    Body,
    MemberName,
    Moved,
    Orbit,
    Paused,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    Resumed,
    RowCancelled,
    RowMoved,
    StaffLimits,
    System,
    TakeSaid,
    Taken,
    TaskId,
    WordId,
    company::OWNER,
};
use co_fixtures::{
    assert_alike,
    settings::settings,
    store::git,
    tasks::{
        AT,
        Stopped,
        TaskFolder,
        session,
        step,
    },
};
use co_messages::{
    awaited::Item,
    envelope::SentTo,
    files::Sum,
    messages::{
        mailroom::{
            History,
            Mailroom,
            Runners,
        },
        record::{
            Awaited,
            AwaitedDone,
            Ending,
            Record,
        },
        room::Room,
    },
    msg::decisions::LogEnd,
    word::{
        Applied,
        Changes,
        Company,
        NotChanged,
        NotSaid,
        Said,
        Word,
        Words,
        WorkNotices,
    },
};
use co_store::{
    Plan,
    log::LogRow as _,
    order::{
        Base,
        Change as Order,
        Orders,
        Placed,
        Stamp,
        Subtask,
    },
    roster::{
        CLAUDE,
        Change,
        FOLDER,
        Roster,
    },
    store::{
        Store,
        StoreError,
        Writers,
    },
    task::{
        Step,
        Task,
        TaskFile,
        Tasks as _,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::word::Press;

/// A company where every task is open, with the owner's list and nothing else.
struct Open(Arc<Room>);

impl Company for Open {
    fn item(&self, n: u32) -> Option<Item> {
        self.0
            .read(|mailroom| mailroom.items().find(|item| item.n == n))
    }

    fn member(&self, _: &MemberName) -> Result<bool, Refusal> {
        Ok(true)
    }

    fn role(&self, _: &MemberName) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn open(&self, _: &TaskId) -> Result<bool, Refusal> {
        Ok(true)
    }

    fn known(&self, _: &TaskId) -> Result<bool, Refusal> {
        Ok(true)
    }

    fn files(&self) -> Result<BTreeSet<Sum>, Refusal> {
        Ok(self.0.read(|mailroom| mailroom.files().clone()))
    }
}

/// A staffed task and the owner's words about it.
struct Desk {
    tasks: TaskFolder,
    task: TaskId,
    words: Words,
    room: Arc<Room>,
    _log: TempDir,
}

impl Desk {
    fn open() -> Desk {
        let tasks = TaskFolder::open();
        let task = tasks.staffed().id.parse().expect("a task's id");
        let log = tempfile::tempdir().expect("a folder");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let start = AT.parse::<Timestamp>().expect("a moment");
        let mailroom =
            Mailroom::start(&log.path().join("messages"), &history, start.into())
                .expect("a mailroom");
        let room = Arc::new(Room::of(mailroom));
        Desk {
            tasks,
            task,
            words: Words::open(
                log.path(),
                Arc::new(Open(Arc::clone(&room))),
                settings(StaffLimits::default()),
                Arc::new(Stopped),
            ),
            room,
            _log: log,
        }
    }

    /// Says `word` with the form `form` and changes what it says.
    fn press(&self, form: u8, word: Word) -> Result<Task, NotChanged> {
        self.apply(&self.words.press("this Mac, Safari", form, word)?)
    }

    fn apply(&self, said: &Said) -> Result<Task, NotChanged> {
        match self.applied(said)? {
            Applied::Task(task) | Applied::Row { task, .. } => Ok(*task),
            other => panic!("a word about a task: {other:?}"),
        }
    }

    /// Says `word` about the builds with the form `form`; whether they go slowly then.
    fn builds(&self, form: u8, word: Word) -> Result<bool, NotChanged> {
        match self.applied(&self.words.press("this Mac, Safari", form, word)?)? {
            Applied::Builds { slow } => Ok(slow),
            other => panic!("a word about the builds: {other:?}"),
        }
    }

    /// Appends `record` to the messages log.
    fn logs(&self, record: Record) {
        let logged = self
            .room
            .append(|_| Ok::<_, Refusal>((vec![record], ())), |_, ()| ());
        logged.unwrap_or_else(|_| panic!("a record in the log"));
    }

    /// Says `word` about item 1 of the list with the form `form`; the item then.
    fn listed(&self, form: u8, word: Word) -> Result<Item, NotChanged> {
        match self.applied(&self.words.press("this Mac, Safari", form, word)?)? {
            Applied::Item(item) => Ok(*item),
            other => panic!("a word about an item: {other:?}"),
        }
    }

    /// What the watcher told the manager, in the order sent.
    fn told(&self) -> Vec<String> {
        self.room.read(|mailroom| {
            let unread = mailroom.inbox("local_manager").unread();
            unread.into_iter().map(|sent| sent.text.clone()).collect()
        })
    }

    fn applied(&self, said: &Said) -> Result<Applied, NotChanged> {
        self.applied_in(self.tasks.store(), said)
    }

    fn applied_in(&self, store: &Store, said: &Said) -> Result<Applied, NotChanged> {
        let changes = Changes {
            store,
            settings: settings(StaffLimits::default()).now(),
            room: &self.room,
            words: &self.words,
        };
        changes.apply(said)
    }

    /// Has the chats of `runs` run the rows beside them, and no other one run any: each a row and its member's key. All
    /// but the lead are workers. One who stands at a row behind another is still on it, though the owner gave it to that one.
    fn runs(&self, runs: &[(&str, &str)]) {
        let mut runners = Runners::default();
        for key in ["developer", "peer"] {
            runners.is_worker(format!("local_{key}"));
        }
        for (n, (row, key)) in runs.iter().enumerate() {
            let work = format!("developer/work/{}/{row}", self.task);
            let (work, member) =
                (work.parse().expect("an action"), format!("local_{key}"));
            match runs[..n].iter().any(|(had, _)| had == row) {
                true => runners.leaves(work, member),
                false => runners.runs(work, member),
            }
        }
        let file = PathBuf::from("staff/events.jsonl");
        self.room.run(runners, Some(LogEnd { file, end: 0 }));
    }

    /// Tells those at work what `said` did: the text, and each row that it lies at and member that got it; none for no notice.
    fn tell(&self, said: &Said) -> Option<(String, Vec<String>)> {
        let notices = WorkNotices {
            room: Arc::clone(&self.room),
            staff: Arc::clone(self.tasks.shared().reading()) as Arc<_>,
            clock: Arc::new(Stopped),
            turn: Mutex::new(()),
        };
        let sent = notices
            .tell(said, &self.applied(said).expect("the change"))
            .expect("the notices");
        let logged = |sent: &SentTo| {
            let line = self
                .room
                .read(|mailroom| mailroom.line(sent.id))
                .expect("a line");
            line.message().expect("a message").text
        };
        let to = sent.iter().flat_map(|sent| {
            let members = sent.to.iter().map(|to| to.session.to_string());
            sent.action.iter().map(ToString::to_string).chain(members)
        });
        let text = logged(sent.first()?);
        assert!(sent.iter().all(|sent| logged(sent) == text), "{sent:?}");
        Some((text, to.collect()))
    }

    /// A lead of the task moves it, by a command.
    fn moved(&self, to: Orbit) {
        self.write("local_team-lead", Moved { to, word: None }.into());
    }

    fn write(&self, writer: &str, body: Body) {
        let written =
            self.tasks
                .append(&self.task.to_string(), &session(writer), body, None);
        written.expect("a line in the log");
    }

    fn stands(&self) -> Task {
        self.tasks
            .store()
            .load(&self.task.to_string())
            .expect("the task")
    }

    fn orbit(&self, to: Orbit) -> Word {
        let task = self.task.clone();
        Word::Orbit { task, to }
    }

    fn row_orbit(&self, row: &str, to: Orbit) -> Word {
        let (task, row) = (self.task.clone(), row.parse().expect("a row's name"));
        Word::RowOrbit { task, row, to }
    }

    fn assign(&self, member: &str, row: &str) -> Word {
        Word::Assign {
            member: member.parse().expect("a member's name"),
            task: self.task.clone(),
            row: Some(row.parse().expect("a row's name")),
        }
    }

    /// Hires `dry-<key>` as `role`.
    fn hire(&self, key: &str, role: &str) {
        let hired = Change::Hired {
            at: AT.parse().expect("a moment"),
            session: format!("local_{key}"),
            name: format!("dry-{key}"),
            role: role.to_owned(),
            harness: CLAUDE.to_owned(),
        };
        let written = self
            .tasks
            .store()
            .write(|write| write.add_rows(std::slice::from_ref(&hired), "hired"));
        written.expect("a line of the staff log");
    }

    /// Does what `said`, a word that puts a member on a row, says.
    fn put(&self, said: &Said) -> Result<Task, NotChanged> {
        match self.applied(said)? {
            Applied::Put(task) => Ok(*task),
            other => panic!("a word about a row's member: {other:?}"),
        }
    }

    /// The plan as its file reads.
    fn plan(&self) -> String {
        let path = self
            .tasks
            .root()
            .join(self.task.to_string())
            .join("plan.md");
        fs::read_to_string(path).expect("a plan")
    }

    /// Writes the plan's rows, each a label, an owner and a state.
    fn plans(&self, rows: &[&str]) {
        let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
        let text = format!("| task | owner | state |\n|---|---|---|\n{rows}");
        let path = self
            .tasks
            .root()
            .join(self.task.to_string())
            .join("plan.md");
        fs::write(path, text).expect("a plan");
    }

    fn pause(&self, on: bool) -> Word {
        let task = self.task.clone();
        Word::Pause { task, on }
    }

    fn free(&self, on: bool) -> Word {
        let task = self.task.clone();
        Word::Free { task, on }
    }
}

/// The take of `row` by the developer `dry-<key>` itself.
fn takes(key: &str, row: &str) -> Body {
    Taken {
        role: "developer".into(),
        member: format!("local_{key}"),
        name: format!("dry-{key}"),
        row: row.into(),
        repos: Vec::new(),
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    }
    .into()
}

fn undo(word: &str) -> Word {
    Word::Undo { word: id(word) }
}

fn id(word: &str) -> WordId {
    word.parse().expect("a word's number")
}

/// Where a change left a task.
trait LeftBy {
    /// Where the owner placed it.
    fn orbit(&self) -> Option<Orbit>;

    /// Who wrote its last event, and what it says.
    fn last_event(&self) -> (&str, &Body);
}

impl LeftBy for Task {
    fn orbit(&self) -> Option<Orbit> {
        self.moved.map(|place| place.orbit)
    }

    fn last_event(&self) -> (&str, &Body) {
        let event = self.events.last().expect("an event");
        (&event.session, &event.body)
    }
}

/// Break: write the line without the word's number, or under a member's name.
#[test]
fn each_word_changes_its_task_under_its_number() {
    let desk = Desk::open();

    let task = desk.press(1, desk.orbit(Orbit::Later)).expect("the move");
    let word = Some(id("W-0001"));
    let to = Orbit::Later;
    assert_alike!(task.last_event(), ("owner", &Moved { to, word }.into()));

    let task = desk.press(2, desk.pause(true)).expect("the pause");
    assert_alike!(
        task.last_event(),
        ("owner", &Paused { word: id("W-0002") }.into())
    );
    assert!(task.pause_refusal().is_some());

    let task = desk
        .press(3, desk.pause(false))
        .expect("the end of the pause");
    assert_alike!(
        task.last_event(),
        ("owner", &Resumed { word: id("W-0003") }.into())
    );
    assert!(task.pause_refusal().is_none());

    let task = desk.press(4, desk.free(false)).expect("the switch");
    assert!(!task.merges_without_owner());
}

/// Once an order is written, a press moves its task or row in it: to an end, or on `next` behind what is wanted now.
/// Breaks: write the task's line alone; write an order again when the same word comes again; or put `next` last.
#[test]
fn a_press_moves_its_task_and_its_row_in_the_orders_that_stand() {
    let desk = Desk::open();
    desk.plans(&["A | dev-1 | open", "B | dev-1 | open", "C | dev-1 | open"]);
    let other: TaskId = desk.tasks.staffed().id.parse().expect("a task's id");
    let written = || Stamp {
        at: "2026-12-17T10:00:00+00:00".parse().expect("a time"),
        by: "local_manager".to_owned(),
        base: Base::default(),
        word: None,
    };
    let row = |name: &str| Subtask {
        task: desk.task.clone(),
        row: name.to_owned(),
    };
    let board = Order::Tasks {
        written: written(),
        keys: vec![desk.task.clone(), other.clone()],
    };
    let rows = Order::Subtasks {
        written: written(),
        of: desk.task.clone(),
        keys: vec![row("A"), row("B"), row("C")],
    };
    let lines = desk
        .tasks
        .store()
        .write(|write| write.add_rows(&[board.clone(), rows.clone()], "order"));
    lines.expect("two orders");

    let later = desk.orbit(Orbit::Later);
    let said = desk
        .words
        .press("this Mac, Safari", 1, later)
        .expect("a word");
    desk.apply(&said).expect("the move");
    desk.apply(&said).expect("the same word again");
    desk.press(2, desk.row_orbit("B", Orbit::Now))
        .expect("the row's move");
    desk.press(3, desk.row_orbit("C", Orbit::Next))
        .expect("the next one's move");

    let store = desk.tasks.store();
    let orders = Orders::of(&**store.reading()).expect("the orders");
    let listing = store.tasks().expect("the tasks");
    let tasks: Vec<TaskId> = orders
        .placed_tasks(listing.iter())
        .into_iter()
        .map(|one| one.key)
        .collect();
    assert_eq!(tasks, [other, desk.task.clone()]);
    let plan = Plan::from(
        store
            .text(&desk.task.to_string(), TaskFile::Plan)
            .expect("the plan")
            .as_str(),
    );
    let placed = orders.placed_rows(&desk.stands(), &desk.task, plan.rows());
    assert_eq!(
        placed.into_iter().map(|one| one.key).collect::<Vec<_>>(),
        [row("B"), row("C"), row("A")]
    );
    let log = store.text_at("order/events.jsonl").expect("the log");
    assert_eq!(log.lines().count(), 5);
}

/// A press puts a task or a row at its place at once, and a form that comes again writes no second line. Breaks: count the
/// place from 0; leave out one of the four words; or write another line for the same word.
#[test]
fn a_press_puts_a_task_and_a_row_at_a_place() {
    let desk = Desk::open();
    desk.plans(&["A | dev-1 | open", "B | dev-1 | open", "C | dev-1 | open"]);
    let other: TaskId = desk.tasks.staffed().id.parse().expect("a task's id");
    let task = desk.task.clone();
    let row = |row: &str| row.parse().expect("a row");
    let at = |place| NonZeroUsize::new(place).expect("a place");
    let none = Base::default();
    let one: Base = "1".parse().expect("a base");
    let words = [
        Word::PlaceTask {
            task: other.clone(),
            at: at(1),
            base: none,
        },
        Word::PlaceRow {
            task: task.clone(),
            row: row("C"),
            at: at(2),
            base: none,
        },
        Word::SetRow {
            task: task.clone(),
            row: row("B"),
            at: at(1),
            base: none,
        },
    ];
    for (form, word) in (1..).zip(words) {
        let said = desk
            .words
            .press("this Mac, Safari", form, word)
            .expect("a word");
        for _ in 0..2 {
            assert_alike!(desk.applied(&said).expect("the order"), Applied::Order);
        }
    }
    let placed = || {
        let store = desk.tasks.store();
        let orders = Orders::of(&**store.reading()).expect("the orders");
        let tasks = orders.placed_tasks(store.tasks().expect("the tasks").iter());
        let plan = store
            .text(&task.to_string(), TaskFile::Plan)
            .expect("the plan");
        let rows = Plan::from(plan.as_str()).rows();
        let own = orders.placed_rows(&desk.stands(), &task, rows.clone());
        let all = orders.placed_all([(&desk.stands(), rows)]);
        let names = |rows: Vec<Placed<Subtask>>| {
            rows.into_iter().map(|one| one.key.row).collect::<Vec<_>>()
        };
        (
            tasks.into_iter().map(|one| one.key).collect::<Vec<_>>(),
            names(own),
            names(all),
        )
    };
    let texts = |rows: [&str; 3]| rows.map(str::to_owned).to_vec();
    let tasks = vec![other, task.clone()];
    assert_eq!(
        placed(),
        (
            tasks.clone(),
            texts(["A", "C", "B"]),
            texts(["B", "A", "C"])
        )
    );

    let back = Word::UnsetRow {
        task: task.clone(),
        row: row("B"),
        base: one,
    };
    let said = desk
        .words
        .press("this Mac, Safari", 4, back)
        .expect("a word");
    desk.applied(&said).expect("the order");
    assert_eq!(
        placed(),
        (tasks, texts(["A", "C", "B"]), texts(["A", "C", "B"]))
    );
    let log = desk
        .tasks
        .store()
        .text_at("order/events.jsonl")
        .expect("the log");
    assert_eq!(log.lines().count(), 4);
}

/// Breaks: write over an order that the owner has not read; put a row that is over; or take back a place that none has.
#[test]
fn a_press_from_an_older_list_and_one_for_a_closed_row_put_nothing() {
    let desk = Desk::open();
    desk.plans(&["A | dev-1 | open", "B | dev-1 | open", "D | dev-1 | done"]);
    let place = |form, name: &str| {
        let word = Word::PlaceRow {
            task: desk.task.clone(),
            row: name.parse().expect("a row"),
            at: NonZeroUsize::MIN,
            base: Base::default(),
        };
        let said = desk
            .words
            .press("this Mac, Safari", form, word)
            .expect("a word");
        desk.applied(&said).map_err(|why| why.to_string())
    };
    let closed = format!("{}/D is no open row", desk.task);
    assert_alike!(place(1, "D"), Err(closed));
    assert_alike!(place(2, "B"), Ok(Applied::Order));
    let old =
        "the order changed since you read it; the list shows it as it is now".to_owned();
    assert_alike!(place(3, "A"), Err(old));
    let unset = Word::UnsetRow {
        task: desk.task.clone(),
        row: "B".parse().expect("a row"),
        base: Base::default(),
    };
    let said = desk
        .words
        .press("this Mac, Safari", 4, unset)
        .expect("a word");
    let refused = desk.applied(&said).map_err(|why| why.to_string());
    assert_alike!(
        refused,
        Err(format!("{}/B has no place of its own", desk.task))
    );
}

/// The daemon can end between the word and its change, so the page sends the form again. Break: change whatever the log
/// says already, and the second try moves the task over the lead's move.
#[test]
fn a_word_changes_its_task_once() {
    let desk = Desk::open();
    let word = desk.orbit(Orbit::Now);
    let said = desk
        .words
        .press("this Mac, Safari", 1, word)
        .expect("a word");
    desk.apply(&said).expect("the move");
    desk.moved(Orbit::Next);

    let task = desk.apply(&said).expect("the same word again");

    assert_eq!(task.orbit(), Some(Orbit::Next));
}

/// The form of a word that wrote no line can come again. Break: drop `not_overtaken`, or compare the words alone.
#[test]
fn a_word_that_comes_again_after_a_newer_change_is_refused() {
    let desk = Desk::open();
    let say = |form, word| {
        desk.words
            .press("this Mac, Safari", form, word)
            .expect("a word")
    };
    let idle = say(1, desk.pause(false));
    desk.apply(&idle).expect("nothing to end");
    desk.press(2, desk.pause(true)).expect("the pause");
    let refused = desk.apply(&idle).expect_err("a refusal");
    assert!(
        refused
            .to_string()
            .contains("(W-0002) changed it after W-0001"),
        "{refused}"
    );
    assert!(desk.stands().pause_refusal().is_some());

    let mut unheard = say(3, desk.orbit(Orbit::Now));
    unheard.at = "2026-12-17T09:00:00+00:00"
        .parse()
        .expect("a moment before the lead's move");
    desk.moved(Orbit::Next);
    let refused = desk.apply(&unheard).expect_err("a refusal");
    assert!(
        refused
            .to_string()
            .starts_with("dry-team-lead changed it after W-0003"),
        "{refused}"
    );
    assert_eq!(desk.stands().orbit(), Some(Orbit::Next));
}

/// An earlier word can be carried out after a later one was said. Break: compare the moments of two words' lines.
#[test]
fn a_word_is_not_held_back_by_an_earlier_one() {
    let desk = Desk::open();
    let say = |form, word| {
        desk.words
            .press("this Mac, Safari", form, word)
            .expect("a word")
    };
    let first = say(1, desk.orbit(Orbit::Later));
    let mut second = say(2, desk.orbit(Orbit::Now));
    second.at = "2026-12-17T09:00:00+00:00"
        .parse()
        .expect("a moment before the first one's line");
    desk.apply(&first).expect("the first move");
    let task = desk.apply(&second).expect("the second move");
    assert_eq!(task.orbit(), Some(Orbit::Now));
}

/// Break: write a line for it, and its undo ends the pause of the first word.
#[test]
fn a_word_that_says_what_stands_writes_nothing_and_takes_nothing_back() {
    let desk = Desk::open();
    desk.press(1, desk.pause(true)).expect("the pause");
    let lines = desk.stands().events.len();

    let task = desk.press(2, desk.pause(true)).expect("the pause again");

    assert_eq!(task.events.len(), lines);
    let refused = desk.press(3, undo("W-0002"));
    assert!(matches!(refused, Err(NotChanged::Idle(word)) if word == id("W-0002")));
    assert!(desk.stands().paused.is_some());
}

/// Break: take the start of the log for what stood before.
#[test]
fn an_undo_sets_back_what_stood_before_the_word() {
    let desk = Desk::open();
    desk.moved(Orbit::Next);
    desk.press(1, desk.orbit(Orbit::Later)).expect("the move");
    let task = desk.press(2, undo("W-0001")).expect("the move taken back");
    assert_eq!(task.orbit(), Some(Orbit::Next));

    desk.press(3, desk.pause(true)).expect("the pause");
    desk.press(4, desk.pause(false))
        .expect("the end of the pause");
    let task = desk.press(5, undo("W-0004")).expect("the end taken back");
    assert_eq!(task.paused.map(|pause| pause.word), Some(id("W-0005")));

    desk.press(6, desk.free(false)).expect("the switch");
    desk.press(7, desk.free(true)).expect("the switch again");
    let task = desk
        .press(8, undo("W-0007"))
        .expect("the switch taken back");
    assert!(!task.merges_without_owner());
}

/// Break: refuse an undo of a first change, or leave the task on the orbit it was moved to.
#[test]
fn an_undo_of_a_first_change_leaves_the_task_as_nobody_set_it() {
    let desk = Desk::open();
    desk.press(1, desk.orbit(Orbit::Later)).expect("the move");
    assert_eq!(
        desk.press(2, undo("W-0001")).expect("taken back").orbit(),
        None
    );

    desk.press(3, desk.pause(true)).expect("the pause");
    let task = desk.press(4, undo("W-0003")).expect("taken back");
    assert!(task.pause_refusal().is_none());

    desk.press(5, desk.free(false)).expect("the switch");
    let task = desk.press(6, undo("W-0005")).expect("taken back");
    assert!(task.merges_without_owner());
}

/// Break: compare what stands and not whose change it is, and the undo takes the lead's move back.
#[test]
fn an_undo_after_somebody_elses_change_is_refused_with_who() {
    let desk = Desk::open();
    desk.press(1, desk.orbit(Orbit::Later)).expect("the move");
    desk.moved(Orbit::Later);
    let refused = desk.press(2, undo("W-0001")).expect_err("a refusal");
    assert!(
        refused
            .to_string()
            .starts_with("dry-team-lead changed it after W-0001"),
        "{refused}"
    );

    desk.press(3, desk.free(false))
        .expect("a change of something else");
    desk.press(4, desk.orbit(Orbit::Now))
        .expect("a second move");
    let refused = desk.press(5, undo("W-0001")).expect_err("a refusal");
    assert!(
        refused
            .to_string()
            .contains("(W-0004) changed it after W-0001"),
        "{refused}"
    );
    assert_eq!(desk.stands().orbit(), Some(Orbit::Now));
}

/// Break: drop the check, and a closed task's log takes the line.
#[test]
fn a_closed_task_changes_no_more() {
    let desk = Desk::open();
    let word = desk.pause(true);
    let said = desk
        .words
        .press("this Mac, Safari", 1, word)
        .expect("a word");
    desk.write("local_manager", step(Step::Done, "stopped: test"));
    let log = |desk: &Desk| {
        fs::read_to_string(
            desk.tasks
                .root()
                .join(desk.task.to_string())
                .join("events.jsonl"),
        )
    };
    let before = log(&desk).expect("the log");

    let refused = desk.apply(&said);

    assert!(matches!(refused, Err(NotChanged::Closed(task)) if task == desk.task));
    assert_eq!(log(&desk).expect("the log"), before);
}

const MENU: &str = "developer/work/T-0001/Menu";
const LEAD: &str = "local_team-lead";

/// Breaks: ask the log for nobody, and each try tells everybody again; tell the members by name; or lay it at a row whose
/// chat works on something else.
#[test]
fn a_pause_and_its_end_are_told_once_at_each_row_that_a_chat_runs() {
    let desk = Desk::open();
    desk.runs(&[("Menu", "developer"), ("Till", "peer")]);
    let till = "developer/work/T-0001/Till";
    let say = |form, word| {
        let said = desk.words.press("this Mac, Safari", form, word);
        let said = said.expect("a word");
        desk.apply(&said).expect("the change");
        said
    };

    let paused = say(1, desk.pause(true));
    let (text, to) = desk.tell(&paused).expect("a notice");
    assert!(text.contains("T-0001 (W-0001)"), "{text}");
    assert_eq!(to, [MENU, till, LEAD]);
    assert_eq!(desk.tell(&paused), None);

    desk.runs(&[("Menu", "developer")]);
    let ended = say(2, desk.pause(false));
    let (text, to) = desk.tell(&ended).expect("a notice");
    assert!(text.contains("go on (W-0002)"), "{text}");
    assert_eq!(to, [MENU, LEAD]);
    assert_eq!(desk.tell(&ended), None);

    desk.runs(&[]);
    let again = say(3, desk.pause(true));
    let (_, to) = desk.tell(&again).expect("a notice");
    assert_eq!(to, [LEAD], "no chat has to know");

    let moved = say(4, desk.orbit(Orbit::Next));
    assert_eq!(desk.tell(&moved), None);
}

/// Break: keep it from the log as nothing new, and a file somebody set by hand slows the builds on; or take the word
/// before the named one for what stood.
#[test]
fn a_word_on_the_builds_is_written_once_and_taken_back() {
    let desk = Desk::open();
    let quiet = |on| Word::Quiet { on };
    let log = || Roster::of(desk.tasks.store()).expect("the staff log").quiet;

    assert!(!desk.builds(1, quiet(false)).expect("full speed"));
    let [first] = log().try_into().expect("one line");
    assert_eq!(
        (first.on, first.by.as_str(), first.word),
        (false, &*OWNER, Some(id("W-0001")))
    );

    let said = desk
        .words
        .press("this Mac, Safari", 2, quiet(true))
        .expect("a word");
    for _ in 0..2 {
        assert_alike!(
            desk.applied(&said).expect("slowly"),
            Applied::Builds { slow: true }
        );
    }
    assert_eq!(log().len(), 2);

    assert!(!desk.builds(3, undo("W-0002")).expect("taken back"));
    let refused = desk.builds(4, undo("W-0002")).expect_err("a refusal");
    assert!(
        refused
            .to_string()
            .contains("(W-0003) changed it after W-0002"),
        "{refused}"
    );
}

/// Break: write the older word, and the builds go slowly though the owner said full speed after it.
#[test]
fn a_word_on_the_builds_that_comes_after_a_newer_one_is_refused() {
    let desk = Desk::open();
    let quiet = |on| Word::Quiet { on };
    let late = desk
        .words
        .press("this Mac, Safari", 1, quiet(true))
        .expect("a word");
    assert!(!desk.builds(2, quiet(false)).expect("full speed"));

    let refused = desk.applied(&late).expect_err("a refusal");
    assert!(
        refused
            .to_string()
            .contains("(W-0002) changed it after W-0001"),
        "{refused}"
    );
}

/// Break: leave the time out of the item's reading, and nothing leaves the list; count the time into its mark, and an
/// item that comes back unchanged reads as changed; take a word back to the list as it is now, and an item put off
/// twice comes back too early; or write a word that comes after a newer one.
#[test]
fn an_item_put_off_comes_back_by_itself_or_by_a_word() {
    let desk = Desk::open();
    desk.logs(Record::Awaited(Awaited {
        n: 1,
        by: "local_manager".to_owned(),
        at: at(0),
        what: "Pick a colour.".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        link: None,
        run: None,
        details: None,
        button: None,
    }));
    let stands = || {
        let item = desk.room.read(|mailroom| mailroom.items().next());
        item.expect("item 1")
    };
    let mark = stands().mark().expect("a mark");
    let later = |hours| Word::Later {
        item: 1,
        until: at(hours),
    };

    let said = desk
        .words
        .press("this Mac, Safari", 1, later(2))
        .expect("a word");
    for _ in 0..2 {
        desk.applied(&said).expect("put off");
    }
    let away = stands();
    assert_eq!(away.until, Some(at(2)));
    assert!(!away.waits(at(1).into()));
    assert!(away.waits(at(2).into()));
    assert_eq!(away.mark().expect("a mark"), mark);
    assert_eq!(desk.told().len(), 1, "the same word again tells nobody");

    assert_eq!(
        desk.listed(2, later(5)).expect("put off").until,
        Some(at(5))
    );
    let refused = desk.listed(3, undo("W-0001")).expect_err("a refusal");
    assert!(
        refused
            .to_string()
            .contains("(W-0002) changed it after W-0001"),
        "{refused}"
    );
    assert_eq!(
        desk.listed(4, undo("W-0002")).expect("taken back").until,
        Some(at(2))
    );

    let late = desk
        .words
        .press("this Mac, Safari", 6, later(3))
        .expect("a word");
    assert_eq!(
        desk.listed(7, later(4)).expect("put off").until,
        Some(at(4))
    );
    let refused = desk.applied(&late).expect_err("a refusal");
    assert!(
        refused.to_string().contains("changed it after"),
        "{refused}"
    );

    desk.logs(Record::AwaitedDone(AwaitedDone {
        n: 1,
        at: at(1),
        ending: Ending::Closed,
    }));
    let refused = desk.listed(5, undo("W-0001")).expect_err("a refusal");
    assert!(
        matches!(refused, NotChanged::Word(NotSaid::Gone(_))),
        "{refused}"
    );
}

/// Break: lift nothing; lift on a word said before the stop; or write a line again for a word that lifted, or where no
/// hold stands.
#[test]
fn a_go_on_lifts_the_stop_before_it_once() {
    let desk = Desk::open();
    let roster = || Roster::of(desk.tasks.store()).expect("the staff log");
    let said = |form, word| {
        desk.words
            .press("this Mac, Safari", form, word)
            .expect("a word")
    };
    let work = |said: &Said, held| {
        assert_alike!(
            desk.applied(said).expect("a change"),
            Applied::Work { held }
        )
    };

    let idle = said(1, Word::GoOn);
    work(&idle, false);
    assert_eq!(roster().lifts, BTreeSet::new(), "nothing to lift");

    work(&said(2, Word::Stop), true);
    let before = desk.applied(&idle).expect_err("a refusal");
    assert!(matches!(before, NotChanged::Lift(_)), "{before}");
    assert!(roster().hold.is_some());

    let go_on = said(3, Word::GoOn);
    work(&go_on, false);
    assert_eq!(roster().hold, None);
    assert_eq!(roster().lifts, BTreeSet::from(["W-0003".to_owned()]));

    work(&said(4, Word::Stop), true);
    work(&go_on, true);
    assert!(roster().hold.is_some(), "a word lifts once");
}

/// `hours` after [`AT`].
fn at(hours: u64) -> At {
    AT.parse::<At>().expect("a moment") + Duration::from_secs(3600 * hours)
}

/// Break: hold again for a word whose hold was lifted, and a form the browser sends twice stops all work anew; or write
/// nothing for a word while a hold stands, and what the owner typed before it lifts it.
#[test]
fn a_stop_holds_all_work_once_and_is_not_taken_back() {
    let desk = Desk::open();
    let store = desk.tasks.store();
    let hold = || Roster::of(store).expect("the staff log").hold;
    let stop = |form| {
        desk.words
            .press("this Mac, Safari", form, Word::Stop)
            .expect("a word")
    };
    let held = |said: &Said| match desk.applied(said).expect("a stop") {
        Applied::Work { held } => held,
        other => panic!("a stop: {other:?}"),
    };

    let first = stop(1);
    assert!(held(&first));
    let stands = hold().expect("a hold");
    assert_eq!(
        (stands.entry.as_str(), &stands.words),
        ("W-0001", &first.sentence)
    );
    let second = stop(2);
    for said in [&second, &first] {
        assert!(held(said));
        let stands = hold().expect("a hold");
        assert_eq!(
            (stands.entry.as_str(), &stands.words),
            ("W-0002", &second.sentence)
        );
    }
    let refused = desk.press(3, undo("W-0001")).expect_err("a refusal");
    assert!(
        matches!(refused, NotChanged::Word(NotSaid::Fixed(_))),
        "{refused}"
    );

    let lifted = Change::Lifted {
        at: at(1),
        entry: "u-1".to_owned(),
        words: "go on".to_owned(),
        stops: None,
    };
    let line = lifted.line().expect("a line");
    let written = store.log(FOLDER, "lifted", |_| {
        Ok::<_, StoreError>(vec![line.clone()])
    });
    written.expect("the staff log");
    for said in [&first, &second] {
        assert!(!held(said), "a lifted word again");
    }
    assert_eq!(hold(), None);
    assert!(held(&stop(4)), "a new word");
}

/// Breaks: compare the orbits of two rows as one thing, and the undo of the first is refused; or set back the first
/// move to an orbit instead of none.
#[test]
fn a_word_moves_a_row_and_its_undo_sets_it_back() {
    let desk = Desk::open();
    desk.plans(&[
        "Menu. draw | free (developer) | open",
        "Till. count | free (developer) | open",
    ]);
    let place =
        |task: &Task, row: &str| task.row_places.get(row).map(|place| place.orbit);

    let task = desk
        .press(1, desk.row_orbit("Menu", Orbit::Later))
        .expect("the move");
    let moved = RowMoved {
        row: "Menu".into(),
        to: Some(Orbit::Later),
        word: Some(id("W-0001")),
    };
    assert_alike!(task.last_event(), ("owner", &moved.into()));
    desk.press(2, desk.row_orbit("Menu", Orbit::Next))
        .expect("the second move");
    let task = desk
        .press(3, desk.row_orbit("Till", Orbit::Now))
        .expect("the other row");
    assert_eq!(
        (place(&task, "Menu"), place(&task, "Till")),
        (Some(Orbit::Next), Some(Orbit::Now))
    );

    let task = desk.press(4, undo("W-0002")).expect("the undo");
    assert_eq!(place(&task, "Menu"), Some(Orbit::Later));
    let task = desk
        .press(5, undo("W-0003"))
        .expect("the undo of a first move");
    assert_eq!(place(&task, "Till"), None);
}

/// Break: write the move of a row that the plan has no more, or has as closed.
#[test]
fn a_row_that_is_not_open_is_not_moved() {
    let desk = Desk::open();
    desk.plans(&["Menu. draw | dev-1 | done"]);
    for (form, row) in [(1, "Menu"), (2, "Till")] {
        let refused = desk
            .press(form, desk.row_orbit(row, Orbit::Now))
            .expect_err("a refusal");
        assert_eq!(
            refused.to_string(),
            format!("{} has no open row {row}", desk.task)
        );
    }
    assert!(desk.stands().row_places.is_empty());
}

/// Breaks: refuse a row that is another's, or one whose cell names nobody; keep one take inside the next; write under
/// the member's own name; or write again with the word's second try.
#[test]
fn a_member_is_put_on_a_row_whatever_its_owner_cell_says() {
    for (cell, was) in [
        ("free (tester)", "free (tester)"),
        ("only dry-peer", "only dry-peer"),
        (
            "whoever has a phone, first the later one",
            "whoever has a phone, first the later one",
        ),
        ("dry-peer (took; was free (developer))", "free (developer)"),
    ] {
        let desk = Desk::open();
        desk.hire("developer", "developer");
        desk.plans(&[&format!(
            "Oven: heat, bake, and serve | {cell} | held (a part is late)"
        )]);
        let said =
            desk.words
                .press("this Mac, Safari", 1, desk.assign("dry-developer", "Oven"));
        let said = said.expect("a word");

        let task = desk.put(&said).expect("the member on the row");

        let owner =
            format!("| dry-developer (took; was {was}) | held (a part is late) |");
        assert!(desk.plan().contains(&owner), "{}", desk.plan());
        let (session, body) = task.last_event();
        let Body::Taken(taken) = body else {
            panic!("{body:?}")
        };
        assert_eq!((session, taken.word), ("owner", Some(said.id)));
        assert_eq!((&*taken.member, &*taken.row), ("local_developer", "Oven"));
        let again = desk.put(&said).expect("the same word again");
        assert_eq!(again.events.len(), task.events.len());
    }
}

/// Breaks: take the role a member holds in the task from it; or put one on a row that is closed.
#[test]
fn a_member_put_on_a_row_keeps_its_role_in_the_task() {
    let desk = Desk::open();
    desk.hire("team-lead", "developer");
    desk.plans(&[
        "Oven. heat | free (developer) | open",
        "Menu. draw | dev-1 | done",
    ]);
    let press = |form, row| {
        let word = desk.assign("dry-team-lead", row);
        desk.put(
            &desk
                .words
                .press("this Mac, Safari", form, word)
                .expect("a word"),
        )
    };

    let task = press(1, "Oven").expect("the lead on the row");

    let role = task.members.get("local_team-lead").map(String::as_str);
    assert_eq!(role, Some("team-lead"));
    let refused = press(2, "Menu").expect_err("a refusal");
    assert_eq!(
        refused.to_string(),
        format!("{} has no open row Menu", desk.task)
    );
}

/// Breaks: put the member there over a take that came after the word; or without a place on the staff.
#[test]
fn a_member_is_not_put_on_a_row_over_a_later_take() {
    let desk = Desk::open();
    desk.hire("developer", "developer");
    desk.plans(&["Menu. draw | dry-peer (took; was free (developer)) | open"]);
    let say = |form, member| {
        let said =
            desk.words
                .press("this Mac, Safari", form, desk.assign(member, "Menu"));
        said.expect("a word")
    };
    let mut late = say(1, "dry-developer");
    late.at = "2026-12-17T09:00:00+00:00"
        .parse()
        .expect("a moment before the take");
    desk.write("local_peer", takes("peer", "Menu"));

    let refused = desk.put(&late).expect_err("a refusal").to_string();
    assert!(
        refused.starts_with("dry-peer changed it after W-0001"),
        "{refused}"
    );
    let refused = desk.put(&say(2, "dry-gone")).expect_err("a refusal");
    assert_eq!(refused.to_string(), "dry-gone is not on the staff");
    assert!(desk.plan().contains("| dry-peer (took;"), "{}", desk.plan());
}

/// Break: write over a plan that was edited by hand, and the edit counts as planned.
#[test]
fn a_plan_edited_by_hand_takes_the_member_once_the_edit_is_gone() {
    let desk = Desk::open();
    desk.hire("developer", "developer");
    desk.plans(&["Menu. draw | free (developer) | open"]);
    let root = desk.tasks.root();
    for args in [
        &["init", "-q", "-b", "tasks"][..],
        &["add", "."],
        &["commit", "-q", "-m", "T-0001: plan.md"],
        &["update-ref", "refs/remotes/origin/tasks", "HEAD"],
        &["update-ref", "refs/co/tasks-moved", "HEAD"],
    ] {
        git(root, args);
    }
    // The checkout, whose git folder holds the note of the store's move, shares the store's.
    let shared = format!("gitdir: {}\n", root.join(".git").display());
    fs::write(root.with_file_name(".git"), shared).expect("the checkout");
    let store = Store::branch(root, Writers::Any, System::default());
    let word = desk.assign("dry-developer", "Menu");
    let said = desk
        .words
        .press("this Mac, Safari", 1, word)
        .expect("a word");
    let planned = desk.plan();
    desk.plans(&["Menu. draw | free (tester) | open"]);

    let refused = desk.applied_in(&store, &said).expect_err("a refusal");

    assert_eq!(refused.to_string(), "the plan of T-0001 is being edited");
    assert!(desk.plan().contains("free (tester)"), "{}", desk.plan());
    fs::write(root.join("T-0001/plan.md"), planned).expect("the plan as it was");
    desk.applied_in(&store, &said)
        .expect("the member on the row");
    assert!(
        desk.plan()
            .contains("| dry-developer (took; was free (developer)) |")
    );
}

/// Breaks: lay it at the row alone, where the chat that is still on it reads it and the new member never does; write to who had
/// the row though their chat runs something else; leave them to work on beside a lead who has it now, before and after that is
/// known to the mailroom; or tell again with the word's second try.
#[test]
fn who_is_put_on_a_row_and_who_had_it_read_of_it_at_the_row_once() {
    let worker = "dry-developer";
    put_on_menu(worker, &[("Menu", "peer")], &["local_peer", MENU, LEAD]);
    put_on_menu(worker, &[("Till", "peer")], &[MENU, LEAD]);
    let lead = "dry-team-lead";
    put_on_menu(lead, &[("Menu", "peer")], &["local_peer", LEAD]);
    let known = [("Menu", "team-lead"), ("Menu", "peer")];
    put_on_menu(lead, &known, &["local_peer", LEAD]);
    put_on_menu(lead, &[("Till", "peer")], &[LEAD]);
}

/// Puts `member` on the row `Menu`, which the peer took, while the chats run `runs`: the word reaches `reads`, once.
fn put_on_menu(member: &str, runs: &[(&str, &str)], reads: &[&str]) {
    let desk = Desk::open();
    desk.hire("developer", "developer");
    desk.hire("team-lead", "team-lead");
    desk.plans(&["Menu. draw | dry-peer (took; was free (developer)) | open"]);
    desk.write("local_peer", takes("peer", "Menu"));
    desk.runs(runs);
    let word = desk.assign(member, "Menu");
    let said = desk
        .words
        .press("this Mac, Safari", 1, word)
        .expect("a word");
    desk.put(&said).expect("the member on the row");

    let (text, to) = desk.tell(&said).expect("a notice");

    assert!(
        text.contains(&format!("put {member} on row Menu of T-0001 (W-0001)")),
        "{text}"
    );
    assert!(text.contains("dry-peer had it"), "{text}");
    assert_eq!(to, reads);
    assert_eq!(desk.tell(&said), None);
}

/// Breaks: tell of a row that nobody has begun; tell the holder by name; tell nothing while its chat runs something else; or tell again with the word's second try.
#[test]
fn the_move_of_a_begun_row_is_told_at_the_row_and_to_the_lead_once() {
    let desk = Desk::open();
    let took = "Menu. draw | dry-developer (took; was free (developer)) | open";
    desk.plans(&[took, "Till. count | free (developer) | open"]);
    desk.write("local_developer", takes("developer", "Menu"));
    desk.runs(&[("Menu", "developer")]);
    let say = |form, word| {
        desk.words
            .press("this Mac, Safari", form, word)
            .expect("a word")
    };

    let free = say(1, desk.row_orbit("Till", Orbit::Later));
    desk.apply(&free).expect("the move of a free row");
    assert_eq!(desk.tell(&free), None);

    let begun = say(2, desk.row_orbit("Menu", Orbit::Later));
    desk.apply(&begun).expect("the move of a begun row");
    let (text, to) = desk.tell(&begun).expect("a notice");
    assert!(
        text.contains("moved row Menu of T-0001 to later (W-0002)"),
        "{text}"
    );
    assert!(text.contains("It stays with dry-developer"), "{text}");
    assert_eq!(to, [MENU, LEAD]);
    assert_eq!(desk.tell(&begun), None);

    let back = say(3, undo("W-0002"));
    desk.apply(&back).expect("the undo");
    desk.runs(&[]);
    let (text, to) = desk.tell(&back).expect("a notice");
    assert!(text.contains("took back the move of row Menu"), "{text}");
    assert_eq!(to, [MENU, LEAD], "whoever goes on with it reads it there");
}

impl Desk {
    fn cancel(&self, row: &str) -> Word {
        let (task, row) = (self.task.clone(), row.parse().expect("a row's name"));
        Word::Cancel { task, row }
    }

    /// The state that the plan has of each row.
    fn states(&self) -> Vec<String> {
        let text = self
            .tasks
            .store()
            .text(&self.task.to_string(), TaskFile::Plan);
        let rows = Plan::from(text.expect("the plan").as_str()).rows();
        rows.into_iter()
            .map(|row| row.state.expect("a state"))
            .collect()
    }
}

/// Breaks: drop the row in the log alone; write the cancel twice; give every row the state `open` back; or leave the row
/// cancelled after the undo.
#[test]
fn a_cancel_drops_its_row_and_the_undo_gives_it_its_state_back() {
    let desk = Desk::open();
    desk.plans(&[
        "Menu. draw | dev-1 | open",
        "Till. count | dev-1 | held (the bank)",
    ]);
    let said = desk
        .words
        .press("this Mac, Safari", 1, desk.cancel("Till"))
        .expect("a word");
    for _ in 0..2 {
        let task = desk.apply(&said).expect("the cancel");
        let cancelled = RowCancelled {
            row: "Till".into(),
            state: Some("held (the bank)".into()),
            word: id("W-0001"),
        };
        assert_alike!(task.last_event(), ("owner", &cancelled.into()));
        assert_eq!(task.cancelled.keys().collect::<Vec<_>>(), ["Till"]);
        assert_eq!(desk.states(), ["open", "dropped"]);
    }
    let lines = desk.stands().events.len();

    let task = desk.press(2, undo("W-0001")).expect("the undo");
    assert_eq!(desk.states(), ["open", "held (the bank)"]);
    assert!(task.cancelled.is_empty());
    assert_eq!(task.events.len(), lines + 1);
}

/// Breaks: cancel a row that is done, that nobody planned, or whose request is open; or give back one that the plan has
/// otherwise by now.
#[test]
fn a_cancel_that_the_plan_or_an_open_request_forbids_writes_nothing() {
    let desk = Desk::open();
    let rows = [
        "Menu. draw | dev-1 | done",
        "Till. count | dev-1 | open",
        "Lamp. hang | dev-1 | open",
    ];
    desk.plans(&rows);
    let url: PullRequestRef = "https://github.com/acme/shop/pull/7"
        .parse()
        .expect("a request");
    let link = PrLinked {
        url: url.clone().into(),
        author: String::new(),
    };
    desk.write("local_developer", link.into());
    let named = PrRow {
        url: url.clone().into(),
        row: "Till".into(),
        beside: Vec::new(),
    };
    desk.write("local_developer", named.into());
    let refused = |form, word| desk.press(form, word).expect_err("a refusal").to_string();
    let states = || desk.states();

    let task = &desk.task;
    assert_eq!(
        refused(1, desk.cancel("Menu")),
        format!("{task} has no open row Menu")
    );
    assert_eq!(
        refused(2, desk.cancel("Door")),
        format!("{task} has no open row Door")
    );
    let open = refused(3, desk.cancel("Till"));
    assert!(
        open.contains(&format!("Till has an open request: {url}")),
        "{open}"
    );
    assert_eq!(states(), ["done", "open", "open"]);

    let settled = PrSettled {
        url: url.into(),
        state: PrState::Closed,
    };
    desk.write("local_developer", settled.into());
    desk.press(4, desk.cancel("Till"))
        .expect("the cancel once the request is closed");
    desk.plans(&[rows[0], "Till. count | dev-1 | done", rows[2]]);
    let since = refused(5, undo("W-0004"));
    assert!(since.contains("the plan says `done` of Till"), "{since}");
    assert_eq!(states(), ["done", "done", "open"]);
}

/// Breaks: tell the chat on the row nothing, so it works on; write to its member by name; lay it at a row where nobody reads
/// any more; or leave out a row that waits for it.
#[test]
fn a_cancel_is_told_to_the_lead_and_at_the_row_while_a_chat_runs_it() {
    cancels_menu(&[("Menu", "developer")], &[MENU, LEAD]);
    cancels_menu(&[("Till", "developer")], &[LEAD]);
}

/// Cancels the row `Menu`, which the developer took, while the chats run `runs`: the word reaches `reads`, once.
fn cancels_menu(runs: &[(&str, &str)], reads: &[&str]) {
    let desk = Desk::open();
    desk.runs(runs);
    let rows = "| Menu. draw | dry-developer (took; was free (developer)) |  | open |\n| Till. count | free (developer) | Menu | open |\n\
                | Lamp. hang | free (developer) | any | open |\n";
    let plan = desk
        .tasks
        .root()
        .join(desk.task.to_string())
        .join("plan.md");
    fs::write(
        plan,
        format!("| task | owner | after | state |\n|---|---|---|---|\n{rows}"),
    )
    .expect("a plan");
    desk.write("local_developer", takes("developer", "Menu"));
    let said = desk
        .words
        .press("this Mac, Safari", 1, desk.cancel("Menu"))
        .expect("a word");
    desk.apply(&said).expect("the cancel");
    let (text, to) = desk.tell(&said).expect("a notice");
    assert!(
        text.contains("cancelled row Menu of T-0001 (W-0001)"),
        "{text}"
    );
    assert!(text.ends_with("names it no more: T-0001/Till."), "{text}");
    assert_eq!(to, reads);
    assert_eq!(desk.tell(&said), None);
}
