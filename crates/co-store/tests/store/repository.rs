//! The store's repository moves out of the main checkout's git folder and back: every commit of the branch stays, no
//! write is lost, and work on the checkout's other branches no longer meets the store's.

use std::{
    fs::{
        self,
        Permissions,
    },
    io,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Barrier,
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    thread,
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    System,
};
use co_fixtures::{
    clock::StoppedAt,
    logs::Warnings,
    store::{
        Clones,
        git,
    },
};
use co_store::store::{
    MARK,
    Moved,
    Store,
    StoreError,
    Writers,
};
use co_sys::FileLock;
use jiff::{
    SignedDuration,
    Timestamp,
};

/// The branch by its full name.
const HEADS: &str = "refs/heads/tasks";

/// A main checkout whose store holds three writes, one of them published.
struct Office {
    main: PathBuf,
    store: Store,
    clones: Clones,
}

impl Office {
    fn open() -> Office {
        let clones = Clones::open();
        let main = clones.clone("main");
        let store = clones.store(&main, Writers::Any);
        let office = Office {
            main,
            store,
            clones,
        };
        office.write("one");
        office
            .root()
            .git_run(&["update-ref", "refs/remotes/origin/tasks", HEADS]);
        office.write("two");
        office.write("three");
        office
    }

    fn root(&self) -> PathBuf {
        self.main.join(".tasks")
    }

    /// One write of a program that starts now.
    fn write(&self, line: &str) {
        self.store.add(line).expect("a write");
    }

    /// Every commit of the store's branch, newest first, as git finds them in `folder`.
    fn commits(folder: &Path) -> Vec<String> {
        let listed = folder.git_run(&["rev-list", HEADS]);
        listed.lines().map(str::to_owned).collect()
    }

    /// The refs of the main checkout that tell of the store.
    fn shared(&self) -> Vec<String> {
        let refs = self.main.git_run(&["for-each-ref", "--format=%(refname)"]);
        let of_store = refs.lines().filter(|name| name.contains("tasks"));
        of_store.map(str::to_owned).collect()
    }

    /// The entries that git keeps of the main checkout's other work trees.
    fn entries(&self) -> usize {
        fs::read_dir(self.main.join(".git/worktrees")).map_or(0, Iterator::count)
    }
}

/// git in a folder, as a person at the terminal runs it.
trait GitRun {
    fn git_run(&self, args: &[&str]) -> String;
}

impl GitRun for Path {
    fn git_run(&self, args: &[&str]) -> String {
        git(self, args).trim_end().to_owned()
    }
}

/// A write of one line.
trait Adds {
    fn add(&self, line: &str) -> Result<(), StoreError>;
}

impl Adds for Store {
    fn add(&self, line: &str) -> Result<(), StoreError> {
        self.log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec![line.to_owned()])
        })
    }
}

/// Breaks: fetch the last commit alone, and the older ones are missing; leave the index behind, and git calls each file
/// changed; leave the old branch, its entry or its hook, and the checkout still tells of a store; leave the hook of
/// pushes behind, and a push from the store goes anywhere.
#[test]
fn the_store_gets_a_repository_of_its_own_with_every_commit() {
    let office = Office::open();
    let pushes = ".git/hooks/pre-push";
    fs::write(office.main.join(pushes), "#!/bin/sh\nexit 1\n")
        .expect("the hook of pushes");
    let before = Office::commits(&office.main);
    let mark = office.root().git_run(&["rev-parse", MARK]);
    let seen = office
        .root()
        .git_run(&["rev-parse", "refs/remotes/origin/tasks"]);

    let at = office.store.own_repository().expect("the move").commit;

    let root = office.root();
    assert!(root.join(".git").is_dir());
    assert_eq!(at, before[0]);
    assert_eq!(Office::commits(&root), before);
    assert_eq!(root.git_run(&["rev-parse", MARK]), mark);
    assert_eq!(
        root.git_run(&["rev-parse", "refs/remotes/origin/tasks"]),
        seen
    );
    assert_eq!(root.git_run(&["status", "--porcelain"]), "");
    assert_eq!(
        root.git_run(&["remote", "get-url", "origin"]),
        office.main.git_run(&["remote", "get-url", "origin"])
    );
    assert_eq!(root.git_run(&["fsck", "--connectivity-only"]), "");
    let hook = |folder: &Path| fs::read(folder.join(pushes)).expect("the hook of pushes");
    assert_eq!(hook(&root), hook(&office.main));
    assert_eq!(office.shared(), ["refs/co/tasks-moved"]);
    assert_eq!(office.entries(), 0);
    let hook = office.main.join(".git/hooks/reference-transaction");
    assert!(!hook.exists(), "the shared folder's guard goes");
    assert_eq!(office.main.git_run(&["status", "--porcelain"]), "");

    office.write("four");
    office
        .clones
        .store(&office.main, Writers::Any)
        .add("five")
        .expect("a new program's write");
    assert_eq!(Office::commits(&root)[2..], before);
    assert_eq!(
        office.store.read_log("reminders").expect("the log"),
        "one\ntwo\nthree\nfour\nfive\n"
    );
    assert_eq!(root.git_run(&["status", "--porcelain"]), "");
}

/// Break: move the store without settling it first, and the text stands in no commit.
#[test]
fn a_text_edited_by_hand_goes_along_in_a_commit() {
    let office = Office::open();
    let (root, text) = (office.root(), "reminders/notes.md");
    fs::write(root.join(text), "by hand\n").expect("the text");

    office.store.own_repository().expect("the move");

    assert_eq!(
        root.git_run(&["show", &format!("{HEADS}:{text}")]),
        "by hand"
    );
    assert_eq!(root.git_run(&["status", "--porcelain"]), "");
}

/// Breaks: go back to the branch as it stood at the move, and what was written since is gone; leave the note of the move,
/// and a store that is gone never comes back from its branch.
#[test]
fn the_way_back_keeps_what_was_written_since() {
    let office = Office::open();
    office.store.own_repository().expect("the move");
    office.write("four");
    let before = Office::commits(&office.root());

    let at = office
        .store
        .shared_repository()
        .expect("the way back")
        .commit;

    let root = office.root();
    assert!(root.join(".git").is_file());
    assert_eq!(at, before[0]);
    assert_eq!(Office::commits(&office.main), before);
    assert_eq!(root.git_run(&["status", "--porcelain"]), "");
    assert_eq!(office.entries(), 1);
    assert_eq!(office.shared(), [MARK, HEADS, "refs/remotes/origin/tasks"]);
    let fetched = office
        .main
        .git_run(&["config", "--get-all", "remote.origin.fetch"]);
    assert_eq!(fetched, "+refs/heads/*:refs/remotes/origin/*");
    office.write("five");
    assert_eq!(Office::commits(&office.main)[1..], before);

    // The second move goes on from what the first one left.
    office.store.own_repository().expect("the second move");
    office.write("six");
    assert_eq!(Office::commits(&root)[2..], before);
    assert_eq!(
        office.store.read_log("reminders").expect("the log"),
        "one\ntwo\nthree\nfour\nfive\nsix\n"
    );
}

/// Break: change the repositories without the store's lock, or before the last fetch under it, and a write that landed
/// meanwhile is missing.
#[test]
fn writes_beside_the_move_are_all_kept() {
    let office = Office::open();
    let start = Barrier::new(3);
    thread::scope(|scope| {
        for name in ["a", "b"] {
            let store = office.clones.store(&office.main, Writers::Any);
            let start = &start;
            scope.spawn(move || {
                start.wait();
                for n in 0..12 {
                    store.add(&format!("{name}{n}")).expect("a write");
                }
            });
        }
        start.wait();
        office.store.own_repository().expect("the move");
        office.store.shared_repository().expect("the way back");
        office.store.own_repository().expect("the second move");
    });
    let log = office.store.read_log("reminders").expect("the log");
    for name in ["a", "b"] {
        let kept: Vec<&str> = log.lines().filter(|line| line.starts_with(name)).collect();
        let written: Vec<String> = (0..12).map(|n| format!("{name}{n}")).collect();
        assert_eq!(kept, written);
    }
    assert_eq!(Office::commits(&office.root()).len(), 1 + 3 + 24);
    assert_eq!(office.root().git_run(&["status", "--porcelain"]), "");
}

/// A move that was cut after the change of the folders is finished by the next one. Break: take a store with its own
/// repository for one that is done, and the old branch stays beside it.
#[test]
fn a_cut_move_is_finished_by_the_next() {
    let office = Office::open();
    office.store.own_repository().expect("the move");
    let tip = Office::commits(&office.root())[0].clone();
    office.main.git_run(&["update-ref", HEADS, &tip]);
    office.write("four");

    office.store.own_repository().expect("the rest of the move");

    assert_eq!(office.shared(), ["refs/co/tasks-moved"]);
    assert_eq!(
        office.store.read_log("reminders").expect("the log"),
        "one\ntwo\nthree\nfour\n"
    );
}

/// The git of a program that dies: `left` more of them run, and none after.
struct Dying {
    left: AtomicUsize,
}

impl CommandRunner for Dying {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        let left = |left: usize| left.checked_sub(1);
        match self
            .left
            .try_update(Ordering::SeqCst, Ordering::SeqCst, left)
        {
            Ok(_) => System::default().run(command),
            Err(_) => Err(RunError::Spawn {
                program: "git".to_owned(),
                source: io::Error::other("the program died"),
            }),
        }
    }
}

/// Keeps of each fetch how long it may take, and whether a publisher could begin beside it.
#[derive(Clone)]
struct Fetches {
    /// The publishers' lock where the store lies.
    publishing: PathBuf,
    seen: Arc<Mutex<Vec<(Duration, bool)>>>,
}

impl CommandRunner for Fetches {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        if command.argv().iter().any(|word| word == "fetch") {
            let free = FileLock::try_open(&self.publishing)
                .expect("the lock")
                .is_some();
            let mut seen = self.seen.lock().expect("the fetches");
            seen.push((command.deadline(), free));
        }
        System::default().run(command)
    }
}

/// The fetch under the store lock ends within a minute, whatever hangs, since every write waits for it; and no publisher
/// pushes meanwhile, which would note its push in the repository that no longer serves. Breaks: give it the half hour of
/// the first; or move without the publishers' lock.
#[test]
fn the_fetch_under_the_lock_has_a_minute_and_no_publisher() {
    for own in [true, false] {
        let office = Office::open();
        if !own {
            office.store.own_repository().expect("the store's own");
        }
        let folder = office.root().git_run(&["rev-parse", "--absolute-git-dir"]);
        let watched = Fetches {
            publishing: Path::new(folder.trim()).join("co-publish.lock"),
            seen: Arc::default(),
        };
        let store = Store::branch(office.root(), Writers::Any, watched.clone());

        let moved = if own {
            store.own_repository()
        } else {
            store.shared_repository()
        };

        moved.expect("the move");
        let fetches = watched.seen.lock().expect("the fetches").clone();
        let [(first, before), (last, beside)] = fetches[..] else {
            panic!("{fetches:?}");
        };
        assert!(first > Duration::from_secs(600), "{fetches:?}");
        assert!(last <= Duration::from_secs(60), "{fetches:?}");
        assert_eq!((before, beside), (true, false));
    }
}

/// Writes a line once the first fetch is through, and lets every later one end well with nothing brought.
struct Bringless {
    beside: Store,
    fetches: AtomicUsize,
}

impl CommandRunner for Bringless {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        if !command.argv().iter().any(|word| word == "fetch") {
            return System::default().run(command);
        }
        if self.fetches.fetch_add(1, Ordering::SeqCst) > 0 {
            let nothing = ["--version".to_owned()];
            return System::default().run(&Command::git(nothing, command.deadline()));
        }
        let fetched = System::default().run(command)?;
        self.beside.add("beside").expect("a write after the fetch");
        Ok(fetched)
    }
}

/// A git that answers well is not believed: before the two change places, each ref is compared, both ways. Break: leave the
/// comparison out, and the repository that serves then lacks the last write.
#[test]
fn a_fetch_that_brought_nothing_moves_nothing() {
    for own in [true, false] {
        let office = Office::open();
        if !own {
            office.store.own_repository().expect("the store's own");
        }
        let bringless = Bringless {
            beside: office.clones.store(&office.main, Writers::Any),
            fetches: AtomicUsize::new(0),
        };
        let store = Store::branch(office.root(), Writers::Any, bringless);

        let moved = if own {
            store.own_repository()
        } else {
            store.shared_repository()
        };

        assert!(
            matches!(moved, Err(StoreError::NotBrought { .. })),
            "{moved:?}"
        );
        assert_eq!(office.root().join(".git").is_file(), own);
        office.write("after");
        assert_eq!(
            office.store.read_log("reminders").expect("the log"),
            "one\ntwo\nthree\nbeside\nafter\n"
        );
    }
}

/// Break: leave the checkout's setting out, and its next fetch brings the store's branch back into the file that each
/// deleted branch writes anew.
#[test]
fn a_fetch_in_the_checkout_leaves_the_stores_branch_out() {
    let office = Office::open();
    office.main.git_run(&["push", "-q", "origin", HEADS]);
    office.store.own_repository().expect("the move");

    office.main.git_run(&["fetch", "-q"]);

    assert_eq!(office.shared(), ["refs/co/tasks-moved"]);
    office.store.shared_repository().expect("the way back");
    office.main.git_run(&["fetch", "-q"]);
    let seen = "refs/remotes/origin/tasks".to_owned();
    assert!(office.shared().contains(&seen), "{:?}", office.shared());
}

/// Whoever takes the note of the move out chooses no other record: a read is refused, whatever the checkout's branch
/// holds, and the next move lays the note again only where no such branch stands. Breaks: read the checkout's branch
/// without the note; or lay the note again beside that branch.
#[test]
fn a_store_whose_note_is_gone_reads_nothing_until_it_is_back() {
    let office = Office::open();
    office.store.own_repository().expect("the move");
    let before = Office::commits(&office.root());
    let head = office.main.git_run(&["rev-parse", "HEAD"]);
    office
        .main
        .git_run(&["update-ref", "-d", "refs/co/tasks-moved"]);
    office.main.git_run(&["update-ref", HEADS, head.trim()]);
    let store = office.clones.store(&office.main, Writers::Any);

    let read = store.snapshot().map(drop);
    let moved = store.own_repository();

    assert!(matches!(read, Err(StoreError::Unnoted { .. })), "{read:?}");
    assert!(
        matches!(moved, Err(StoreError::Unnoted { .. })),
        "{moved:?}"
    );
    office.main.git_run(&["update-ref", "-d", HEADS]);
    store.own_repository().expect("the note again");
    store.snapshot().map(drop).expect("the record");
    assert_eq!(office.shared(), ["refs/co/tasks-moved"]);
    assert_eq!(Office::commits(&office.root()), before);
}

/// Without an `origin` the checkout still knows its store by the first commit of it. Breaks: ask for an origin, and the
/// note never comes back; or take any store for the checkout's, and a copy is noted in somebody else's repository.
#[test]
fn a_note_comes_back_in_a_checkout_without_origin() {
    let office = Office::open();
    let other = office.clones.clone("other");
    for checkout in [&office.main, &other] {
        checkout.git_run(&["remote", "remove", "origin"]);
    }
    office.store.own_repository().expect("the move");
    office
        .main
        .git_run(&["update-ref", "-d", "refs/co/tasks-moved"]);
    let copy = other.join("copy");
    office.store.copy(&copy).expect("a copy");

    office.store.own_repository().expect("the note again");
    Store::branch(&copy, Writers::Any, System::default())
        .own_repository()
        .expect("nothing to move");

    assert_eq!(office.shared(), ["refs/co/tasks-moved"]);
    assert_eq!(other.git_run(&["for-each-ref", "refs/co"]), "");
}

/// A way the store's repository moves.
type Move = fn(&Store) -> Result<Moved, StoreError>;

/// A move that dies before its first git, its second and so on leaves a store that reads and writes, and the same move
/// done again, or the other one, finishes with every commit. Breaks: change the places before the fetch under the lock;
/// drop the old branch before that; or take an entry left by a cut move back for the store's own.
#[test]
fn a_move_cut_before_any_of_its_gits_loses_nothing() {
    let moves: [Move; 2] = [Store::own_repository, Store::shared_repository];
    for (from, cut) in moves.into_iter().enumerate() {
        let mut gits = 0;
        loop {
            let office = Office::open();
            if from == 1 {
                office.store.own_repository().expect("the store's own");
                office.write("between");
            }
            let before = Office::commits(&office.root());
            let dying = Dying {
                left: AtomicUsize::new(gits),
            };
            let store = Store::branch(office.root(), Writers::Any, dying);

            let ended = cut(&store);

            office.write("after");
            let after = Office::commits(&office.root());
            assert_eq!(after[1..], before, "cut before git {gits} of move {from}");
            // The next one goes on, or turns back.
            for (at, next) in [moves[(from + gits) % 2], moves[from], moves[1 - from]]
                .into_iter()
                .enumerate()
            {
                next(&office.store).expect("the next move");
                assert_eq!(
                    Office::commits(&office.root()),
                    after,
                    "move {at} after the cut before git {gits} of move {from}"
                );
                assert_eq!(office.root().git_run(&["status", "--porcelain"]), "");
                let linked = office.root().join(".git").is_file();
                assert_eq!(office.entries(), usize::from(linked));
            }
            if ended.is_ok() {
                break;
            }
            gits += 1;
        }
        assert!(gits > 10, "only {gits} cuts of move {from}");
    }
}

/// Break: look for the old branch alone, and a store whose folder is gone is made anew from what origin was last seen
/// with, without the commits that nobody published.
#[test]
fn a_store_that_is_gone_with_its_repository_is_never_made_anew() {
    let office = Office::open();
    office.store.own_repository().expect("the move");
    office.main.git_run(&[
        "update-ref",
        "refs/remotes/origin/tasks",
        "refs/co/tasks-moved",
    ]);
    fs::rename(office.root(), office.main.join("aside")).expect("the store goes");
    let store = Store::branch(office.root(), Writers::Any, System::default());

    let written = store.add("four");
    let read = store.read_log("reminders");

    assert!(
        matches!(written, Err(StoreError::GoneWhole { .. })),
        "{written:?}"
    );
    assert!(
        matches!(read, Err(StoreError::GoneWhole { .. })),
        "{read:?}"
    );
    assert!(!office.root().exists());
}

/// A branch deleted in the checkout rewrites its packed refs. Break: leave the store's refs in the checkout, and the file
/// that every such deletion writes anew holds them.
#[test]
fn a_branch_deleted_in_the_checkout_leaves_the_store_alone() {
    let office = Office::open();
    office.store.own_repository().expect("the move");
    let own = office.root().join(".git");
    let before = Office::commits(&office.root());
    office.main.git_run(&["branch", "work"]);
    office.main.git_run(&["pack-refs", "--all"]);

    office.main.git_run(&["branch", "-D", "work"]);

    let packed =
        fs::read_to_string(office.main.join(".git/packed-refs")).expect("the refs");
    assert!(!packed.contains(HEADS), "{packed}");
    assert!(own.join(HEADS).is_file());
    assert_eq!(Office::commits(&office.root()), before);
}

/// git packs every ref of a checkout into one file. Breaks: leave the note there; lay it while git holds the ref; warn of git's own
/// lock, or say nothing of one that a dead program left; or lay one for a store that has no repository of its own.
#[test]
fn the_note_of_the_move_has_a_file_of_its_own_after_git_packs_the_refs() {
    let office = Office::open();
    let note = office.main.join(".git/refs/co/tasks-moved");
    office.store.note_apart().expect("no note to lay");
    assert!(!note.exists());
    office.store.own_repository().expect("the move");
    let said = fs::read_to_string(&note).expect("the note");
    office.main.git_run(&["pack-refs", "--all"]);
    assert!(!note.exists(), "git packed it");
    let lock = note.with_extension("lock");
    fs::create_dir_all(note.parent().expect("a folder")).expect("its folder");
    let held = fs::File::create(&lock).expect("git's lock");

    let warned = || {
        let (laid, warned) = Warnings::during(|| office.store.note_apart());
        laid.expect("git holds the ref");
        assert!(!note.exists() && lock.exists());
        warned
    };
    assert_eq!(warned(), "");
    held.set_modified(SystemTime::now() - Duration::from_secs(600))
        .expect("an old lock");
    assert!(warned().contains(&lock.display().to_string()));
    fs::remove_file(&lock).expect("git is done");
    office.store.note_apart().expect("the note");

    assert_eq!(fs::read_to_string(&note).expect("the note"), said);
    assert!(!lock.exists());
    assert_eq!(office.shared(), ["refs/co/tasks-moved"]);
    office.write("four");
}

/// A copy of the store lies in some other repository, which has a branch of the same name. Breaks: take the repository
/// around the copy for its checkout; or clean up after a move that never was, and that branch is deleted.
#[test]
fn a_copy_in_another_repository_leaves_that_one_alone() {
    let office = Office::open();
    let other = office.clones.clone("other");
    let bare = office.clones.clone("bare");
    other.git_run(&["branch", "tasks"]);
    for copy in [
        other.join("copy"),
        other.join("below/copy"),
        bare.join("copy"),
    ] {
        office.store.copy(&copy).expect("a copy");
        let store = Store::branch(&copy, Writers::Any, System::default());
        let commits = Office::commits(&copy);

        let own = store.own_repository();
        let shared = store.shared_repository();

        assert!(
            matches!(own, Ok(_) | Err(StoreError::NeverShared { .. })),
            "{own:?}"
        );
        assert!(
            matches!(shared, Err(StoreError::NeverShared { .. })),
            "{shared:?}"
        );
        assert_eq!(Office::commits(&copy), commits);
        assert_eq!(Office::commits(&other).len(), 1);
    }
    let noted = bare.git_run(&["for-each-ref", "refs/co", HEADS]);
    assert_eq!(noted, "");
}

/// While pushes fail, the move waits: the store's folder would alone hold what origin lacks. Break: move whatever is
/// unpublished.
#[test]
fn a_store_whose_pushes_fail_stays_where_it_is() {
    let office = Office::open();
    let later = Timestamp::now() + SignedDuration::from_mins(5);
    let store = office
        .clones
        .store(&office.main, Writers::Any)
        .with_clock(StoppedAt(later));
    let refused = store.own_repository();
    assert!(matches!(refused, Err(StoreError::Late(_))), "{refused:?}");
    assert!(office.root().join(".git").is_file());

    let seen = "refs/remotes/origin/tasks";
    office.root().git_run(&["update-ref", seen, HEADS]);
    store
        .own_repository()
        .expect("the move once all is published");
}

/// Break: move a store that is a plain folder, or one that this checkout may not write.
#[test]
fn only_the_stores_own_writer_moves_it() {
    let office = Office::open();
    let other = office.clones.store(&office.main, Writers::Only(None));
    let refused = other.own_repository();
    assert!(matches!(refused, Err(StoreError::NoWriter)), "{refused:?}");
    let plain = Store::folder(office.clones.dir().join("plain")).own_repository();
    assert!(
        matches!(plain, Err(StoreError::NoBranch { .. })),
        "{plain:?}"
    );
    assert!(office.root().join(".git").is_file());
}

/// Break: go on where the repository is kept from this program, and a repair stops halfway.
#[test]
fn a_store_kept_from_this_program_says_who_writes_it() {
    let office = Office::open();
    office.store.own_repository().expect("a move");
    office.store.writes_itself().expect("an open store");
    let head = office.root().join(".git/HEAD");
    fs::set_permissions(&head, Permissions::from_mode(0o400)).expect("a kept file");
    let refused = office.store.writes_itself().expect_err("it is kept");
    assert!(matches!(&refused, StoreError::Kept { path } if *path == head));
    assert!(refused.to_string().contains("co lock off"), "{refused}");
}
