//! What each test of the main branch runs is recorded by a run of its own, when nobody waits for its place.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_callers::{
    Index,
    MainBranch,
    RECORD,
    Record,
    Sent,
    Shelf,
};
use co_core::{
    Build,
    Repo,
    Sha,
    System,
    Whole as _,
};
use co_fixtures::github::Repo as _;
use co_run::{
    Adder,
    End,
    Entry,
    InTurn,
    Lane,
    Place,
    Runs,
    What,
};
use co_watch::{
    callersindex::{
        Reviewed,
        UnderReview,
    },
    duty::Duty as _,
    recorded::{
        AddError,
        Adds,
        Kept,
        Recordings,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::{
    places::Leaves as _,
    runends::hint,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A record stands for one commit of main and for a day; the other machine has two places.
const LANES: &str = r#"
programs = []
away = 2

[record]
commits = 1
after = "24h"

[leaves]
machine = "server"
repositories = ["o/r"]
programs = ["co-recorder"]
unseen = []
threads = 1
"#;

/// A queue whose runs wait until the test says otherwise.
struct Queue {
    runs: Runs,
    places: Mutex<Vec<Place>>,
}

impl Adds for Queue {
    fn add(&self, what: What, now: Timestamp) -> Result<u64, AddError> {
        let place = self.runs.add(what, now.into())?;
        let run = place.id();
        self.places.lock().whole().push(place);
        Ok(run)
    }
}

impl Queue {
    fn write(&self, entry: &Entry) -> Outcome {
        let file = self.runs.folder().join(format!("{}.json", entry.id));
        Ok(fs::write(file, serde_json::to_string(entry)?)?)
    }

    /// The turn of `run` comes.
    fn begins(&self, run: u64) -> Outcome {
        let mut entry = self.runs.one(run)?.entry;
        entry.started = Some(entry.added);
        self.write(&entry)
    }

    /// `run` prints `output` and comes to `end`.
    fn ends(&self, run: u64, output: &str, end: End) -> Outcome {
        fs::write(self.runs.log(run), output)?;
        let mut entry = self.runs.one(run)?.entry;
        entry.ended = Some(entry.added);
        entry.end = Some(end);
        self.write(&entry)?;
        let mut places = self.places.lock().whole();
        let at = places.iter().position(|place| place.id() == run);
        self.runs.leaves(places.remove(at.ok_or("no such run")?));
        Ok(())
    }
}

/// The repositories with an open request.
struct Work(Mutex<BTreeSet<Repo>>);

impl Reviewed for Work {
    fn repositories(&self) -> BTreeSet<Repo> {
        self.0.lock().whole().clone()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        None
    }
}

struct World {
    folder: TempDir,
    repo: Repo,
    queue: Arc<Queue>,
    work: Arc<Work>,
    duty: Recordings,
    kept: Kept,
    now: Timestamp,
}

impl World {
    fn new() -> Outcome<World> {
        let folder = tempfile::tempdir()?;
        let repo: Repo = "o/r".parse()?;
        let build = folder.path().join("build");
        fs::create_dir_all(&build)?;
        fs::write(build.join("lanes.toml"), LANES)?;
        let runs = Runs::at(folder.path().join("runs"))?;
        let queue = Arc::new(Queue {
            runs: runs.clone(),
            places: Mutex::default(),
        });
        let work = Arc::new(Work(Mutex::new([repo.clone()].into())));
        let duty = Recordings {
            state: folder.path().join("state"),
            copies: folder.path().join("copies"),
            build: Build::at(&build),
            work: Arc::clone(&work) as Arc<dyn Reviewed>,
            runs,
            adds: Arc::clone(&queue) as Arc<dyn Adds>,
            is_under_way: false,
            lacking: BTreeSet::new(),
            looks: BTreeMap::new(),
        };
        let world = World {
            folder,
            repo,
            queue,
            work,
            duty,
            kept: Kept::default(),
            now: Timestamp::now(),
        };
        fs::create_dir_all(world.copy())?;
        world.copy().init("trunk");
        Ok(world)
    }

    fn copy(&self) -> PathBuf {
        let copies = self.folder.path().join("copies");
        copies.join(format!("{}.git", self.repo))
    }

    fn shelf(&self) -> Shelf {
        Shelf::of(&self.duty.state, &self.repo)
    }

    /// A new commit of main, whose index is there.
    fn merges(&self, text: &str) -> Outcome<Sha> {
        fs::write(self.copy().join("lib.rs"), text)?;
        let commit: Sha = self.copy().commit_all(text).parse()?;
        let index = format!(
            r#"{{"commit":"{commit}","items":[],"tests":{{"commit":"{commit}","files":[],"left_out":[],"lacks":[],"scripts":{{}},
                "links":{{"packages":{{}},"pieces":[]}}}}}}"#
        );
        self.shelf().keep(&Index::read(index.as_bytes())?, None)?;
        self.shelf().keep_main(&MainBranch::At(commit.clone()))?;
        Ok(commit)
    }

    /// A pass, `hours` after the last: the recording that goes on then, with its commit.
    fn pass(&mut self, hours: i64) -> Outcome<Option<(u64, Sha)>> {
        self.now += SignedDuration::from_hours(hours);
        self.duty.pass(&mut self.kept, self.now)?;
        let going = self.kept.under_way.as_ref();
        Ok(going.map(|going| (going.run, going.commit.clone())))
    }

    /// A member's run of `command` on the other machine.
    fn member_s(&self, command: &[&str]) -> Outcome<u64> {
        self.adds(command, None)
    }

    /// The same, which gets the words of `in_turn`.
    fn adds(&self, command: &[&str], in_turn: Option<InTurn>) -> Outcome<u64> {
        let what = What {
            owner: "ada".to_owned(),
            adder: Adder::default(),
            task: None,
            row: None,
            repo: Some(self.repo.clone()),
            clone: PathBuf::from("/work/r"),
            folder: PathBuf::new(),
            commit: None,
            of_commit: false,
            tree: None,
            command: command.iter().map(|word| (*word).to_owned()).collect(),
            lane: Lane::Away,
            front: None,
            alone: false,
            mac: None,
            server: None,
            public: false,
            part: None,
            carries: Vec::new(),
            carried_by: None,
            in_turn,
            picked: None,
            push: None,
            trial: false,
            github: None,
        };
        Ok(self.queue.add(what, self.now)?)
    }

    /// The commit whose record is the newest.
    fn recorded(&self, main: &Sha) -> Outcome<Option<Sha>> {
        let shelf = self.shelf();
        let look = shelf.recorded(&self.copy(), main, None, &System::default())?;
        Ok(look.recorded.last.map(|last| last.commit))
    }
}

trait Recorded {
    /// What the program prints for this commit.
    fn output(&self) -> String;
}

impl Recorded for Sha {
    fn output(&self) -> String {
        let record = Record {
            version: RECORD,
            commit: self.clone(),
            functions: Vec::new(),
            tests: [].into(),
            skipped: BTreeSet::new(),
        };
        format!("building\n{}", Sent(&record))
    }
}

/// Breaks: read the output of whichever run has the command; record a commit again whose record is there.
#[test]
fn the_record_that_its_own_run_printed_is_kept() -> Outcome {
    let mut world = World::new()?;
    let main = world.merges("one")?;
    let theirs = world.member_s(&["co-recorder", main.as_str()])?;
    world.queue.ends(theirs, &main.output(), End::Passed)?;
    let (run, commit) = world.pass(0)?.ok_or("no recording")?;
    assert_eq!((&commit, world.recorded(&main)?), (&main, None));
    let what = world.queue.runs.one(run)?.entry.what;
    assert_eq!(
        (what.owner.as_str(), what.lane, what.said()),
        ("co", Lane::Away, format!("co-recorder {main}"))
    );
    world.queue.ends(run, &main.output(), End::Passed)?;
    assert_eq!(world.pass(0)?, None);
    assert_eq!(world.recorded(&main)?, Some(main));
    assert_eq!(world.pass(48)?, None);
    Ok(())
}

/// Breaks: ask a machine for a run of a program that it lacks; or tell of that no more once it was told, or never.
#[test]
fn a_machine_without_the_program_is_asked_for_nothing() -> Outcome {
    let mut world = World::new()?;
    world.merges("one")?;
    let lanes = world.folder.path().join("build/lanes.toml");
    let without = LANES.replace("[\"co-recorder\"]", "[\"cargo test\"]");
    fs::write(&lanes, without)?;
    assert_eq!(world.pass(48)?, None);
    assert_eq!(world.duty.lacking, [world.repo.clone()].into());
    fs::write(&lanes, LANES)?;
    assert!(world.pass(0)?.is_some());
    assert_eq!(world.duty.lacking, BTreeSet::new());
    Ok(())
}

/// Breaks: count the commits after the record wrongly; start while somebody waits; stay while somebody waits and no place is
/// free; give way though a place is free.
#[test]
fn a_recording_goes_while_nobody_waits() -> Outcome {
    let mut world = World::new()?;
    let first = world.merges("one")?;
    let (run, _) = world.pass(0)?.ok_or("no recording")?;
    world.queue.ends(run, &first.output(), End::Passed)?;
    world.merges("two")?;
    assert_eq!(world.pass(1)?, None, "one commit may come after the record");
    let main = world.merges("three")?;
    let theirs = world.member_s(&["cargo", "test"])?;
    assert_eq!(world.pass(0)?, None, "a run waits");
    world.queue.begins(theirs)?;
    let going = world.pass(0)?;
    assert_eq!(going.as_ref().map(|(_, commit)| commit), Some(&main));
    let (run, _) = going.clone().ok_or("no recording")?;
    let next = world.member_s(&["cargo", "test"])?;
    assert_eq!(world.pass(0)?, going, "a place is free");
    world.queue.begins(run)?;
    assert_eq!(world.pass(0)?, None, "it gives way");
    assert!(!matches!(
        world.queue.runs.one(run)?.state,
        co_run::State::Running
    ));
    world.queue.begins(next)?;
    assert_ne!(world.pass(0)?, None, "it begins anew");
    Ok(())
}

/// Breaks: count a run that nobody waits for among those that wait, where a recording may start, or where one gives way.
#[test]
fn a_recording_gives_no_way_to_a_run_that_nobody_waits_for() -> Outcome {
    let mut world = World::new()?;
    let first = world.merges("one")?;
    let (run, _) = world.pass(0)?.ok_or("no recording")?;
    world.queue.ends(run, &first.output(), End::Passed)?;
    world.merges("two")?;
    world.merges("three")?;
    let theirs = world.member_s(&["cargo", "test"])?;
    world.queue.begins(theirs)?;
    world.adds(&["forge", "test"], Some(hint()))?;
    let going = world.pass(1)?;
    let (run, _) = going.clone().ok_or("no recording")?;
    world.queue.begins(run)?;
    assert_eq!(world.pass(0)?, going, "every place is taken");
    Ok(())
}

/// Breaks: have the one whose record is a day old give way, or let each after it stay too.
#[test]
fn one_recording_a_day_keeps_its_place() -> Outcome {
    let mut world = World::new()?;
    let main = world.merges("one")?;
    let waits = [
        world.member_s(&["cargo", "test"])?,
        world.member_s(&["cargo", "test"])?,
        world.member_s(&["cargo", "test"])?,
    ];
    let going = world.pass(0)?;
    assert_eq!(going.as_ref().map(|(_, commit)| commit), Some(&main));
    world.queue.begins(waits[0])?;
    world.queue.begins(waits[1])?;
    assert_eq!(world.pass(0)?, going);
    let (run, _) = going.ok_or("no recording")?;
    world.queue.ends(run, "", End::Failed(Some(1)))?;
    world.merges("two")?;
    assert_eq!(world.pass(0)?, None);
    assert_ne!(world.pass(24)?, None);
    Ok(())
}

/// Breaks: try a commit again that gave none, or the next one at once; or never again one whose run did not come to it.
#[test]
fn a_commit_that_gave_no_record_is_not_tried_again() -> Outcome {
    let mut world = World::new()?;
    let first = world.merges("one")?;
    let (run, _) = world.pass(0)?.ok_or("no recording")?;
    world.queue.ends(run, "", End::Refused)?;
    assert_eq!(world.pass(0)?, None);
    // It has its place still to come, whoever waits.
    world.member_s(&["cargo", "test"])?;
    let (run, commit) = world.pass(1)?.ok_or("no recording")?;
    assert_eq!(commit, first);
    let cut = first.output().replace("co-recorder: ends", "");
    world.queue.ends(run, &cut, End::Passed)?;
    assert_eq!(world.pass(0)?, None);
    assert_eq!(world.recorded(&first)?, None);
    let second = world.merges("two")?;
    assert_eq!(world.pass(23)?, None);
    let (run, commit) = world.pass(1)?.ok_or("no recording")?;
    assert_eq!(commit, second);
    world.queue.ends(run, "", End::Failed(Some(127)))?;
    assert_eq!(world.pass(0)?, None);
    assert_eq!(world.pass(48)?, None, "the rest is over");
    Ok(())
}

/// Breaks: ask again within a day for a recording of a repository that no setting names and whose machine lacks the program, or
/// have the others wait for it.
#[test]
fn a_repository_whose_machine_lacks_the_program_rests() -> Outcome {
    let mut world = World::new()?;
    let main = world.merges("one")?;
    let named = std::mem::replace(&mut world.repo, "a/unnamed".parse()?);
    world.work.0.lock().whole().insert(world.repo.clone());
    fs::create_dir_all(world.copy())?;
    world.copy().init("trunk");
    let theirs = world.merges("another")?;
    let (run, commit) = world.pass(0)?.ok_or("no recording")?;
    assert_eq!(commit, theirs);
    world
        .queue
        .ends(run, "co-recorder: not found", End::Failed(Some(127)))?;
    world.merges("a later one")?;
    world.repo = named;
    let (run, commit) = world.pass(0)?.ok_or("no recording")?;
    assert_eq!(commit, main);
    world.queue.ends(run, &main.output(), End::Passed)?;
    assert_eq!(world.pass(23)?, None);
    Ok(())
}

/// Break: end the pass at a repository that fails.
#[test]
fn a_repository_that_fails_holds_back_no_other() -> Outcome {
    let mut world = World::new()?;
    let main = world.merges("one")?;
    let named = std::mem::replace(&mut world.repo, "a/gone".parse()?);
    world.work.0.lock().whole().insert(world.repo.clone());
    fs::create_dir_all(world.copy())?;
    world.copy().init("trunk");
    world.merges("another")?;
    fs::remove_dir_all(world.copy())?;
    world.repo = named;
    let (_, commit) = world.pass(0)?.ok_or("no recording")?;
    assert_eq!(commit, main);
    Ok(())
}

/// Breaks: take the recording itself for a run that waits, once all places are taken.
#[test]
fn a_recording_does_not_give_way_to_itself() -> Outcome {
    let mut world = World::new()?;
    let first = world.merges("one")?;
    let (run, _) = world.pass(0)?.ok_or("no recording")?;
    world.queue.ends(run, &first.output(), End::Passed)?;
    world.merges("two")?;
    world.merges("three")?;
    for _ in 0..2 {
        let theirs = world.member_s(&["cargo", "test"])?;
        world.queue.begins(theirs)?;
    }
    let going = world.pass(1)?;
    assert_ne!(going, None);
    assert_eq!(world.pass(0)?, going);
    Ok(())
}

/// Breaks: count a record whose list of tests is gone, which picks nothing; or ask git again where nothing moved.
#[test]
fn a_record_counts_with_its_list_and_is_looked_at_once() -> Outcome {
    let mut world = World::new()?;
    let first = world.merges("one")?;
    let (run, _) = world.pass(0)?.ok_or("no recording")?;
    world.queue.ends(run, &first.output(), End::Passed)?;
    let second = world.merges("two")?;
    assert_eq!(world.pass(0)?, None);

    let aside = world.folder.path().join("aside");
    fs::rename(world.copy(), &aside)?;
    assert_eq!(world.pass(1)?, None, "git is not asked");
    fs::rename(&aside, world.copy())?;

    let list = format!("state/indexes/o/r/{first}.tests-4.gz");
    fs::remove_file(world.folder.path().join(list))?;
    let going = world.pass(0)?;
    assert_eq!(going.map(|(_, commit)| commit), Some(second));
    Ok(())
}

/// Breaks: add another run where the daemon ended before it kept the number of its own; or take a member's for it.
#[test]
fn a_new_daemon_goes_on_with_the_run_of_the_last() -> Outcome {
    let mut world = World::new()?;
    let main = world.merges("one")?;
    world.member_s(&["co-recorder", main.as_str()])?;
    let going = world.pass(0)?;
    assert_eq!(world.pass(0)?, going);
    world.kept = Kept::default();
    assert_eq!(world.pass(0)?, going);
    assert_eq!(world.queue.places.lock().whole().len(), 2);
    Ok(())
}
