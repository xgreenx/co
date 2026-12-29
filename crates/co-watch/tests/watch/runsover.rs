//! The runs that rows and asks wait for: what the log says of one that is over, and which asks come back.

use std::{
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    At,
    StaffLimits,
    WATCHER,
};
use co_fixtures::{
    settings::settings,
    tasks::{
        TaskFolder,
        session,
    },
};
use co_messages::messages::mailroom::Mailroom;
use co_run::{
    Adder,
    Lane,
    Place,
    Runs,
    What,
};
use co_store::{
    store::Store,
    task::{
        TaskFile,
        Tasks as _,
    },
};
use co_watch::{
    duty::Duty as _,
    runsover::RunsOver,
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::{
    duties::{
        self,
        DEVELOPER,
    },
    places::Leaves as _,
};

const TASK: &str = "T-0001";
const NOW: &str = "2026-12-22T14:00:00Z";

/// A task whose rows wait for runs of a queue, and the duty that looks for their ends.
struct Desk {
    tasks: TaskFolder,
    company: duties::Desk,
    _queue: TempDir,
    duty: RunsOver,
}

impl Desk {
    fn open(rows: &[&str]) -> Desk {
        let (tasks, company) = (TaskFolder::open(), duties::Desk::new());
        tasks.create("a tool", &session("local_lead"));
        let text = format!(
            "| task | owner | after | state |\n|---|---|---|---|\n{}\n",
            rows.join("\n")
        );
        let plan = tasks.root().join(TASK).join(TaskFile::Plan.to_string());
        std::fs::write(plan, text).expect("a plan");
        let queue = tempfile::tempdir().expect("a folder");
        let duty = RunsOver {
            runs: Runs::at(queue.path()).expect("a queue"),
            store: Arc::new(Store::folder(tasks.root())),
            room: Arc::clone(&company.room),
            settings: settings(StaffLimits::default()),
        };
        Desk {
            tasks,
            company,
            _queue: queue,
            duty,
        }
    }

    /// A run that waits for its turn; it is over once its place is dropped, as its process would end.
    fn run(&self) -> Place {
        let what = What {
            owner: "dry-peer".to_owned(),
            task: None,
            row: None,
            repo: None,
            clone: PathBuf::from("/work/engine"),
            folder: PathBuf::new(),
            commit: None,
            of_commit: false,
            tree: None,
            command: vec!["cargo".to_owned(), "test".to_owned()],
            lane: Lane::Main,
            front: None,
            alone: false,
            mac: None,
            server: None,
            public: false,
            part: None,
            in_turn: None,
            carries: Vec::new(),
            carried_by: None,
            picked: None,
            push: None,
            trial: false,
            adder: Adder::default(),
            github: None,
        };
        let now: Timestamp = NOW.parse().expect("a moment");
        self.duty.runs.add(what, At::from(now)).expect("a place")
    }

    /// One pass; the runs that the task's log has as over then, one for each time it says so.
    fn pass(&mut self) -> Vec<u64> {
        let tells = self
            .duty
            .pass(&mut (), NOW.parse().expect("a moment"))
            .expect("a pass");
        assert_eq!(tells, [], "the duty of the rows that waited tells");
        let task = Store::folder(self.tasks.root())
            .load(TASK)
            .expect("the task");
        let told: Vec<_> = task.events.iter().skip(1).collect();
        assert!(told.iter().all(|event| event.session == WATCHER));
        assert_eq!(
            told.len(),
            task.runs_over.len(),
            "each end stands there once"
        );
        task.runs_over.into_iter().collect()
    }
}

/// Breaks: record a run that still waits; record one again whose log has it; leave out one that the queue does not hold,
/// or that a row is held for; or look for one that an ended row waited for.
#[test]
fn a_run_that_a_row_waits_for_is_recorded_once_it_is_over() {
    let mut desk = Desk::open(&[
        "| Bake | dry-peer | run 1 | waiting |",
        "| Cool | dry-peer | | held (until run 2 is over) |",
        "| Sell | dry-peer | run 900 | waiting |",
        "| Past | dry-peer | run 901 | done |",
    ]);
    let (first, second) = (desk.run(), desk.run());
    assert_eq!((first.id(), second.id()), (1, 2));
    assert_eq!(desk.pass(), [900]);
    desk.duty.runs.leaves(first);
    assert_eq!(desk.pass(), [1, 900]);
    assert_eq!(desk.pass(), [1, 900]);
    desk.duty.runs.leaves(second);
    assert_eq!(desk.pass(), [1, 2, 900]);
}

/// Breaks: look only for the runs that rows name, and the ask stays out for good; bring back one whose run goes on; or say
/// that one the queue does not hold never comes.
#[test]
fn an_ask_parked_until_a_run_comes_back_at_its_end() {
    let mut desk = Desk::open(&[]);
    let (first, second) = (desk.run(), desk.run());
    let [over, _, unknown] = [
        ("M-200101", "run 1"),
        ("M-200102", "run 2"),
        ("M-200103", "run 900"),
    ]
    .map(|(id, need)| desk.company.parks(id, need));
    assert!(desk.pass().is_empty(), "no task records it");
    assert_eq!(desk.company.queue(), [unknown]);
    desk.duty.runs.leaves(first);
    assert!(desk.pass().is_empty());
    assert_eq!(desk.company.queue(), [over, unknown]);
    desk.duty.runs.leaves(second);
    let told = |mailroom: &Mailroom| {
        let unread = mailroom.inbox(DEVELOPER).unread();
        unread
            .filter(|sent| sent.sender == WATCHER)
            .map(|sent| sent.text.clone())
            .collect()
    };
    let told: Vec<String> = desk.company.room.read(told);
    assert_eq!(
        told,
        [("900", unknown), ("1", over)].map(|(run, ask)| format!(
            "`run {run}` is over. Back in your queue, parked until then: {ask}."
        ))
    );
}
