//! The writes that others hand over, applied together: one commit for all, an answer for each, and no look for edits by
//! hand while nobody else wrote.

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    sync::{
        Arc,
        Mutex,
        OnceLock,
        Weak,
    },
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Config,
    Created,
    Done,
    RunError,
    System,
};
use co_fixtures::{
    clock::Hands,
    store::{
        self,
        GitStore,
    },
    tasks::{
        REPO,
        TaskFolder,
        session,
        step,
    },
};
use co_github::NoCarry;
use co_store::{
    store::{
        Hand,
        Handed,
        MARK,
        ReadStore,
        Store,
        StoreError,
        Way,
        Write,
        Writer,
    },
    task::{
        LoadError,
        Step,
        Task,
    },
};
use co_sys::Used;
use jiff::SignedDuration;

use crate::handed::{
    Line,
    Wrong,
};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The log that each line goes to.
const LOG: &str = "gripes/events.jsonl";

/// Takes each write in and applies none.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Vec<Handed>>>);

impl Way for Kept {
    fn hand(&self, handed: &Handed) -> Result<Hand, StoreError> {
        self.0.lock().expect("the list").push(handed.clone());
        Ok(Hand::Kept)
    }
}

/// Runs git, notes which, and fails the first call of each of `fails`.
#[derive(Clone, Default)]
struct Gits {
    ran: Arc<Mutex<Vec<String>>>,
    fails: Arc<Mutex<Vec<&'static str>>>,
}

impl Gits {
    /// Which ran since the last ask.
    fn ran(&self) -> Vec<String> {
        std::mem::take(&mut self.ran.lock().expect("the list"))
    }

    /// Whether one of them looked at the whole store.
    fn looked(&self) -> bool {
        self.ran().iter().any(|args| args.contains(" status "))
    }
}

impl CommandRunner for Gits {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let args = format!("{} ", command.argv().join(" "));
        let mut fails = self.fails.lock().expect("the call");
        if let Some(at) = fails.iter().position(|call| args.contains(call)) {
            fails.remove(at);
            return Err(RunError::Timeout {
                program: "git".to_owned(),
                deadline: std::time::Duration::from_secs(60),
            });
        }
        drop(fails);
        self.ran.lock().expect("the list").push(args);
        System::default().run(command)
    }
}

trait Decides {
    /// A line that a command decided over this store.
    fn line(&self, text: &'static str) -> Outcome<Handed> {
        self.decided(|write| write.add_rows(&[Line { text }], text))
    }

    /// What `decide` makes, handed over and not applied.
    fn decided(
        &self,
        decide: impl FnMut(&mut Write<'_>) -> Result<(), StoreError>,
    ) -> Outcome<Handed>;
}

impl Decides for GitStore {
    fn decided(
        &self,
        decide: impl FnMut(&mut Write<'_>) -> Result<(), StoreError>,
    ) -> Outcome<Handed> {
        let kept = Kept::default();
        self.store().handing(kept.clone()).write(decide)?;
        let handed = kept.0.lock().expect("the list").pop();
        Ok(handed.ok_or("a write")?)
    }
}

trait TakesAll {
    /// Applies `all` with no refusal.
    fn take_each(&self, all: &[Handed]) -> Vec<Result<Hand, Wrong>>;
}

impl TakesAll for Store {
    fn take_each(&self, all: &[Handed]) -> Vec<Result<Hand, Wrong>> {
        self.take_all(all, |_, _| Ok(()))
    }
}

/// Breaks: make a commit for each write; let one that is refused, or stale, take the others down; or judge a write by the
/// store without those before it.
#[test]
fn writes_that_came_together_land_in_one_commit_and_each_has_its_answer() -> Outcome {
    let git = GitStore::open();
    let reads = |text| {
        git.decided(move |write| {
            write.read_log("gripes")?;
            write.add_rows(&[Line { text }], text)
        })
    };
    let all = [
        git.line("one")?,
        git.line("no")?,
        reads("late")?,
        git.line("two")?,
    ];
    let before = git.subjects().len();
    let made = git.store().take_all(&all, |at, _| match at {
        1 => Err(Wrong::Refused),
        _ => Ok(()),
    });

    assert!(
        matches!(
            made.as_slice(),
            [
                Ok(Hand::Kept),
                Err(Wrong::Refused),
                Ok(Hand::Moved(_)),
                Ok(Hand::Kept)
            ]
        ),
        "{made:?}"
    );
    assert_eq!(git.subjects().len(), before + 1);
    assert_eq!(
        git.committed(LOG),
        "{\"text\": \"one\"}\n{\"text\": \"two\"}\n"
    );
    assert_eq!(git.status(), "");
    Ok(())
}

/// Breaks: answer the commit's failure to each; or leave on the disk what the failed commit held, and each line stands
/// twice.
#[test]
fn where_the_one_commit_fails_each_write_lands_by_itself() -> Outcome {
    let git = GitStore::open();
    let gits = Gits::default();
    let store = git.store_with(gits.clone());
    let all = [git.line("one")?, git.line("two")?];
    let before = git.subjects().len();
    gits.fails.lock().expect("the call").push(" fast-import ");
    let made = store.take_each(&all);

    assert!(
        made.iter().all(|one| matches!(one, Ok(Hand::Kept))),
        "{made:?}"
    );
    assert_eq!(git.subjects().len(), before + 2);
    assert_eq!(
        git.committed(LOG),
        "{\"text\": \"one\"}\n{\"text\": \"two\"}\n"
    );
    assert_eq!(git.status(), "");
    Ok(())
}

/// git fails, and the store can't be looked at after it either, so nothing puts the disk right later. Break: take the writes
/// back from the first to the last, and the first one's line stays on the disk though its writer hears that it failed.
#[test]
fn writes_that_fail_together_leave_none_of_their_lines() -> Outcome {
    let git = GitStore::open();
    let gits = Gits::default();
    let store = git.store_with(gits.clone()).applying();
    store.take_each(&[git.line("zero")?]);
    let all = [git.line("one")?, git.line("two")?];
    let calls = [" fast-import ", " status ", " status "];
    gits.fails.lock().expect("the calls").extend(calls);
    let made = store.take_each(&all);

    assert!(
        made.iter().all(|one| matches!(one, Err(Wrong::Store(_)))),
        "{made:?}"
    );
    let log = fs::read_to_string(git.root().join(LOG))?;
    assert_eq!(log, "{\"text\": \"zero\"}\n");

    assert!(
        store
            .take_each(&all)
            .iter()
            .all(|one| matches!(one, Ok(Hand::Kept)))
    );
    assert_eq!(
        git.committed(LOG),
        "{\"text\": \"zero\"}\n{\"text\": \"one\"}\n{\"text\": \"two\"}\n"
    );
    assert_eq!(git.status(), "");
    Ok(())
}

/// Reads every task of a store while git commits a write of it, and fails that commit.
#[derive(Clone, Default)]
struct ReadsMeanwhile {
    store: Arc<OnceLock<Weak<ReadStore>>>,
    saw: Arc<Mutex<Vec<usize>>>,
}

impl CommandRunner for ReadsMeanwhile {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let commits = command.argv().iter().any(|arg| arg == "fast-import");
        let store = self.store.get().filter(|_| commits);
        if let Some(store) = store.and_then(Weak::upgrade) {
            let index = store.index().expect("the tasks");
            let steps = index.tasks().map(|task| task.events.len());
            self.saw.lock().expect("the list").extend(steps);
            return Err(RunError::Timeout {
                program: "git".to_owned(),
                deadline: std::time::Duration::from_secs(60),
            });
        }
        System::default().run(command)
    }
}

/// Break: take a log that got shorter for one with no new line, and the index keeps the line of a write whose writer hears
/// that it failed.
#[test]
fn the_index_holds_no_line_of_a_write_that_failed_after_it_was_laid() -> Outcome {
    let git = GitStore::open();
    let reads = ReadsMeanwhile::default();
    let store = git.store_with(reads.clone()).applying();
    let (build, by) = (Build::compiled(), session("manager"));
    let routing = Config::load(&build)?.routing;
    let mut writer = Writer {
        session: &by,
        routing: &routing,
        carry: &mut NoCarry,
    };
    let created = Created {
        title: "Ship it".to_owned(),
        repos: vec![REPO.into()],
        differs: None,
    };
    let task =
        store.write(|write| write.create(created.clone(), "", writer.again(), &build))?;
    let events = || -> Outcome<usize> {
        let index = store.index()?;
        Ok(index.task(&task.id.parse()?).ok_or("no task")?.events.len())
    };
    assert_eq!(events()?, 1);
    let read = Arc::downgrade(store.reading());
    reads.store.set(read).map_err(|_| "set before")?;
    let taken = |_: &Task| Ok::<_, LoadError>(step(Step::Triage, "small"));
    assert!(store.append(&task.id, taken, writer, None).is_err());
    assert!(reads.saw.lock().expect("the list").contains(&2));
    assert_eq!(events()?, 1);
    Ok(())
}

/// Breaks: look at each write; or go by what is kept after another program wrote.
#[test]
fn the_one_who_applies_looks_again_only_once_another_wrote() -> Outcome {
    let git = GitStore::open();
    let gits = Gits::default();
    let store = git.store_with(gits.clone()).applying();
    store.take_each(&[git.line("one")?]);
    assert!(gits.looked(), "its first write");
    store.take_each(&[git.line("two")?]);
    store.take_each(&[git.line("three")?, git.line("four")?]);
    assert!(!gits.looked(), "nobody else wrote");

    let page = git.root().join("wishes.md");
    fs::write(&page, "By hand.\n")?;
    let direct = git.store();
    direct.write(|write| write.add_rows(&[Line { text: "theirs" }], "theirs"))?;
    store.take_each(&[git.line("five")?]);
    assert!(gits.looked(), "another program wrote");
    store.take_each(&[git.line("six")?]);
    assert!(!gits.looked(), "nobody else wrote since");
    assert_eq!(git.committed(LOG).lines().count(), 7);
    assert_eq!(git.committed("wishes.md"), "By hand.\n");
    assert_eq!(git.status(), "");
    Ok(())
}

/// A log edited by hand is no last commit's, and the write that adds to it finds that. Breaks: refuse the write; or commit
/// the edit with it.
#[test]
fn an_edit_of_a_log_that_nobody_looked_for_is_dropped_by_the_next_write_to_it() -> Outcome
{
    let git = GitStore::open();
    let store = git.store().applying();
    store.take_each(&[git.line("one")?]);
    for all in [
        vec![git.line("two")?],
        vec![git.line("three")?, git.line("four")?],
    ] {
        let log = git.root().join(LOG);
        let forged = fs::read_to_string(&log)? + "{\"text\": \"forged\"}\n";
        fs::write(&log, forged)?;
        let made = store.take_each(&all);
        assert!(
            made.iter().all(|one| matches!(one, Ok(Hand::Kept))),
            "{made:?}"
        );
    }
    let held = git.committed(LOG);
    assert_eq!(held.lines().count(), 4, "{held}");
    assert!(!held.contains("forged"), "{held}");
    assert_eq!(git.status(), "");
    Ok(())
}

/// No other program writes, and somebody edits a page by hand. Break: go by what the last write left for ever, and the edit
/// is in no commit.
#[test]
fn an_edit_by_hand_is_committed_by_a_write_a_minute_after_the_last_look() -> Outcome {
    let git = GitStore::open();
    let gits = Gits::default();
    let clock = Hands::at("2026-12-17T10:00:00Z".parse()?);
    let store = git.store_with(gits.clone()).with_clock(clock.clone());
    let store = store.applying();
    store.take_each(&[git.line("one")?]);
    assert!(gits.looked(), "its first write");
    fs::write(git.root().join("wishes.md"), "By hand.\n")?;
    for text in ["two", "three"] {
        clock.pass(SignedDuration::from_secs(29));
        store.take_each(&[git.line(text)?]);
        assert!(!gits.looked(), "{text}");
    }
    clock.pass(SignedDuration::from_secs(2));
    store.take_each(&[git.line("four")?]);
    assert!(gits.looked(), "a minute after the first");
    assert_eq!(git.committed("wishes.md"), "By hand.\n");
    assert_eq!(git.status(), "");
    Ok(())
}

/// Breaks, each in turn: look at each log at each ask; go by what is kept after another program wrote; or never look for an
/// edit by hand, or only at the next write.
#[test]
fn the_one_who_applies_looks_at_the_logs_again_once_another_wrote_or_a_minute_went()
-> Outcome {
    let desk = TaskFolder::open();
    let by = session("manager");
    let task = desk.create("Ship it", &by);
    let id = task.id.parse()?;
    let store = Store::folder(desk.root()).with_clock(desk.clock().clone());
    let store = store.applying();
    let events = || -> Outcome<usize> {
        Ok(store.index()?.task(&id).ok_or("no task")?.events.len())
    };
    assert_eq!(events()?, 1);
    let looks = Used::so_far().looks;
    assert_eq!(events()?, 1);
    assert_eq!(Used::so_far().looks, looks, "nobody wrote");

    desk.append(&task.id, &by, step(Step::Triage, "small"), None)?;
    assert_eq!(events()?, 2, "another program wrote");
    let log = desk.root().join(&task.id).join("events.jsonl");
    let held = fs::read_to_string(&log)?;
    let last = held.lines().last().ok_or("no event")?;
    fs::write(&log, format!("{held}{last}\n"))?;
    desk.clock().pass(SignedDuration::from_secs(59));
    assert_eq!(events()?, 2, "within a minute");
    desk.clock().pass(SignedDuration::from_secs(1));
    assert_eq!(events()?, 3, "a minute after the last look");
    Ok(())
}

/// A repair moves the branch and its mark without the store's lock. Break: go by the lock's number alone.
#[test]
fn a_branch_that_a_repair_moved_is_looked_at_again() -> Outcome {
    let git = GitStore::open();
    let gits = Gits::default();
    let store = git.store_with(gits.clone()).applying();
    store.take_each(&[git.line("one")?]);
    store::git(
        git.root(),
        &["commit", "-q", "--allow-empty", "-m", "a repair"],
    );
    store::git(git.root(), &["update-ref", MARK, "HEAD"]);
    gits.ran();
    store.take_each(&[git.line("two")?]);
    assert!(gits.looked());
    assert_eq!(git.committed(LOG).lines().count(), 2);
    assert_eq!(git.status(), "");
    Ok(())
}

/// Break: let the lock go as after a whole write, and the next one takes what a failed one left for its own.
#[test]
fn a_write_that_did_not_get_onto_the_disk_leaves_the_store_to_settle() -> Outcome {
    let git = GitStore::open();
    let gits = Gits::default();
    let store = git.store_with(gits.clone()).applying();
    store.take_each(&[git.line("one")?]);
    let (log, lost) = (git.root().join(LOG), git.line("lost")?);
    fs::set_permissions(&log, fs::Permissions::from_mode(0o444))?;
    let made = store.take_each(&[lost]);
    fs::set_permissions(&log, fs::Permissions::from_mode(0o644))?;
    assert!(
        matches!(made.as_slice(), [Err(Wrong::Store(_))]),
        "{made:?}"
    );
    let number: u64 = fs::read_to_string(git.root().join(".lock"))?
        .trim()
        .parse()?;
    assert_eq!(number % 2, 1, "the store may not be whole");
    gits.ran();
    store.take_each(&[git.line("two")?]);
    assert!(gits.looked());
    assert_eq!(
        git.committed(LOG),
        "{\"text\": \"one\"}\n{\"text\": \"two\"}\n"
    );
    assert_eq!(git.status(), "");
    Ok(())
}

/// git fails, and does not say either whether it committed. Break: answer that each write is kept, or write each again.
#[test]
fn where_nobody_knows_whether_the_commit_stands_each_write_says_so() -> Outcome {
    let git = GitStore::open();
    let gits = Gits::default();
    let store = git.store_with(gits.clone());
    let all = [git.line("one")?, git.line("no")?, git.line("two")?];
    let calls = [" fast-import ", " ls-tree "];
    gits.fails.lock().expect("the calls").extend(calls);
    let made = store.take_all(&all, |at, _| match at {
        1 => Err(Wrong::Refused),
        _ => Ok(()),
    });
    assert!(
        matches!(
            made.as_slice(),
            [
                Err(Wrong::Store(StoreError::MayStand { .. })),
                Err(Wrong::Refused),
                Err(Wrong::Store(StoreError::MayStand { .. }))
            ]
        ),
        "{made:?}"
    );
    store.take_each(&[git.line("three")?]);
    assert_eq!(git.status(), "");
    Ok(())
}
