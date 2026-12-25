//! Each member hears once that its hold of the machine's queue began and how its run there ended.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use co_core::At;
use co_messages::members::KeptStaff;
use co_messages::messages::room::Part;
use co_run::{End, Entry, GRACE, Lane, Out, Place, Runs, What};
use co_watch::duty::Passed;
use co_watch::runends::RunEnds;
use jiff::{SignedDuration, Timestamp};
use tempfile::TempDir;

use crate::duties::Desk;

const NOW: &str = "2026-12-18T00:00:00+00:00";
const ADA: &str = "dry-ada";

/// A desk with one more member, and a queue.
struct Case {
    desk: Desk,
    folder: TempDir,
    runs: Runs,
}

impl Case {
    fn new() -> Case {
        let desk = Desk::planned(&[]);
        desk.hire("local_ada", ADA, "developer");
        desk.at(NOW);
        let folder = tempfile::tempdir().expect("a folder");
        let runs = Runs::at(folder.path()).expect("a queue");
        Case { desk, folder, runs }
    }

    fn add(&self, owner: &str) -> Place {
        self.add_command(owner, &["cargo", "test"])
    }

    fn add_command(&self, owner: &str, command: &[&str]) -> Place {
        let what = What {
            owner: owner.to_owned(),
            task: None,
            repo: None,
            clone: PathBuf::from("/work/engine"),
            folder: PathBuf::new(),
            commit: None,
            tree: None,
            command: command.iter().map(|word| (*word).to_owned()).collect(),
            lane: Lane::Main,
            front: None,
            alone: false,
            mac: None,
            server: None,
            part: None,
        };
        self.runs.add(what, now()).expect("a place")
    }

    /// Ends a run as its process does: its file says how, then its lock goes.
    fn end(&self, place: Place, end: End) {
        let mut entry: Entry = place.entry().clone();
        entry.ended = Some(now());
        entry.end = Some(end);
        let file = self.folder.path().join(format!("{}.json", entry.id));
        fs::write(file, serde_json::to_string(&entry).expect("a document")).expect("its file");
        drop(place);
    }

    /// Whom a pass told, and what.
    fn told(&self) -> Vec<(String, String)> {
        let staff = Arc::new(KeptStaff::of(Arc::clone(self.desk.store.reading())));
        let runs = self.runs.clone();
        let room = Arc::clone(&self.desk.room);
        let Passed::Told(ids) = self.desk.duties.turn(&mut RunEnds { runs, staff, room }) else {
            panic!("the pass did not run")
        };
        ids.into_iter()
            .map(|id| self.desk.room.logged(id))
            .map(|sent| (sent.to.join(" "), sent.text))
            .collect()
    }

    /// The notice of run `id`, which stands as `state`.
    fn notice(&self, id: u64, state: &str) -> Vec<(String, String)> {
        let log = self.runs.log(id);
        let text = format!("**Run {id} {state}:** `cargo test`; its output: {}", log.display());
        vec![("local_ada".to_owned(), text)]
    }
}

fn now() -> At {
    NOW.parse().expect("a moment")
}

/// Break, for the mark: leave it where it stands at a pass.
#[test]
fn a_member_hears_once_how_its_run_ended() {
    let case = Case::new();
    let before = case.add(ADA);
    case.end(before, End::Passed);
    // The queue is older than the duty: what was over by the first pass is no news.
    assert_eq!(case.told(), []);
    let waited = case.add(ADA);
    let moves = case.desk.room.moves(Part::Runs);
    assert_eq!(case.told(), []);
    assert!(case.desk.room.moves(Part::Runs) > moves);
    case.end(waited, End::Failed(Some(101)));
    assert_eq!(case.told(), case.notice(2, "failed, exit code 101"));
    assert_eq!(case.told(), []);
    // One that came and went between two passes.
    let quick = case.add(ADA);
    case.end(quick, End::Passed);
    assert_eq!(case.told(), case.notice(3, "passed"));
}

#[test]
fn a_member_hears_that_its_run_died() {
    let case = Case::new();
    let place = case.add(ADA);
    assert_eq!(case.told(), []);
    drop(place);
    assert_eq!(case.told(), case.notice(1, "died"));
}

#[test]
fn a_run_taken_out_is_told_unless_its_owner_did_it() {
    let case = Case::new();
    let places = [case.add(ADA), case.add(ADA)];
    assert_eq!(case.told(), []);
    for (place, by) in places.into_iter().zip([ADA, "dry-manager"]) {
        let out = Out {
            by: by.to_owned(),
            why: "answered".to_owned(),
            at: now(),
        };
        case.runs.take_out(place.id(), &out, GRACE).expect("it is out");
        drop(place);
    }
    assert_eq!(case.told(), case.notice(2, "taken out by dry-manager: answered"));
}

/// Breaks: tell it at each pass; or tell it before the hold's turn came.
#[test]
fn a_member_hears_once_that_its_hold_began() {
    let case = Case::new();
    let hold = case.add_command(ADA, &[]);
    assert_eq!(case.told(), [], "it waits");
    let mut entry: Entry = hold.entry().clone();
    entry.started = Some(now());
    entry.what.part = Some(SignedDuration::from_mins(20));
    let file = case.folder.path().join("1.json");
    fs::write(file, serde_json::to_string(&entry).expect("a document")).expect("its file");
    let end = At::from(Timestamp::from(now()) + SignedDuration::from_mins(20));
    let text = format!("**Your hold 1 of the queue has begun:** nothing starts here until {end}.");
    assert_eq!(case.told(), [("local_ada".to_owned(), text)]);
    assert_eq!(case.told(), []);
}

/// Break: write the command and the log for each run, and a hold's owner reads two empty marks and an empty log's path.
#[test]
fn a_hold_somebody_else_ended_is_told_without_a_command() {
    let case = Case::new();
    let hold = case.add_command(ADA, &[]);
    assert_eq!(case.told(), []);
    let out = Out {
        by: "dry-manager".to_owned(),
        why: "enough".to_owned(),
        at: now(),
    };
    case.runs.take_out(hold.id(), &out, GRACE).expect("it is out");
    drop(hold);
    let text = "**Run 1 taken out by dry-manager: enough.** It was your hold of the queue.";
    assert_eq!(case.told(), [("local_ada".to_owned(), text.to_owned())]);
}

/// Break: write the whole command, and a script fills the message.
#[test]
fn a_script_is_told_by_its_first_line() {
    let case = Case::new();
    let run = case.add_command(ADA, &["sh", "-c", "cd engine\ncargo test"]);
    assert_eq!(case.told(), []);
    case.end(run, End::Passed);
    let [(_, text)] = case.told().try_into().expect("one notice");
    assert!(
        text.starts_with("**Run 1 passed:** `sh -c cd engine …`; its output: "),
        "{text}"
    );
}

#[test]
fn a_run_of_nobody_on_the_staff_is_told_to_nobody() {
    let case = Case::new();
    let place = case.add("local_stranger");
    assert_eq!(case.told(), []);
    case.end(place, End::Passed);
    assert_eq!(case.told(), []);
}
