//! The members' folders of finished work: what a round is told of the work that goes on, and who is asked what, once.

use std::{
    collections::BTreeMap,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    PrRow,
    Refusal,
};
use co_disk::{
    Asks,
    Ends,
    EndsFolders,
    Round,
    Work,
};
use co_fixtures::{
    github::FakeGitHub,
    tasks::{
        linked,
        pull,
        session,
    },
};
use co_github::GitHub;
use co_run::{
    Runs,
    What,
};
use co_watch::{
    duty::Passed,
    finishedfolders::FinishedFolders,
};
use tempfile::TempDir;

use crate::duties::Desk;

const TASK: &str = "T-0001";
const DEVELOPER: &str = "local_developer";
const LEAD: &str = "local_team-lead";
const NOW: &str = "2026-12-18T00:00:00+00:00";
const PULL: &str = "https://github.com/acme/engine/pull/7";

/// Rounds that come to what a test says, and what the last was told.
#[derive(Default)]
struct Rounds {
    asks: Mutex<Vec<Asks>>,
    ends: Mutex<Vec<Ends>>,
    only_names: Mutex<bool>,
    told: Mutex<(Work, BTreeMap<String, u64>)>,
}

impl EndsFolders for Rounds {
    fn round(
        &self,
        work: &Work,
        asked: &BTreeMap<String, u64>,
        _: &dyn GitHub,
    ) -> Result<Option<Round>, Refusal> {
        *self.told.lock().expect("one at a time") = (work.clone(), asked.clone());
        Ok(Some(Round {
            at: NOW.parse().expect("a moment"),
            only_names: *self.only_names.lock().expect("one at a time"),
            ends: self.ends.lock().expect("one at a time").clone(),
            asks: self.asks.lock().expect("one at a time").clone(),
            stays: Vec::new(),
        }))
    }
}

struct Case {
    desk: Desk,
    rounds: Arc<Rounds>,
    folder: TempDir,
    runs: Runs,
    /// The members whose chats change their conversation.
    exchanged: Vec<&'static str>,
}

impl Case {
    fn new() -> Case {
        let desk = Desk::planned(&[
            ("A. Mend the brakes", "dry-developer", "open"),
            ("B. Paint", "dry-developer", "done"),
        ]);
        let folder = tempfile::tempdir().expect("a folder");
        let runs = Runs::at(folder.path().join("runs")).expect("a queue");
        Case {
            desk,
            rounds: Arc::default(),
            folder,
            runs,
            exchanged: Vec::new(),
        }
    }

    fn turn(&self) -> Passed {
        self.desk.at(NOW);
        let duties = self.desk.exchanging(&self.exchanged);
        duties.turn(&mut FinishedFolders {
            ends: Arc::clone(&self.rounds) as Arc<_>,
            github: Arc::new(FakeGitHub::default()),
            staff: Arc::clone(&self.desk.staff),
            store: Arc::clone(self.desk.store.reading()),
            runs: self.runs.clone(),
            sends: duties.sends.clone(),
        })
    }

    /// Whom a turn told what.
    fn told(&self) -> Vec<(String, String)> {
        let Passed::Told(ids) = self.turn() else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }

    fn asks(&self, folders: &[(&str, &str, u64, Option<&str>)]) {
        let asks = folders.iter().map(|(owner, name, ino, unsaved)| Asks {
            owner: (*owner).to_owned(),
            name: (*name).to_owned(),
            ino: *ino,
            unsaved: unsaved.map(str::to_owned),
            bytes: 2_000_000,
        });
        *self.rounds.asks.lock().expect("one at a time") = asks.collect();
    }
}

/// Breaks: ask of the same folder at each round; ask nobody of a new one under its name; or write to who left the staff.
#[test]
fn an_owner_is_asked_once_of_each_folder_in_one_message() {
    let case = Case::new();
    let numbers = ("dry-developer", "work/dry-developer/numbers", 4, None);
    let lost = Some("in no commit: brake.rs");
    case.asks(&[
        numbers,
        ("dry-developer", "work/dry-developer/engine", 5, lost),
        ("dry-gone", "work/dry-gone/engine", 6, lost),
    ]);
    let text = "**Say of each of these folders of yours whether it may go.** Its work is over, and what it holds is saved \
                nowhere else:\n\
                - `work/dry-developer/numbers`, 2 MB: no repository on GitHub has it\n\
                - `work/dry-developer/engine`, 2 MB: in no commit: brake.rs\n\
                An empty file `.co-done` in it lets it go with all it holds. A line in its file `.co-keep` says why it \
                stays. Without either it stays too, and you are not asked again.";
    assert_eq!(case.told(), [(DEVELOPER.to_owned(), text.to_owned())]);
    assert_eq!(case.told(), []);
    let asked = case.rounds.told.lock().expect("one at a time").1.clone();
    assert_eq!(asked.get(numbers.1), Some(&4));

    case.asks(&[("dry-developer", numbers.1, 9, None)]);
    assert_eq!(case.told().len(), 1);
}

/// Breaks: ask a lead of a worker's folder, which they can't judge; ask no lead of their own; or go on holding a folder as asked
/// of whose owner reads no letters any more, and no list names it.
#[test]
fn a_lead_is_asked_of_their_own_folders_alone() {
    let mut case = Case::new();
    let numbers = ("dry-developer", "work/dry-developer/numbers", 4, None);
    case.asks(&[numbers]);
    assert_eq!(case.told().len(), 1);

    case.exchanged = vec![DEVELOPER];
    case.desk.works(&[], &[]);
    let own = ("dry-team-lead", "work/dry-team-lead/notes", 5, None);
    case.asks(&[numbers, own]);
    let told = case.told();
    let [(to, text)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(to, LEAD);
    assert!(text.contains(own.1) && !text.contains(numbers.1), "{text}");
    assert_eq!(case.told(), []);
    let asked = case.rounds.told.lock().expect("one at a time").1.clone();
    assert_eq!(asked, [(own.1.to_owned(), 5)].into());
}

/// Break: send a list that no message can hold.
#[test]
fn a_message_names_a_few_and_counts_the_rest() {
    let case = Case::new();
    let names: Vec<String> = (0..23)
        .map(|nth| format!("work/dry-developer/{nth}"))
        .collect();
    let folders = names.iter().zip(1..);
    let folders = folders.map(|(name, ino)| ("dry-developer", name.as_str(), ino, None));
    case.asks(&folders.collect::<Vec<_>>());
    let told = case.told();
    let [(_, text)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(text.matches("no repository").count(), 20);
    assert!(text.contains("- and 3 smaller: `co disk --finished` names each\n"));
    assert_eq!(case.told(), [], "the others are named there");
}

/// Break: ask the owners before somebody read what would go.
#[test]
fn a_round_that_only_names_asks_nobody() {
    let case = Case::new();
    *case.rounds.only_names.lock().expect("one at a time") = true;
    case.asks(&[("dry-developer", "work/dry-developer/numbers", 4, None)]);
    assert_eq!(case.told(), []);
    *case.rounds.only_names.lock().expect("one at a time") = false;
    assert_eq!(case.told().len(), 1);
}

/// Breaks: leave out the work of an open row, or hold a folder for a row that is done; or forget who waits in the queue.
#[test]
fn a_round_is_told_of_the_work_that_goes_on() {
    let case = Case::new();
    let done = "https://github.com/acme/engine/pull/6";
    for (url, row) in [(PULL, "A"), (done, "B")] {
        let rows = PrRow {
            url: pull(url).into(),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        for event in [linked(url), rows.into()] {
            let task = &case.desk.tasks;
            task.append(TASK, &session(DEVELOPER), event, None)
                .expect("an event");
        }
    }
    let clone = case.folder.path().join("engine");
    fs::create_dir(&clone).expect("a clone");
    let what = What::of("dry-developer", &clone, ["cargo", "test"]);
    let place = case.runs.add(what, NOW.parse().expect("a moment"));
    let place = place.expect("a place");
    case.told();
    let work = case.rounds.told.lock().expect("one at a time").0.clone();
    assert_eq!(work.requests, [pull(PULL)].into());
    assert_eq!(work.queued, [clone.canonicalize().expect("it")].into());
    assert_eq!(work.rows, ["| A. Mend the brakes | dry-developer | open |"]);
    drop(place);
}

/// Break: go on where a plan did not read, and a folder goes whose row is open.
#[test]
fn no_round_begins_where_a_plan_does_not_read() {
    let case = Case::new();
    let plan = case.desk.store.root().join(TASK).join("plan.md");
    fs::set_permissions(&plan, Permissions::from_mode(0o000))
        .expect("nobody may read it");
    assert!(!matches!(case.turn(), Passed::Told(_)));
    let told = case.rounds.told.lock().expect("one at a time");
    assert_eq!(told.0.rows, [""; 0]);
}
