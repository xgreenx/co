//! The writes that others hand over, applied together: one commit for all, an answer for each, and no look for edits by
//! hand while nobody else wrote.

use std::{
    fs,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    System,
};
use co_fixtures::store::GitStore;
use co_store::{
    log::LogRow,
    store::{
        Hand,
        Handed,
        NotOurs,
        Store,
        StoreError,
        Way,
        Write,
    },
};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The log that each line goes to.
const LOG: &str = "gripes/events.jsonl";

#[derive(serde::Serialize)]
struct Line {
    text: &'static str,
}

impl LogRow for Line {
    const FOLDER: &'static str = "gripes";
}

/// Takes each write in and applies none.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Vec<Handed>>>);

impl Way for Kept {
    fn hand(&self, handed: &Handed) -> Result<Option<Hand>, StoreError> {
        self.0.lock().expect("the list").push(handed.clone());
        Ok(Some(Hand::Kept))
    }
}

#[derive(Debug, thiserror::Error)]
enum Wrong {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Shape(#[from] NotOurs),
    #[error("not yours")]
    Refused,
}

/// Runs git, notes which, and fails the first call of `fails`.
#[derive(Clone, Default)]
struct Gits {
    ran: Arc<Mutex<Vec<String>>>,
    fails: Arc<Mutex<Option<&'static str>>>,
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
        if fails.is_some_and(|call| args.contains(call)) {
            *fails = None;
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

/// A line that a command decided over `git`'s store.
fn line(git: &GitStore, text: &'static str) -> Outcome<Handed> {
    decided(git, |write| write.add_rows(&[Line { text }], text))
}

/// What `decide` makes, handed over and not applied.
fn decided(
    git: &GitStore,
    decide: impl FnMut(&mut Write<'_>) -> Result<(), StoreError>,
) -> Outcome<Handed> {
    let kept = Kept::default();
    git.store().handing(kept.clone()).write(decide)?;
    let handed = kept.0.lock().expect("the list").pop();
    Ok(handed.ok_or("a write")?)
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
        decided(&git, move |write| {
            write.read_log("gripes")?;
            write.add_rows(&[Line { text }], text)
        })
    };
    let all = [
        line(&git, "one")?,
        line(&git, "no")?,
        reads("late")?,
        line(&git, "two")?,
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
    let all = [line(&git, "one")?, line(&git, "two")?];
    let before = git.subjects().len();
    *gits.fails.lock().expect("the call") = Some(" fast-import ");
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

/// Breaks: look at each write; or go by what is kept after another program wrote.
#[test]
fn the_one_who_applies_looks_again_only_once_another_wrote() -> Outcome {
    let git = GitStore::open();
    let gits = Gits::default();
    let store = git.store_with(gits.clone()).applying();
    store.take_each(&[line(&git, "one")?]);
    assert!(gits.looked(), "its first write");
    store.take_each(&[line(&git, "two")?]);
    store.take_each(&[line(&git, "three")?, line(&git, "four")?]);
    assert!(!gits.looked(), "nobody else wrote");

    let page = git.root().join("wishes.md");
    fs::write(&page, "By hand.\n")?;
    let direct = git.store();
    direct.write(|write| write.add_rows(&[Line { text: "theirs" }], "theirs"))?;
    store.take_each(&[line(&git, "five")?]);
    assert!(gits.looked(), "another program wrote");
    store.take_each(&[line(&git, "six")?]);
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
    store.take_each(&[line(&git, "one")?]);
    for all in [
        vec![line(&git, "two")?],
        vec![line(&git, "three")?, line(&git, "four")?],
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
