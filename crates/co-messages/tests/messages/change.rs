//! What the owner's words change in a task's log, each once, and what takes them back.

use std::fs;
use std::sync::Arc;

use co_core::{Body, Build, Config, Event, MemberName, Moved, Orbit, Paused, Refusal, Resumed, TaskId, WordId};
use co_fixtures::tasks::{Stopped, TaskFolder, session, step};
use co_messages::awaited::Item;
use co_messages::word::{Changes, Company, NotChanged, Said, Word, Words};
use co_store::task::{Step, Task, Tasks as _};
use tempfile::TempDir;

use crate::word::Press;

/// A company where every task is open and nothing else is.
struct Open;

impl Company for Open {
    fn item(&self, _: u32) -> Option<Item> {
        None
    }

    fn member(&self, _: &MemberName) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn role(&self, _: &MemberName) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn open(&self, _: &TaskId) -> Result<bool, Refusal> {
        Ok(true)
    }
}

/// A staffed task and the owner's words about it.
struct Desk {
    tasks: TaskFolder,
    task: TaskId,
    words: Words,
    _log: TempDir,
}

impl Desk {
    fn open() -> Desk {
        let tasks = TaskFolder::open();
        let task = tasks.staffed().id.parse().expect("a task's id");
        let log = tempfile::tempdir().expect("a folder");
        let approvals = Config::load(&Build::compiled()).expect("the settings").approvals;
        Desk {
            tasks,
            task,
            words: Words::open(log.path(), Arc::new(Open), approvals, Arc::new(Stopped)),
            _log: log,
        }
    }

    /// Says `word` with the form `form` and changes what it says.
    fn press(&self, form: u8, word: Word) -> Result<Task, NotChanged> {
        self.apply(&self.words.press("this Mac, Safari", form, word)?)
    }

    fn apply(&self, said: &Said) -> Result<Task, NotChanged> {
        let changes = Changes {
            store: self.tasks.store(),
            routing: self.tasks.routing(),
            words: &self.words,
        };
        changes.apply(said).map(|task| task.expect("a word about a task"))
    }

    /// A lead of the task moves it, by a command.
    fn moved(&self, to: Orbit) {
        self.write("local_team-lead", Moved { to, word: None }.into());
    }

    fn write(&self, writer: &str, body: Body) {
        let written = self.tasks.append(&self.task.to_string(), &session(writer), body, None);
        written.expect("a line in the log");
    }

    fn stands(&self) -> Task {
        self.tasks.store().load(&self.task.to_string()).expect("the task")
    }

    fn orbit(&self, to: Orbit) -> Word {
        let task = self.task.clone();
        Word::Orbit { task, to }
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

fn undo(word: &str) -> Word {
    Word::Undo { word: id(word) }
}

fn id(word: &str) -> WordId {
    word.parse().expect("a word's number")
}

fn placed(task: &Task) -> Option<Orbit> {
    task.place().map(|place| place.orbit)
}

fn last(task: &Task) -> (&str, &Body) {
    let Event { session, body, .. } = task.events.last().expect("an event");
    (session, body)
}

/// Break: write the line without the word's number, or under a member's name.
#[test]
fn each_word_changes_its_task_under_its_number() {
    let desk = Desk::open();

    let task = desk.press(1, desk.orbit(Orbit::Later)).expect("the move");
    let word = Some(id("W-0001"));
    let to = Orbit::Later;
    assert_eq!(last(&task), ("owner", &Moved { to, word }.into()));

    let task = desk.press(2, desk.pause(true)).expect("the pause");
    assert_eq!(last(&task), ("owner", &Paused { word: id("W-0002") }.into()));
    assert!(task.pause_refusal().is_some());

    let task = desk.press(3, desk.pause(false)).expect("the end of the pause");
    assert_eq!(last(&task), ("owner", &Resumed { word: id("W-0003") }.into()));
    assert!(task.pause_refusal().is_none());

    let task = desk.press(4, desk.free(false)).expect("the switch");
    assert!(!task.merges_without_owner());
}

/// The daemon can end between the word and its change, so the page sends the form again. Break: change whatever the log
/// says already, and the second try moves the task over the lead's move.
#[test]
fn a_word_changes_its_task_once() {
    let desk = Desk::open();
    let word = desk.orbit(Orbit::Now);
    let said = desk.words.press("this Mac, Safari", 1, word).expect("a word");
    desk.apply(&said).expect("the move");
    desk.moved(Orbit::Next);

    let task = desk.apply(&said).expect("the same word again");

    assert_eq!(placed(&task), Some(Orbit::Next));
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
    assert_eq!(placed(&task), Some(Orbit::Next));

    desk.press(3, desk.pause(true)).expect("the pause");
    desk.press(4, desk.pause(false)).expect("the end of the pause");
    let task = desk.press(5, undo("W-0004")).expect("the end taken back");
    assert_eq!(task.paused.map(|pause| pause.word), Some(id("W-0005")));

    desk.press(6, desk.free(false)).expect("the switch");
    desk.press(7, desk.free(true)).expect("the switch again");
    let task = desk.press(8, undo("W-0007")).expect("the switch taken back");
    assert!(!task.merges_without_owner());
}

/// Break: refuse an undo of a first change, or leave the task on the orbit it was moved to.
#[test]
fn an_undo_of_a_first_change_leaves_the_task_as_nobody_set_it() {
    let desk = Desk::open();
    desk.press(1, desk.orbit(Orbit::Later)).expect("the move");
    assert_eq!(placed(&desk.press(2, undo("W-0001")).expect("taken back")), None);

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
        refused.to_string().starts_with("dry-team-lead changed it after W-0001"),
        "{refused}"
    );

    desk.press(3, desk.free(false)).expect("a change of something else");
    desk.press(4, desk.orbit(Orbit::Now)).expect("a second move");
    let refused = desk.press(5, undo("W-0001")).expect_err("a refusal");
    assert!(
        refused.to_string().contains("(W-0004) changed it after W-0001"),
        "{refused}"
    );
    assert_eq!(placed(&desk.stands()), Some(Orbit::Now));
}

/// Break: drop the check, and a closed task's log takes the line.
#[test]
fn a_closed_task_changes_no_more() {
    let desk = Desk::open();
    let word = desk.pause(true);
    let said = desk.words.press("this Mac, Safari", 1, word).expect("a word");
    desk.write("local_manager", step(Step::Done, "stopped: test"));
    let log = |desk: &Desk| fs::read_to_string(desk.tasks.root().join(desk.task.to_string()).join("events.jsonl"));
    let before = log(&desk).expect("the log");

    let refused = desk.apply(&said);

    assert!(matches!(refused, Err(NotChanged::Closed(task)) if task == desk.task));
    assert_eq!(log(&desk).expect("the log"), before);
}
