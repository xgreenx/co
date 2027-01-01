//! The tasks that nothing moves: whose lead is asked, what the owner is asked then, and what spares a task.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        File,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Body,
    Clock as _,
    KeptBack,
    Needed,
    PrLinked,
    QuestionId,
    Refusal,
    StaffLimits,
    WATCHER,
};
use co_fixtures::{
    settings::settings,
    tasks::{
        assigned,
        pull,
        session,
    },
};
use co_messages::{
    messages::{
        questions::{
            Asked,
            Ended,
            How,
            Question,
        },
        record::Record,
        room::Room,
    },
    question::Asking,
};
use co_store::{
    roster::{
        Change,
        Hold,
    },
    store::Store,
    task::Tasks as _,
};
use co_watch::{
    duty::Passed,
    stillneeded::{
        Owner,
        StillNeeded,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::duties::Desk;

/// The staffed task (co-fixtures' `TaskFolder::staffed`).
const TASK: &str = "T-0001";
const LEAD: &str = "local_team-lead";
const MANAGER: &str = "local_manager";

/// The owner's list, as the duty asks on it.
#[derive(Clone)]
struct List {
    room: Arc<Room>,
    hidden: BTreeSet<String>,
    asked: Arc<Mutex<Vec<Asking>>>,
}

impl Owner for List {
    fn hidden(&self) -> Result<BTreeSet<String>, Refusal> {
        Ok(self.hidden.clone())
    }

    fn ask(&self, asking: Asking) -> Result<QuestionId, Refusal> {
        let id = self.room.read(|mailroom| mailroom.questions().next());
        let question = Question {
            id,
            at: Timestamp::UNIX_EPOCH.into(),
            asker: MANAGER.to_owned(),
            about: asking.about.clone(),
            what: asking.what.clone(),
            why: asking.why.clone(),
            choices: asking.choices.clone(),
            recommend: asking.recommend.clone(),
            because: String::new(),
            blocks: asking.blocks,
            needs: Vec::new(),
            told: Vec::new(),
        };
        let asked = Asked {
            question,
            to: "manager".to_owned(),
            ask: "M-0001".parse().expect("a message's id"),
        };
        self.room
            .add(vec![Record::QuestionAsked(asked)])
            .expect("it logs");
        self.asked.lock().expect("the list").push(asking);
        Ok(id)
    }
}

/// A desk whose task nothing moved since `moved`, and the duty over it.
struct Case {
    desk: Desk,
    duty: StillNeeded<List>,
    moved: Timestamp,
}

impl Case {
    fn new() -> Case {
        let desk = Desk::planned(&[
            ("**Menu: the page**", "free (developer)", "open"),
            ("Oven", "free (developer)", "open"),
        ]);
        let list = List {
            room: Arc::clone(&desk.room),
            hidden: BTreeSet::new(),
            asked: Arc::default(),
        };
        let clock = desk.tasks.clock().clone();
        let duty = StillNeeded {
            store: Arc::new(
                Store::folder(desk.store.root().to_owned()).with_clock(clock),
            ),
            sends: desk.duties.sends.clone(),
            settings: settings(StaffLimits::default()),
            owner: list,
        };
        let moved = "2026-12-18T00:00:00Z".parse().expect("a time");
        let case = Case { desk, duty, moved };
        case.rests(TASK);
        case
    }

    /// The files of `task` as last changed when nothing moved it any more.
    fn rests(&self, task: &str) {
        for entry in fs::read_dir(self.desk.store.root().join(task)).expect("the task") {
            let path = entry.expect("a file").path();
            if path.is_file() {
                let file = File::options().append(true).open(path).expect("the file");
                file.set_modified(self.moved.into()).expect("its time");
            }
        }
    }

    /// `hours` after the last move.
    fn at(&self, hours: i64) {
        let now = self.moved + SignedDuration::from_hours(hours);
        self.desk.at(&now.to_string());
        self.desk.tasks.clock().set(now);
    }

    /// One turn `hours` after the last move: whom it asked, and what.
    fn told(&mut self, hours: i64) -> Vec<(String, String)> {
        self.at(hours);
        let Passed::Told(ids) = self.desk.duties.turn(&mut self.duty) else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }

    /// The questions put to the owner, by task.
    fn asked(&self) -> Vec<String> {
        let asked = self.duty.owner.asked.lock().expect("the list");
        asked
            .iter()
            .map(|asking| asking.about.task.to_string())
            .collect()
    }

    /// The asks that wait for `member`.
    fn open(&self, member: &str) -> usize {
        self.desk
            .room
            .read(|mailroom| mailroom.inbox(member).queue().count())
    }

    /// The lead's word on the task.
    fn says(&self, because: Option<&str>) {
        let because = because.map(str::to_owned);
        self.log(TASK, Needed { because });
    }

    fn log(&self, task: &str, body: impl Into<Body>) {
        self.desk
            .tasks
            .append(task, &session(LEAD), body.into(), None)
            .expect("it logs");
        self.rests(task);
    }

    /// The owner answers the first question with `words`.
    fn answers(&self, words: &str) {
        let ended = Ended {
            id: QuestionId::after(0),
            by: "W-0001".to_owned(),
            at: self.desk.tasks.clock().now().into(),
            how: How::Answered {
                words: words.to_owned(),
                struck: Vec::new(),
            },
            item: None,
        };
        self.desk
            .room
            .add(vec![Record::QuestionEnded(ended)])
            .expect("it logs");
    }
}

/// Breaks, each in turn: ask before five days; ask twice; ask the owner before the lead had a day, or never; leave the
/// lead's ask open then; recommend to close it where the lead only gave no answer; or ask again though the owner said yes.
#[test]
fn a_task_nothing_moves_is_asked_of_its_lead_and_then_of_the_owner() {
    let mut case = Case::new();
    assert_eq!(case.told(119), []);
    let told = case.told(120);
    let [(to, text)] = &told[..] else {
        panic!("{told:?}")
    };
    assert_eq!(to, LEAD);
    let command = "`co task needed T-0001 --because ";
    assert!(
        text.starts_with("Is T-0001 still needed? Nothing moved it since 2026-12-18.")
            && text.contains(command)
    );
    assert_eq!((case.told(143), case.asked()), (vec![], vec![]));

    assert_eq!(case.told(144), []);
    assert_eq!((case.asked(), case.open(LEAD)), (vec![TASK.to_owned()], 0));
    let asking = case.duty.owner.asked.lock().expect("the list")[0].clone();
    assert_eq!(asking.what, "Do we still need T-0001, Gate dry run?");
    let why = "Nothing moved it since 2026-12-18. Its lead gave no answer in a day. Left: The page, Oven.";
    assert!(asking.why.ends_with(why), "{}", asking.why);
    assert_eq!((asking.about.row, asking.blocks), (None, true));
    assert_eq!(asking.recommend, "yes".parse().ok());

    case.answers("yes: it goes on");
    assert_eq!(
        (case.told(150), case.told(150 + 14 * 24 - 1)),
        (vec![], vec![])
    );
    assert_eq!(case.asked().len(), 1);
    assert_eq!(case.told(150 + 14 * 24).len(), 1);
}

/// Breaks, each in turn: ask on though the lead said that it is needed; wait a day more where they can't say; or ask
/// again right after the owner's no.
#[test]
fn a_lead_s_word_spares_a_task_or_brings_the_owner_s() {
    let mut case = Case::new();
    assert_eq!(case.told(120).len(), 1);
    case.says(Some("the row Menu asks for it"));
    assert_eq!(
        (case.told(150), case.open(LEAD), case.asked()),
        (vec![], 0, vec![])
    );

    let mut case = Case::new();
    assert_eq!(case.told(120).len(), 1);
    case.says(None);
    assert_eq!(
        (case.told(121), case.asked()),
        (vec![], vec![TASK.to_owned()])
    );
    let asking = case.duty.owner.asked.lock().expect("the list")[0].clone();
    assert!(
        asking
            .why
            .contains("Its lead can't say whether we need it."),
        "{}",
        asking.why
    );
    assert_eq!(asking.recommend, "no".parse().ok());
    case.answers("no: its manager closes it");
    assert_eq!((case.told(170), case.told(300)), (vec![], vec![]));
    assert_eq!(case.asked().len(), 1);
}

/// Break: take an answer for a yes because its first letters are those of one.
#[test]
fn a_word_that_begins_like_yes_keeps_no_task() {
    let kept = |answer: &str| {
        let mut case = Case::new();
        assert_eq!((case.told(120).len(), case.told(144)), (1, vec![]));
        case.answers(answer);
        assert_eq!(case.told(150), []);
        let task = case.desk.tasks.store().load(TASK).expect("the task");
        task.events.iter().any(|event| {
            matches!(&event.body, Body::Needed(needed) if needed.because.is_some())
        })
    };
    assert!(kept("Yes: it goes on"));
    assert!(!kept("yesterday it was closed"));
}

/// Break: put a task that is kept back, or one that the page never shows, on the owner's list.
#[test]
fn a_task_kept_back_goes_to_the_manager_and_never_on_the_list() {
    for hidden in [false, true] {
        let mut case = Case::new();
        match hidden {
            true => case.duty.owner.hidden = BTreeSet::from([TASK.to_owned()]),
            false => case.log(TASK, KeptBack::default()),
        }
        assert_eq!(case.told(120).len(), 1);
        let told = case.told(144);
        let [(to, text)] = &told[..] else {
            panic!("{told:?}")
        };
        assert_eq!(to, MANAGER);
        assert!(text.contains("It is kept back"), "{text}");
        assert_eq!((case.told(200), case.asked()), (vec![], vec![]));
    }
}

/// Breaks: put a fourth question on the list, or the task that rests longest last; or leave the ask to a lead open who
/// said that they can't say, until there is a place.
#[test]
fn the_owner_is_asked_about_three_tasks_at_a_time() {
    let mut case = Case::new();
    for title in ["Bread", "Rolls", "Cakes"] {
        let task = case.desk.tasks.create(title, &session(MANAGER)).id;
        case.moved += SignedDuration::from_hours(1);
        case.rests(&task);
    }
    assert_eq!(case.told(130).len(), 4);
    assert_eq!(case.told(154), []);
    assert_eq!(case.asked(), ["T-0001", "T-0002", "T-0003"]);
    assert_eq!(case.open(MANAGER), 1);
    let unsure = Needed { because: None };
    case.log("T-0004", unsure);
    assert_eq!((case.told(154), case.open(MANAGER)), (vec![], 0));
    case.answers("no: its manager closes it");
    assert_eq!(case.told(155), []);
    assert_eq!(case.asked().last().map(String::as_str), Some("T-0004"));
}

/// Breaks: count the hours of a stop that held all of the task; ask while one stands; or let the lead's day
/// run through one.
#[test]
fn the_hours_of_a_stop_are_no_quiet_ones() {
    let mut case = Case::new();
    let moved = case.moved;
    let at = |hours: i64| (moved + SignedDuration::from_hours(hours)).into();
    let hold = |hours: i64, entry: &str, row: &str| Hold {
        at: at(hours),
        entry: entry.to_owned(),
        words: "Stop.".to_owned(),
        except: [row.to_owned()].into(),
    };
    let lift = |hours: i64, entry: &str| Change::Lifted {
        at: at(hours),
        entry: entry.to_owned(),
        words: "Go on.".to_owned(),
        stops: None,
    };
    case.desk
        .roster(hold(10, "P-1", "T-0002/Bread").into(), "hold");
    case.desk.roster(lift(34, "P-2"), "lift");
    case.desk
        .roster(hold(40, "P-3", "T-0001/Menu").into(), "hold");
    case.desk.roster(lift(50, "P-4"), "lift");
    assert_eq!(case.told(143), []);
    case.desk
        .roster(hold(143, "P-5", "T-0002/Bread").into(), "hold");
    assert_eq!(case.told(400), []);
    case.desk.roster(lift(400, "P-6"), "lift");
    assert_eq!(case.told(400), []);
    assert_eq!(case.told(401).len(), 1);

    case.desk
        .roster(hold(402, "P-7", "T-0002/Bread").into(), "hold");
    assert_eq!((case.told(450), case.open(LEAD)), (vec![], 1));
    case.desk.roster(lift(450, "P-8"), "lift");
    assert_eq!((case.told(472), case.asked()), (vec![], vec![]));
    assert_eq!((case.told(473), case.asked().len()), (vec![], 1));
}

/// Break: send the lead of a review that `co` opened to a manager, whom such a task has not.
#[test]
fn a_lead_hears_how_they_end_a_review_that_co_opened() {
    let mut case = Case::new();
    let review = case.desk.tasks.create("Review: Keys", &session(WATCHER)).id;
    let linked = PrLinked {
        url: pull(co_fixtures::pr!(31)).into(),
        author: "grace".to_owned(),
    };
    for body in [
        assigned("team-lead", LEAD, "dry-team-lead").into(),
        linked.into(),
    ] {
        let tasks = &case.desk.tasks;
        tasks
            .append(&review, &session(WATCHER), body, None)
            .expect("it logs");
    }
    case.rests(&review);
    let told = case.told(120);
    let ends = |task: &str| {
        let text = told.iter().map(|(_, text)| text);
        let mut of_task = text.filter(|text| text.starts_with(&format!("Is {task} ")));
        of_task.next().expect("an ask").clone()
    };
    let how = format!("It is not: `co step {review} done --note \"stopped: <why>\"`.");
    assert!(ends(&review).contains(&how), "{}", ends(&review));
    assert!(ends(TASK).contains("It is not: its manager closes it."));
}
