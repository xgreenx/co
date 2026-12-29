//! Whether one commit holds another, asked of real repositories.

use std::{
    cell::Cell,
    fs,
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Ancestry,
    Command,
    CommandRunner,
    Done,
    Env,
    Fork,
    Holds,
    RunError,
    System,
};
use co_fixtures::{
    Suite,
    github::Repo,
};

/// A folder whose git answers for it.
struct Folder(PathBuf);

impl Ancestry for Folder {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        let argv = ["git"].iter().chain(args).map(|arg| (*arg).to_owned());
        let command = Command::new(argv, Duration::from_secs(60))
            .cwd(&self.0)
            .env(Env::current().real().for_repo());
        System::default().run(&command)
    }
}

/// Break: read every exit but 0 as `No`, and a damaged repository or a folder without one says that a commit is not
/// held.
#[test]
fn a_git_that_cannot_tell_is_no_answer() {
    let suite = Suite::open().expect("a folder");
    let clone = Folder(suite.root().join("clone"));
    fs::create_dir(&clone.0).expect("the clone's folder");
    clone.0.run(&["init", "-q", "-b", "main"]);
    let [first, middle, last] = ["first", "middle", "last"].map(|text| {
        clone.0.run(&["commit", "-q", "--allow-empty", "-m", text]);
        clone.0.head()
    });
    let missing = "f".repeat(40);
    let holds = |newer: &str, older: &str| clone.holds(newer, older).expect("an answer");
    assert_eq!(holds("main", &first), Holds::Yes);
    assert_eq!(holds(&last, &last), Holds::Yes);
    assert_eq!(holds(&first, &last), Holds::No);
    assert_eq!(holds("main", &missing), Holds::NotHere);
    assert_eq!(holds("refs/remotes/origin/main", &first), Holds::NotHere);

    clone.0.run(&["checkout", "-q", "-b", "side", &middle]);
    clone
        .0
        .run(&["commit", "-q", "--allow-empty", "-m", "side"]);
    clone.0.run(&["checkout", "-q", "--orphan", "alone"]);
    clone
        .0
        .run(&["commit", "-q", "--allow-empty", "-m", "alone"]);
    let fork = |base: &str, head: &str| clone.fork(base, head).expect("an answer");
    assert_eq!(fork("main", "side"), Fork::At(middle.clone()));
    assert_eq!(fork("main", "alone"), Fork::Apart);
    assert_eq!(fork("main", &missing), Fork::NotHere);

    let (folder, file) = middle.split_at(2);
    fs::remove_file(clone.0.join(".git/objects").join(folder).join(file))
        .expect("the middle commit goes");
    let damaged = clone.holds(&last, &first);
    assert!(
        matches!(damaged, Err(RunError::Failed { .. })),
        "{damaged:?}"
    );
    let damaged = clone.fork(&last, "side");
    assert!(
        matches!(damaged, Err(RunError::Failed { .. })),
        "{damaged:?}"
    );
    let object = clone
        .0
        .join(".git/objects")
        .join(&first[..2])
        .join(&first[2..]);
    fs::remove_file(&object).expect("the first commit goes");
    fs::write(&object, "").expect("an empty object in its place");
    let emptied = clone.holds(&last, &first);
    assert!(
        matches!(emptied, Err(RunError::Failed { .. })),
        "{emptied:?}"
    );
    let bare = Folder(suite.root().to_path_buf()).holds("main", &first);
    assert!(matches!(bare, Err(RunError::Failed { .. })), "{bare:?}");
}

/// Counts what git is asked in its folder.
struct Counted(Folder, Cell<usize>);

impl Ancestry for Counted {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        self.1.set(self.1.get() + 1);
        self.0.ran(args)
    }
}

/// A new head that a copy has yet to fetch costs two questions: the one that fails, and whether the head is there.
/// Break: ask for the older commit first, which is there.
#[test]
fn a_newer_commit_that_is_not_here_is_found_out_by_one_more_question() {
    let suite = Suite::open().expect("a folder");
    let clone = suite.root().join("clone");
    fs::create_dir(&clone).expect("the clone's folder");
    clone.run(&["init", "-q", "-b", "main"]);
    clone.run(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let missing = "f".repeat(40);
    let git = Counted(Folder(clone), Cell::default());
    let fork = git.fork("main", &missing).expect("an answer");
    assert_eq!((fork, git.1.take()), (Fork::NotHere, 2));
    let holds = git.holds(&missing, "main").expect("an answer");
    assert_eq!((holds, git.1.take()), (Holds::NotHere, 2));
}
