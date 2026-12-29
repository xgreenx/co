//! One write of the store: all of it in one commit or none of it, whoever edits or dies meanwhile.

use std::{
    collections::BTreeSet,
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    io,
    os::unix::{
        ffi::OsStrExt,
        fs::{
            MetadataExt,
            PermissionsExt,
            symlink,
        },
    },
    path::{
        Path,
        PathBuf,
    },
    process,
    sync::{
        Arc,
        Barrier,
        Mutex,
        atomic::{
            AtomicBool,
            AtomicUsize,
            Ordering,
        },
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Build,
    Clock,
    Command,
    CommandRunner,
    Config,
    Done,
    RunError,
    System,
};
use co_fixtures::{
    Program,
    clock::Hands,
    github::Repo as _,
    logs::Warnings,
    store::{
        Clones,
        GitStore,
        command,
        git,
    },
    tasks::{
        TaskFolder,
        session,
    },
};
use co_store::{
    log::LogRow,
    publish::Spawn,
    roster::Roster,
    store::{
        CURRENT,
        HELD,
        MARK,
        MESSAGES,
        ROTATE_AT,
        Store,
        StoreError,
        Write,
        Writers,
    },
    task::{
        TaskFile,
        Tasks,
    },
};
use co_sys::Used;
use serde::{
    Serialize,
    Serializer,
    ser::Error as _,
};
use tempfile::TempDir;
use tracing::Level;

const TASK: &str = "T-0001";
const LOG: &str = "T-0001/events.jsonl";
const VERDICT: &str = r#"{"v": 1, "kind": "verdict", "decision": "changes"}"#;
const FORGED: &str = r#"{"v":1,"at":"x","kind":"forged","session":"s"}"#;
/// The store a cut writer writes, and the git step it is cut at.
const CUT_ROOT: &str = "CO_STORE_CUT_ROOT";
const CUT_AT: &str = "CO_STORE_CUT_AT";
/// What a cut writer writes: [`SEND_BACK`], [`VERDICT`] alone, or a message past the rotation's limit, marked with the text it holds.
const CUT_WORK: &str = "CO_STORE_CUT_WORK";
const SEND_BACK: &str = "send back";
/// The exit code of a writer cut at its step.
const CUT: i32 = 77;

/// One git the store runs, as a test double sees it.
struct Call<'c> {
    /// The git subcommand, past `git -C <folder>` and the store's settings.
    sub: &'c str,
    command: &'c Command<'c>,
}

impl<'c> Call<'c> {
    fn of(command: &'c Command<'c>) -> Call<'c> {
        let mut rest = command.argv().iter().skip(3);
        let mut sub = "";
        while let Some(arg) = rest.next() {
            if arg == "-c" {
                rest.next();
            } else if !arg.starts_with("--") {
                sub = arg;
                break;
            }
        }
        Call { sub, command }
    }

    /// The git run on the system.
    fn run(&self) -> Result<Done, RunError> {
        System::default().run(self.command)
    }

    /// Whether it holds the store lock.
    fn holds(&self) -> bool {
        !format!("{:?}", self.command).contains("held: None")
    }

    /// Whether `arg` is one of its arguments, as a commit's subject.
    fn names(&self, arg: &str) -> bool {
        self.command.argv().iter().any(|each| each == arg)
    }
}

/// The store's git, each call first shown to `act`, which runs it or answers in its place.
struct Watched<F>(F);

impl Watched<()> {
    /// What runs each call and counts in `asked` those that ask git what waits.
    fn counting(
        asked: Arc<AtomicUsize>,
    ) -> Watched<impl Fn(&Call<'_>) -> Result<Done, RunError> + Send + Sync + 'static>
    {
        Watched::new(move |call: &Call<'_>| {
            if call.sub == "log" && call.names("--not") {
                asked.fetch_add(1, Ordering::Relaxed);
            }
            call.run()
        })
    }
}

impl<F: Fn(&Call<'_>) -> Result<Done, RunError> + Send + Sync> Watched<F> {
    fn new(act: F) -> Watched<F> {
        Watched(act)
    }
}

impl<F: Fn(&Call<'_>) -> Result<Done, RunError> + Send + Sync> CommandRunner
    for Watched<F>
{
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        (self.0)(&Call::of(command))
    }
}

fn given_up() -> RunError {
    RunError::Timeout {
        program: "git".to_owned(),
        deadline: Duration::from_secs(60),
    }
}

fn refused() -> RunError {
    RunError::Failed {
        program: "git".to_owned(),
        code: Some(1),
        stderr: "no".to_owned(),
    }
}

/// Appends a forged line to the log at `path`, as somebody beside co would.
fn forge(path: &Path) {
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .and_then(|mut log| {
            io::Write::write_all(&mut log, format!("{FORGED}\n").as_bytes())
        })
        .expect("a forged line");
}

/// What `work` gives within a minute, run on its own thread; none past it.
fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (send, answer) = mpsc::channel();
    // A receiver gone at its deadline wants no answer.
    thread::spawn(move || send.send(work()).ok());
    answer.recv_timeout(Duration::from_secs(60)).ok()
}

/// Writes the tests make through a store, and what they read back.
trait Writes {
    /// A verdict on the task and the notice it sends, in one write.
    fn send_back(&self) -> Result<(), StoreError>;
    /// Each text as a message of its own write; the warnings they logged.
    fn send(&self, texts: &[String]) -> String;
    /// The texts of the message log, each once, as a fold and a whole read both give them.
    fn texts(&self) -> Vec<String>;
    /// `line` added to the task's log.
    fn judge(&self, line: &str);
    /// The lines of the task's log, over all its files.
    fn lines(&self) -> Vec<String>;
}

impl Writes for Store {
    fn judge(&self, line: &str) {
        let added =
            self.write(|write| write.add_lines(TASK, &[line.to_owned()], "verdict"));
        added.expect("the line");
    }

    fn lines(&self) -> Vec<String> {
        let files = self.reading().log(TASK).expect("the log");
        let texts = files
            .into_iter()
            .map(|file| String::from_utf8(file.data).expect("a text"));
        texts
            .collect::<String>()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn send_back(&self) -> Result<(), StoreError> {
        self.write(|write| {
            write.add_lines(TASK, &[VERDICT.to_owned()], "verdict")?;
            write.add_lines(
                MESSAGES,
                &[r#"{"text": "sent back"}"#.to_owned()],
                "message",
            )
        })
    }

    fn send(&self, texts: &[String]) -> String {
        let (sent, said) = Warnings::during(|| {
            for text in texts {
                self.write(|write| {
                    write.add_lines(MESSAGES, &[message(text)], "message")
                })?;
            }
            Ok::<_, StoreError>(())
        });
        sent.expect("the messages");
        said
    }

    fn texts(&self) -> Vec<String> {
        self.read_log(MESSAGES)
            .expect("the log")
            .lines()
            .map(|line| {
                line.trim_start_matches("{\"kind\": \"sent\", \"text\": \"")
                    .trim_end_matches("\"}")
                    .to_owned()
            })
            .collect()
    }
}

/// A git store holding one task, and what the tests do to it and check of it.
trait Task: Sized {
    /// A git store holding one task with its log and hand files, its base after them.
    fn opened() -> Self;
    /// Any later write, which restores what a cut or an edit left.
    fn next_write(&self);
    /// The last commit's log holds the verdict and no forged line, and nothing waits.
    fn assert_only_the_write(&self);
    /// A verdict and its notice written with `edit` made before the store's `nth` git `sub`; what it logged.
    fn during(
        &self,
        sub: &'static str,
        nth: usize,
        edit: impl Fn() + Send + Sync + 'static,
    ) -> String;
    /// The verdict and its notice land on the branch, its committed log the one on disk.
    fn written(&self);
    /// A hook of the store's clone, named `name`, running `script`.
    fn hook(&self, name: &str, script: &str);
    /// The log's line ends made CRLF when `crlf`, then a write that leaves it LF.
    fn edit_and_write(&self, crlf: bool);
    /// The next write's commit has one parent and nothing of `left`.
    fn assert_the_write_alone(&self, left: &[&str]);
    /// Each file of the message log and its lines, as the last commit has them, which is what is on disk.
    fn files(&self) -> Vec<(String, usize)>;
    /// `work` written from the base by a writer cut at each of its steps in turn, `check` told each step and whether
    /// the write landed, until a writer runs to its end.
    fn each_cut(&self, work: &str, check: impl Fn(usize, bool));
    /// [`writer_cut_at_a_step`] writing `work` to this store, cut at its step `at`.
    fn cut_writer(&self, at: usize, work: &str) -> process::Command;
}

impl Task for GitStore {
    fn opened() -> GitStore {
        let mut fixture = GitStore::open();
        let folder = fixture.root().join(TASK);
        fs::create_dir(&folder).expect("the task's folder");
        fs::write(folder.join(CURRENT), "{\"v\": 1, \"kind\": \"created\"}\n")
            .expect("the task's log");
        for name in ["intake.md", "plan.md"] {
            fs::write(folder.join(name), format!("# {name}\n")).expect("a hand file");
        }
        fixture.root().commit_paths(&["."], "task");
        fixture.base = fixture.head();
        fixture
    }

    fn next_write(&self) {
        let (written, _) = Warnings::during(|| {
            self.store().log("reminders", "reminder", |_| {
                Ok::<_, StoreError>(vec!["{}".to_owned()])
            })
        });
        written.expect("the next write");
        assert_eq!(self.status(), "");
    }

    fn assert_only_the_write(&self) {
        let events = self.committed(LOG);
        assert!(!events.contains("forged"), "{events}");
        assert!(events.contains(r#""changes""#), "{events}");
        assert_eq!(self.status(), "");
    }

    fn during(
        &self,
        sub: &'static str,
        nth: usize,
        edit: impl Fn() + Send + Sync + 'static,
    ) -> String {
        let count = AtomicUsize::new(0);
        let store = self.store_with(Watched::new(move |call| {
            if call.sub == sub && count.fetch_add(1, Ordering::SeqCst) == nth {
                edit();
            }
            call.run()
        }));
        let (written, said) = Warnings::during(|| store.send_back());
        written.expect("the write");
        said
    }

    fn written(&self) {
        let (sent, _) = Warnings::during(|| self.store().send_back());
        sent.expect("the write");
        assert_eq!(
            self.git(&["log", "-1", "--format=%s", "refs/heads/tasks"])
                .trim(),
            "T-0001: verdict; messages: message"
        );
        assert_eq!(
            self.committed(LOG).into_bytes(),
            fs::read(self.root().join(LOG)).expect("the log")
        );
    }

    fn hook(&self, name: &str, script: &str) {
        let hook = self.root().join(".git/hooks").join(name);
        fs::create_dir_all(hook.parent().expect("the hooks folder"))
            .expect("the hooks folder");
        hook.script(&format!("#!/bin/sh\n{script}"))
            .expect("the hook");
    }

    fn edit_and_write(&self, crlf: bool) {
        let log = self.root().join(LOG);
        if crlf {
            let text = fs::read_to_string(&log)
                .expect("the log")
                .replace('\n', "\r\n");
            fs::write(&log, text).expect("line ends");
        }
        self.written();
        assert!(!fs::read_to_string(&log).expect("the log").contains('\r'));
    }

    fn assert_the_write_alone(&self, left: &[&str]) {
        self.next_write();
        if !left.is_empty() {
            let mut args = vec!["ls-tree", "-r", "--name-only", "HEAD", "--"];
            args.extend(left);
            assert_eq!(self.git(&args), "");
        }
        assert_eq!(
            self.git(&["log", "-1", "--format=%P"])
                .split_whitespace()
                .count(),
            1
        );
    }

    fn files(&self) -> Vec<(String, usize)> {
        assert_eq!(self.status(), "");
        let mut files: Vec<(String, usize)> = fs::read_dir(self.root().join(MESSAGES))
            .expect("the messages folder")
            .flatten()
            .map(|e| {
                let lines = fs::read_to_string(e.path())
                    .expect("a log")
                    .matches('\n')
                    .count();
                (e.file_name().to_string_lossy().into_owned(), lines)
            })
            .collect();
        files.sort();
        files
    }

    fn cut_writer(&self, at: usize, work: &str) -> process::Command {
        let mut writer =
            process::Command::new(env::current_exe().expect("the test binary"));
        writer
            .args([
                "--exact",
                "write::writer_cut_at_a_step",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CUT_ROOT, self.root())
            .env(CUT_AT, at.to_string())
            .env(CUT_WORK, work)
            .stdout(process::Stdio::null());
        writer
    }

    fn each_cut(&self, work: &str, check: impl Fn(usize, bool)) {
        for at in 0..200 {
            self.git(&["reset", "-q", "--hard", &self.base]);
            self.git(&["update-ref", MARK, "HEAD"]);
            self.git(&["clean", "-ffdxq"]);
            let exit = self
                .cut_writer(at, work)
                .status()
                .expect("the writer runs")
                .code();
            if exit == Some(0) {
                assert!(at > 6, "the steps of a write: {at}");
                return;
            }
            assert_eq!(exit, Some(CUT), "step {at}");
            check(at, self.head() != self.base);
        }
        panic!("the write never ended");
    }
}

#[test]
fn a_write_of_several_parts_is_one_commit() {
    let fixture = GitStore::opened();
    fixture.store().send_back().expect("the write");
    assert_eq!(fixture.subjects(), ["T-0001: verdict; messages: message"]);
    assert!(
        fixture
            .committed("messages/events.jsonl")
            .contains("sent back")
    );
    assert!(fixture.committed(LOG).contains(r#""changes""#));
}

/// Each write tells at debug level how long it held the store lock, one that failed holding it too; a write refused
/// before it took the lock tells nothing.
///
/// Break: tell the hold only when the write lands, and the two failed writes tell none.
#[test]
fn each_write_tells_how_long_it_held_the_store_lock() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    let ((), told) = Warnings::at(Level::DEBUG, || {
        store.send_back().expect("the write");
        let failed: Result<(), StoreError> = store.write(|_| Err(StoreError::NoWriter));
        assert!(matches!(failed, Err(StoreError::NoWriter)));
        let nested = store.write(|_| store.write(|_| Ok::<(), StoreError>(())));
        assert!(matches!(nested, Err(StoreError::Nested)));
    });
    let holds: Vec<&str> = told.lines().filter(|line| line.contains(HELD)).collect();
    assert_eq!(holds.len(), 3, "{told}");
    assert!(holds.iter().all(|line| line.contains("held_us=")), "{told}");
}

#[test]
fn an_error_inside_a_write_leaves_nothing_of_it() {
    let fixture = GitStore::opened();
    let failed: Result<(), StoreError> = fixture.store().write(|write| {
        write.add_lines(TASK, &[VERDICT.to_owned()], "verdict")?;
        write.add_lines("T-0002", &["{}".to_owned()], "created")?;
        Err(StoreError::NoWriter)
    });
    assert!(matches!(failed, Err(StoreError::NoWriter)));
    assert_eq!(fixture.head(), fixture.base);
    assert_eq!(fixture.status(), "");
    assert!(!fixture.root().join("T-0002").exists());
}

#[test]
fn a_write_sees_what_it_added_and_other_threads_do_not() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    let seen = store
        .write(|write| {
            write.add_lines(TASK, &[VERDICT.to_owned()], "verdict")?;
            assert!(write.read_log(TASK)?.contains("changes"));
            thread::scope(|scope| {
                scope
                    .spawn(|| store.read_log(TASK))
                    .join()
                    .expect("the reader")
            })
        })
        .expect("the write");
    assert!(!seen.contains("changes"), "{seen}");
}

#[test]
fn a_write_inside_another_is_refused_rather_than_waiting_on_its_lock() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    let inner =
        store.write(|_| Ok::<_, StoreError>(store.write(|_| Ok::<_, StoreError>(()))));
    assert!(matches!(inner, Ok(Err(StoreError::Nested))), "{inner:?}");
    fixture.next_write();
}

#[test]
fn a_commit_git_refuses_takes_the_write_back() {
    let fixture = GitStore::opened();
    let refusing = Arc::new(AtomicBool::new(true));
    let refuses = Arc::clone(&refusing);
    let store = fixture.store_with(Watched::new(move |call| {
        if call.sub == "fast-import" && refuses.load(Ordering::SeqCst) {
            return Err(refused());
        }
        call.run()
    }));
    assert!(matches!(
        store.send_back(),
        Err(StoreError::Git(RunError::Failed { .. }))
    ));
    assert_eq!(fixture.status(), "");
    assert!(!fixture.root().join(MESSAGES).exists());
    assert_eq!(
        fs::read_to_string(fixture.root().join(LOG)).expect("the log"),
        fixture.committed(LOG)
    );
    refusing.store(false, Ordering::SeqCst);
    store.send_back().expect("the write again");
    assert_eq!(fixture.subjects().len(), 1);
}

/// Break: answer the read that failed, and the caller writes the same again.
#[test]
fn a_write_that_stands_is_no_failure_where_the_branch_cannot_be_read() {
    let fixture = GitStore::opened();
    let root = fixture.root().to_owned();
    let landed = AtomicBool::new(false);
    let store = fixture.store_with(Watched::new(move |call| {
        if landed.load(Ordering::SeqCst) && call.sub == "rev-parse" {
            return Err(refused());
        }
        let done = call.run()?;
        if call.sub == "fast-import" {
            // The branch's own file goes, so git is asked for it.
            git(&root, &["pack-refs", "--all"]);
            landed.store(true, Ordering::SeqCst);
            return Err(given_up());
        }
        Ok(done)
    }));
    let (written, _) = Warnings::during(|| {
        store.write(|write| write.add_lines(MESSAGES, &[message(&big("a"))], "message"))
    });
    written.expect("the write stands");
    assert_eq!(fixture.subjects(), ["messages: message"]);
    fixture.next_write();
    assert_eq!(fixture.files(), listed(&[("0001.jsonl", 1)]));
}

/// Break: take back the file at which the write failed too, which opens for nobody, and the line before it stays.
#[test]
fn a_write_that_fails_at_a_closed_log_leaves_nothing_in_the_others() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    let second = |write: &mut Write<'_>| {
        write.add_lines("T-0002", &[VERDICT.to_owned()], "verdict")
    };
    store.write(second).expect("a second task");
    let closed = fixture.root().join("T-0002").join(CURRENT);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o444))
        .expect("a log that takes no line");
    let failed: Result<(), StoreError> = store.write(|write| {
        write.add_lines(TASK, &[VERDICT.to_owned()], "verdict")?;
        second(write)
    });
    assert!(matches!(failed, Err(StoreError::Io { .. })), "{failed:?}");
    assert_eq!(fixture.status(), "");
}

/// git fails during the commit, and what HEAD holds can't be read either: the write answers that it may stand and
/// leaves its files, readers hear of them, and the next write finds HEAD as the commit left it, committed or not.
/// Breaks: take the files back whatever HEAD holds, answer well, or return before the journal or the publisher.
#[test]
fn a_write_whose_commit_cannot_be_told_may_stand() {
    for commits in [true, false] {
        let fixture = GitStore::opened();
        let failing = Arc::new(AtomicBool::new(true));
        let fails = Arc::clone(&failing);
        let (publish, started) = Started::of(fixture.root());
        let store = fixture.store_with(Watched::new(move |call| {
            let failing = fails.load(Ordering::SeqCst);
            if failing && call.sub == "fast-import" && !commits {
                return Err(refused());
            }
            let done = call.run()?;
            if failing && (call.sub == "fast-import" || call.sub == "ls-tree") {
                return Err(given_up());
            }
            Ok(done)
        }));
        let store = store.publishing(publish);
        let before = store.written().expect("the journal");
        assert!(
            matches!(store.send_back(), Err(StoreError::MayStand { .. })),
            "{commits}"
        );
        assert_ne!(
            store.written().expect("the journal"),
            before,
            "{commits}: readers hear of the files"
        );
        assert!(started.heard(), "{commits}: the publisher starts");
        failing.store(false, Ordering::SeqCst);
        fixture.next_write();
        assert_eq!(
            fixture.committed(LOG).contains(VERDICT),
            commits,
            "{commits}"
        );
        assert_eq!(fixture.status(), "", "{commits}");
    }
}

#[test]
fn a_git_given_up_on_after_it_committed_keeps_the_write() {
    let fixture = GitStore::opened();
    let store = fixture.store_with(Watched::new(|call| {
        let done = call.run()?;
        if call.sub == "fast-import" {
            return Err(given_up());
        }
        Ok(done)
    }));
    let (written, said) = Warnings::during(|| store.send_back());
    written.expect("the write stands");
    assert!(
        said.contains("git failed after it committed the write"),
        "{said}"
    );
    assert_eq!(fixture.subjects().len(), 1);
    assert_eq!(fixture.status(), "");
}

#[test]
fn a_write_says_what_waits_once_the_oldest_waited_a_minute() {
    for (age, says) in [(20, false), (120, true)] {
        // The branch's one commit, made `age` seconds ago.
        let fixture = GitStore::open();
        fixture.git(&["update-ref", "-d", "refs/heads/tasks"]);
        let at = format!("@{} +0000", jiff::Timestamp::now().as_second() - age);
        let made = command(fixture.root())
            .args(["commit", "-q", "-m", "old"])
            .env("GIT_COMMITTER_DATE", &at)
            .status()
            .expect("git runs");
        assert!(made.success());
        let (written, said) = Warnings::during(|| {
            fixture.store().log("reminders", "reminder", |_| {
                Ok::<_, StoreError>(vec!["{}".to_owned()])
            })
        });
        written.expect("the write");
        assert_eq!(
            said.contains("commits wait for co publish"),
            says,
            "{age}: {said}"
        );
    }
}

/// A write whose look at what waits for co publish fails says so and starts the publisher all the same, since the
/// commits may stay on this machine. Breaks: return on that error unheard, or return after saying it.
#[test]
fn a_write_says_when_it_cannot_tell_what_waits_and_publishes() {
    let fixture = GitStore::open();
    let remote = fixture.root().join(".git/refs/remotes/origin");
    fs::create_dir_all(&remote).expect("the remote's refs");
    fs::write(remote.join("tasks"), format!("{}\n", "1".repeat(40)))
        .expect("a ref to no object");
    let (publish, started) = Started::of(fixture.root());
    let store = fixture.store().publishing(publish);
    let (written, said) = Warnings::during(|| {
        store.log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
    });
    written.expect("the write");
    assert!(
        said.contains("co-store: what waits for co publish is unknown"),
        "{said}"
    );
    assert!(started.heard());
}

/// A stand-in publisher's word that it started, on a pipe in the store's own git folder, which no write reads.
struct Started {
    pipe: PathBuf,
}

impl Started {
    /// The publisher of the store at `root`, and its word.
    fn of(root: &Path) -> (Spawn, Started) {
        let folder = root.join(".git");
        let pipe = folder.join("started");
        let made = process::Command::new("/usr/bin/mkfifo")
            .arg(&pipe)
            .status()
            .expect("mkfifo runs");
        assert!(made.success());
        let program = folder.join("publish");
        program
            .script(&format!("#!/bin/sh\necho started > '{}'\n", pipe.display()))
            .expect("the publisher");
        (
            Spawn::new(program, folder.join("publish.log")),
            Started { pipe },
        )
    }

    /// Whether the publisher started within half a minute: the pipe opens once it writes to it.
    fn heard(self) -> bool {
        let (heard, hears) = mpsc::channel();
        thread::spawn(move || drop(heard.send(fs::read_to_string(&self.pipe))));
        matches!(hears.recv_timeout(Duration::from_secs(30)), Ok(Ok(word)) if word == "started\n")
    }
}

/// Unpublished time is told by the store's clock, as its events' times are.
#[test]
fn a_write_tells_what_waits_by_the_stores_clock() {
    let fixture = GitStore::open();
    fixture.git(&["update-ref", "-d", "refs/heads/tasks"]);
    let made = command(fixture.root())
        .args(["commit", "-q", "-m", "fresh"])
        .status()
        .expect("git runs");
    assert!(made.success());
    let later = Later(jiff::Timestamp::now() + jiff::SignedDuration::from_secs(120));
    let (written, said) = Warnings::during(|| {
        fixture
            .store()
            .with_clock(later)
            .log("reminders", "reminder", |_| {
                Ok::<_, StoreError>(vec!["{}".to_owned()])
            })
    });
    written.expect("the write");
    assert!(said.contains("commits wait for co publish"), "{said}");
}

/// A clock standing at one time.
struct Later(jiff::Timestamp);

impl Clock for Later {
    fn now(&self) -> jiff::Timestamp {
        self.0
    }
}

#[test]
fn a_write_starts_no_upkeep() {
    let fixture = GitStore::opened();
    for (key, value) in [
        ("gc.enabled", "false"),
        ("loose-objects.enabled", "true"),
        ("loose-objects.auto", "-1"),
        ("autoDetach", "false"),
    ] {
        fixture.git(&["config", &format!("maintenance.{key}"), value]);
    }
    fixture.store().send_back().expect("the write");
    let packs =
        fs::read_dir(fixture.root().join(".git/objects/pack")).expect("the packs folder");
    assert_eq!(
        packs
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "pack"))
            .count(),
        0
    );
}

/// A person who signs their own commits: git asks their key for a store's commit too, and the program that asks for its
/// passphrase holds the write, which holds the store.
#[test]
fn a_write_asks_for_no_signature() {
    let fixture = GitStore::opened();
    for (key, value) in [
        ("commit.gpgsign", "true"),
        ("gpg.program", "/usr/bin/false"),
    ] {
        fixture.git(&["config", key, value]);
    }
    fixture.store().send_back().expect("the write");
    assert_ne!(fixture.head(), fixture.base);
}

#[test]
fn an_index_that_git_cannot_take_stops_the_write_after_and_names_why() {
    let fixture = GitStore::opened();
    fs::write(fixture.root().join(".git/index.lock"), "").expect("a lock file");
    fixture.store().send_back().expect("a write takes no index");
    let landed = fixture.head();
    let error = fixture
        .store()
        .send_back()
        .expect_err("git cannot take the index");
    assert!(
        matches!(error, StoreError::Git(RunError::Failed { .. })),
        "{error:?}"
    );
    assert!(error.to_string().contains("index.lock"), "{error}");
    fs::remove_file(fixture.root().join(".git/index.lock")).expect("the lock file goes");
    assert_eq!(fixture.head(), landed);
    fixture.next_write();
}

#[test]
fn a_line_forged_after_co_appended_its_own_is_taken_out_of_the_commit() {
    let fixture = GitStore::opened();
    let root = fixture.root().to_owned();
    fixture.during("fast-import", 0, move || {
        forge(&root.join(LOG));
    });
    fixture.next_write();
    fixture.assert_only_the_write();
}

#[test]
fn a_log_flagged_just_before_the_commit_is_committed_with_the_write() {
    let fixture = GitStore::opened();
    let root = fixture.root().to_owned();
    fixture.during("fast-import", 0, move || {
        git(&root, &["update-index", "--skip-worktree", LOG]);
    });
    fixture.next_write();
    fixture.assert_only_the_write();
}

/// The status that is asked beside the flags doesn't see the change. Break: take that status though a flag was found.
#[test]
fn a_change_that_a_flag_hides_is_dropped_before_the_write_decides() {
    for flag in ["--skip-worktree", "--assume-unchanged"] {
        let fixture = GitStore::opened();
        fixture.git(&["update-index", flag, LOG]);
        forge(&fixture.root().join(LOG));
        let (written, _) = Warnings::during(|| {
            fixture.store().write(|write| {
                assert!(!write.read_log(TASK)?.contains("forged"), "{flag}");
                write.add_lines(TASK, &[VERDICT.to_owned()], "verdict")
            })
        });
        written.expect("the write");
        fixture.assert_only_the_write();
    }
}

/// A git that reads can outlive a killed writer and write the index beside the next one. They meet, so none waits
/// for another. The first three settle a store that no write counted yet, the next two ask before the write takes the
/// lock. Breaks: start them on threads of their own without the lock; ask them in turn.
#[test]
fn the_questions_of_a_write_are_asked_at_once_and_those_under_the_lock_hold_it() {
    let fixture = GitStore::opened();
    let (meet, met) = mpsc::channel();
    let gates = Mutex::new(Vec::new());
    let store = fixture.store_with(Watched::new(move |call| {
        if ["for-each-ref", "ls-files", "status"].contains(&call.sub) {
            let (opens, gate) = mpsc::channel::<()>();
            let mut open = gates.lock().expect("the gates");
            open.push(opens);
            if open.len() == if call.holds() { 3 } else { 2 } {
                open.clear();
            }
            drop(open);
            // It ends once the last is here and lets every gate go.
            let alone = gate.recv_timeout(Duration::from_secs(20))
                == Err(mpsc::RecvTimeoutError::Timeout);
            meet.send((call.holds(), !alone)).expect("the test listens");
        }
        call.run()
    }));
    store.send_back().expect("the first write");
    store.send_back().expect("the next");
    drop(store);
    assert_eq!(
        met.iter().collect::<Vec<_>>(),
        [vec![(true, true); 3], vec![(false, true); 2]].concat()
    );
}

/// The status that a write asked for before it took the lock says nothing of what came between: a writer that was at
/// work then and was cut since, by an odd number in the lock's file or by one that doesn't read, or one that began and was
/// cut since. Break: compare the two numbers alone, or compare none.
#[test]
fn a_line_that_a_cut_writer_left_after_the_look_is_dropped() {
    for (number, since) in [
        ("7\n", "7\n"),
        ("", ""),
        ("12345 and more\n", "12345 and more\n"),
        ("8\n", "9\n"),
    ] {
        let fixture = GitStore::opened();
        fixture.next_write();
        fs::write(fixture.root().join(".lock"), number).expect("the number");
        let (log, lock) = (fixture.root().join(LOG), fixture.root().join(".lock"));
        let looks = AtomicUsize::new(0);
        let store = fixture.store_with(Watched::new(move |call| {
            if call.sub != "status" || looks.fetch_add(1, Ordering::SeqCst) > 0 {
                return call.run();
            }
            // The cut writer let the lock go before this write took it.
            let file = fs::File::open(&lock).expect("the lock file");
            let done = file.try_lock().is_ok().then(|| {
                let done = call.run();
                fs::write(&lock, since).expect("the number since");
                done
            });
            forge(&log);
            done.unwrap_or_else(|| call.run())
        }));
        let (written, _) = Warnings::during(|| {
            store.write(|write| {
                assert!(!write.read_log(TASK)?.contains("forged"), "{number:?}");
                write.add_lines(TASK, &[VERDICT.to_owned()], "verdict")
            })
        });
        written.expect("the write");
        fixture.assert_only_the_write();
    }
}

/// A write that waits its turn asks under the lock for the files of the one before it alone, and still drops a line
/// that no write made. Breaks: settle the store wherever another write was at work, or take its files for whole unasked.
#[test]
fn a_write_that_waited_for_another_settles_only_an_edit() {
    for forged in [false, true] {
        let fixture = GitStore::opened();
        fixture.next_write();
        let (begin, begun) = mpsc::channel();
        let (look, looked) = mpsc::channel();
        let looked = Mutex::new(looked);
        let other = fixture.store_with(Watched::new(move |call| {
            if call.sub == "fast-import" {
                begin.send(()).expect("the next write waits");
                let looked = looked.lock().expect("the look");
                looked
                    .recv_timeout(Duration::from_secs(20))
                    .expect("a look while this write holds the lock");
            }
            call.run()
        }));
        let log = fixture.root().join(LOG);
        let held = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&held);
        let store = fixture.store_with(Watched::new(move |call| {
            if call.holds() {
                seen.lock().expect("the gits").push(call.sub.to_owned());
                return call.run();
            }
            if call.sub == "status" && forged {
                forge(&log);
            }
            let done = call.run();
            if call.sub == "status" {
                look.send(()).expect("the other write waits");
            }
            done
        }));
        let (written, _) = Warnings::during(|| {
            thread::scope(|scope| {
                scope.spawn(|| other.judge("theirs"));
                begun
                    .recv_timeout(Duration::from_secs(20))
                    .expect("the other write holds the lock");
                store.write(|write| {
                    assert!(!write.read_log(TASK)?.contains("forged"));
                    write.add_lines(TASK, &[VERDICT.to_owned()], "verdict")
                })
            })
        });
        written.expect("the write");
        let held = held.lock().expect("the gits").clone();
        match forged {
            false => assert_eq!(held, ["ls-tree", "fast-import"]),
            true => assert!(held.contains(&"checkout".to_owned()), "{held:?}"),
        }
        assert!(fixture.committed(LOG).contains("theirs"));
        fixture.assert_only_the_write();
    }
}

/// Breaks: go on from the commit the look saw though a write landed since, or though a commit that no writer counted did.
#[test]
fn a_commit_between_the_look_and_the_lock_stays_below_the_write() {
    for counted in [true, false] {
        let fixture = GitStore::opened();
        fixture.next_write();
        let root = fixture.root().to_owned();
        let other = fixture.store();
        let looks = AtomicUsize::new(0);
        let store = fixture.store_with(Watched::new(move |call| {
            let done = call.run();
            if call.sub == "status" && looks.fetch_add(1, Ordering::SeqCst) == 0 {
                match counted {
                    true => other.judge("theirs"),
                    false => drop(git(
                        &root,
                        &["commit", "-q", "--allow-empty", "-m", "T-0001: verdict"],
                    )),
                }
            }
            done
        }));
        let (written, _) = Warnings::during(|| store.send_back());
        written.expect("the write");
        assert_eq!(
            fixture.subjects()[1..],
            ["T-0001: verdict", "T-0001: verdict; messages: message"],
            "{counted}"
        );
        assert_eq!(fixture.committed(LOG).contains("theirs"), counted);
        fixture.assert_only_the_write();
    }
}

/// Break: move the mark though the branch did not take the commit, and the next write finds a branch that lost lines.
#[test]
fn a_branch_moved_beside_co_during_the_commit_leaves_the_mark() {
    let fixture = GitStore::opened();
    fixture.next_write();
    let marked = fixture.git(&["rev-parse", MARK]);
    let root = fixture.root().to_owned();
    let store = fixture.store_with(Watched::new(move |call| {
        if call.sub == "fast-import" {
            git(&root, &["commit", "-q", "--allow-empty", "-m", "beside"]);
        }
        call.run()
    }));
    store.send_back().expect_err("the branch moved on");
    assert_eq!(fixture.git(&["rev-parse", MARK]), marked);
    assert_eq!(fixture.status(), "");
    fixture.next_write();
    assert!(!fixture.committed(LOG).contains(r#""changes""#));
}

/// The writer's git hears nothing from `cut` on. Breaks: commit without `feature done`, and a write whose talk was cut
/// lands; move the mark before the branch; or leave git's report of the cut.
#[test]
fn a_talk_cut_short_lands_whole_or_not_at_all() {
    for (cut, lands) in [("checkpoint", false), ("done", true)] {
        let fixture = GitStore::opened();
        fixture.next_write();
        let tools = fixture.outside().join("tools");
        fs::create_dir(&tools).expect("the tools' folder");
        let path = env::var("PATH").expect("the PATH");
        tools
            .join("git")
            .script(&format!(
                "#!/bin/sh\nPATH='{path}'\ncase \" $* \" in *' fast-import '*) while IFS= read -r line; do\n\
                 [ \"$line\" = {cut} ] && break; printf '%s\\n' \"$line\"; done | git \"$@\"; exit ;; esac\n\
                 exec git \"$@\"\n"
            ))
            .expect("the writer's git");
        let ended = fixture
            .cut_writer(usize::MAX, SEND_BACK)
            .env("PATH", format!("{}:{path}", tools.display()))
            .status()
            .expect("the writer runs");
        assert_eq!(ended.success(), lands, "{cut}");
        let reports = fs::read_dir(fixture.root().join(".git")).expect("the git folder");
        let names = reports.map(|entry| entry.expect("an entry").file_name());
        let left: Vec<OsString> = names
            .filter(|name| name.to_string_lossy().starts_with("fast_import_crash"))
            .collect();
        assert!(left.is_empty(), "{cut}: {left:?}");
        assert_eq!(
            fixture.committed(LOG).contains(r#""changes""#),
            lands,
            "{cut}"
        );
        assert_eq!(fixture.status(), "", "{cut}");
        fixture.next_write();
        assert_eq!(
            fixture.git(&["rev-parse", MARK]).trim(),
            fixture.head(),
            "{cut}"
        );
        assert_eq!(
            fixture.committed(LOG).contains(r#""changes""#),
            lands,
            "{cut}"
        );
    }
}

/// Break: commit the edit from an index that lacks the write before it, and that commit takes the write's lines out.
#[test]
fn an_edit_after_a_write_whose_index_stayed_behind_keeps_the_write() {
    let fixture = GitStore::opened();
    let store = fixture.store_with(Watched::new(|call| match call.sub {
        "update-index" => Err(refused()),
        _ => call.run(),
    }));
    store.send_back().expect("the write");
    assert_ne!(fixture.status(), "", "the index stayed behind");
    fs::write(fixture.root().join("T-0001/intake.md"), "# mine\n").expect("an edit");
    fixture.next_write();
    assert_eq!(fixture.committed("T-0001/intake.md"), "# mine\n");
    fixture.assert_only_the_write();
}

#[test]
fn a_forged_file_staged_just_before_the_commit_is_no_part_of_it() {
    let fixture = GitStore::opened();
    let root = fixture.root().to_owned();
    fixture.during("fast-import", 0, move || {
        fs::create_dir(root.join("T-0777")).expect("a folder");
        fs::write(root.join("T-0777/events.jsonl"), format!("{FORGED}\n"))
            .expect("a forged log");
        git(&root, &["add", "-f", "T-0777/events.jsonl"]);
    });
    assert!(!fixture.tree().iter().any(|path| path.starts_with("T-0777")));
    fixture.next_write();
    assert!(!fixture.root().join("T-0777/events.jsonl").exists());
}

#[test]
fn a_line_forged_before_co_read_the_log_stops_the_write() {
    let fixture = GitStore::opened();
    let stopped = fixture.store().write(|write| {
        forge(&fixture.root().join(LOG));
        write.add_lines(TASK, &[VERDICT.to_owned()], "verdict")
    });
    let error = stopped.expect_err("the forged line stops it");
    assert!(
        error
            .to_string()
            .contains("edited outside co while this write decided from it"),
        "{error}"
    );
    assert_eq!(fixture.head(), fixture.base);
    fixture.next_write();
    assert!(
        !fs::read_to_string(fixture.root().join(LOG))
            .expect("the log")
            .contains("forged")
    );
}

#[test]
fn a_log_made_a_link_before_the_append_sends_nothing_there() {
    let fixture = GitStore::opened();
    let theirs = fixture.outside().join("theirs");
    let log = fixture.root().join(LOG);
    let kept = [fs::read(&log).expect("the log"), b"theirs\n".to_vec()].concat();
    let stopped = fixture.store().write(|write| {
        write.add_lines(TASK, &[VERDICT.to_owned()], "verdict")?;
        fs::write(&theirs, &kept).expect("their file");
        fs::remove_file(&log).expect("the log goes");
        symlink(&theirs, &log).expect("a link in its place");
        Ok::<_, StoreError>(())
    });
    assert!(matches!(stopped, Err(StoreError::Io { .. })), "{stopped:?}");
    assert_eq!(fs::read(&theirs).expect("their file"), kept);
    fixture.next_write();
    assert!(!log.is_symlink());
}

#[test]
fn an_edit_of_an_older_message_log_is_dropped() {
    let fixture = GitStore::opened();
    let older = fixture.root().join("messages/1.jsonl");
    fs::create_dir(older.parent().expect("its folder")).expect("the messages folder");
    fs::write(&older, "{}\n").expect("an older log");
    fixture.root().commit_paths(&["."], "rotated");
    fs::write(&older, "{\"forged\": 1}\n").expect("an edit");
    fs::write(fixture.root().join("messages/2.jsonl"), "{\"forged\": 2}\n")
        .expect("a new older log");
    fixture.next_write();
    let names: Vec<String> = fs::read_dir(fixture.root().join(MESSAGES))
        .expect("the messages folder")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        (
            fs::read_to_string(&older).expect("the older log").as_str(),
            names
        ),
        ("{}\n", vec!["1.jsonl".to_owned()])
    );
}

#[test]
fn a_hand_edit_made_meanwhile_waits_for_the_next_write() {
    let fixture = GitStore::opened();
    let intake = fixture.root().join("T-0001/intake.md");
    fixture.during("fast-import", 0, move || {
        fs::write(&intake, "# mine\n").expect("an edit")
    });
    assert_ne!(fixture.committed("T-0001/intake.md"), "# mine\n");
    fixture.next_write();
    assert_eq!(fixture.committed("T-0001/intake.md"), "# mine\n");
}

#[test]
fn a_plan_is_one_commit_after_the_text_it_replaced() {
    let fixture = GitStore::opened();
    let plan = fixture.root().join("T-0001/plan.md");
    fs::write(&plan, "by hand\n").expect("a hand edit");
    let store = fixture.store();
    let replace = || {
        store.write(|write| {
            write.replace(
                TASK,
                TaskFile::Plan,
                |_| Ok::<_, StoreError>("secret plans\n".to_owned()),
                "plan.md",
            )
        })
    };
    assert_eq!(
        replace().expect("the plan"),
        ("by hand\n".to_owned(), "secret plans\n".to_owned())
    );
    assert_eq!(
        fixture.subjects(),
        ["Edits to task files", "T-0001: plan.md"]
    );
    assert_eq!(fixture.committed("T-0001/plan.md"), "secret plans\n");
    assert_eq!(fixture.git(&["show", "HEAD~1:T-0001/plan.md"]), "by hand\n");
    let written = fs::metadata(&plan).expect("the plan");
    replace().expect("the same plan");
    let again = fs::metadata(&plan).expect("the plan");
    assert_eq!((fixture.subjects().len(), again.ino()), (2, written.ino()));
}

/// Replaces of one file in one write each start from what the write left it, and land together.
#[test]
fn a_replace_starts_from_what_this_write_left_the_file() {
    let fixture = GitStore::opened();
    let add = |line: &'static str| {
        move |held: &str| Ok::<_, StoreError>(format!("{held}{line}"))
    };
    let seen = fixture
        .store()
        .write(|write| {
            write.replace(TASK, TaskFile::Plan, add("first\n"), "plan.md")?;
            write.replace(TASK, TaskFile::Plan, add("second\n"), "plan.md")
        })
        .expect("one write of the plan");
    let all = "# plan.md\nfirst\nsecond\n";
    assert_eq!(seen, (all.replace("second\n", ""), all.to_owned()));
    assert_eq!(fixture.committed("T-0001/plan.md"), all);
    assert_eq!(
        fs::read_to_string(fixture.root().join("T-0001/plan.md")).expect("the plan"),
        all
    );
    assert_eq!(fixture.subjects().len(), 1, "{:?}", fixture.subjects());
    assert_eq!(fixture.status(), "");
}

/// A replace names a task whose log exists: a missing task, or a folder with no log, is refused and gets no file.
#[test]
fn a_replace_in_no_task_is_refused_and_writes_nothing() {
    let fixture = GitStore::opened();
    let unlogged = fixture.root().join("T-0003");
    fs::create_dir(&unlogged).expect("a folder with no log");
    let store = fixture.store();
    for task in ["T-0002", "T-0003"] {
        let refused = store.write(|write| {
            write.replace(
                task,
                TaskFile::Plan,
                |_| Ok::<_, StoreError>("mine\n".to_owned()),
                "plan.md",
            )
        });
        assert!(
            matches!(refused, Err(StoreError::NoTask { .. })),
            "{task}: {refused:?}"
        );
    }
    assert!(!fixture.root().join("T-0002").exists());
    assert!(!unlogged.join("plan.md").exists());
    assert_eq!(fixture.head(), fixture.base);
}

#[test]
fn a_change_that_refuses_the_held_text_writes_nothing() {
    let fixture = GitStore::opened();
    let plan = fixture.root().join("T-0001/plan.md");
    fs::write(&plan, "by hand\n").expect("a hand edit");
    let store = fixture.store();
    let refused = store.write(|write| {
        write.replace(
            TASK,
            TaskFile::Plan,
            |held| Err(Refused::Held(held.to_owned())),
            "plan.md",
        )
    });
    assert!(
        matches!(&refused, Err(Refused::Held(held)) if held == "by hand\n"),
        "{refused:?}"
    );
    assert_eq!(fs::read_to_string(&plan).expect("the plan"), "by hand\n");
    assert!(
        !fixture
            .subjects()
            .iter()
            .any(|subject| subject == "T-0001: plan.md"),
        "{:?}",
        fixture.subjects()
    );
}

#[test]
fn a_hand_edit_made_while_a_plan_is_decided_stops_it() {
    let fixture = GitStore::opened();
    let plan = fixture.root().join("T-0001/plan.md");
    let stopped = fixture.store().write(|write| {
        write.replace(
            TASK,
            TaskFile::Plan,
            |before| {
                fs::write(&plan, format!("{before}theirs\n")).expect("their edit");
                Ok::<_, StoreError>("mine\n".to_owned())
            },
            "plan.md",
        )
    });
    let error = stopped.expect_err("their edit stops it");
    assert!(
        error.to_string().contains("run the command again"),
        "{error}"
    );
    assert!(
        fs::read_to_string(&plan)
            .expect("the plan")
            .ends_with("theirs\n")
    );
    assert_eq!(fixture.head(), fixture.base);
}

#[test]
fn a_plan_git_refuses_is_taken_back_unless_somebody_edited_it_since() {
    for (edit, left) in [("", "# plan.md\n"), ("theirs\n", "mine\ntheirs\n")] {
        let fixture = GitStore::opened();
        let plan = fixture.root().join("T-0001/plan.md");
        let theirs = plan.clone();
        let store = fixture.store_with(Watched::new(move |call| {
            if call.sub == "fast-import" {
                let text = fs::read_to_string(&theirs).expect("the plan");
                fs::write(&theirs, text + edit).expect("their edit");
                return Err(refused());
            }
            call.run()
        }));
        let failed = store.write(|write| {
            write.replace(
                TASK,
                TaskFile::Plan,
                |_| Ok::<_, StoreError>("mine\n".to_owned()),
                "plan.md",
            )
        });
        assert!(failed.is_err());
        assert_eq!(
            fs::read_to_string(&plan).expect("the plan"),
            left,
            "{edit:?}"
        );
    }
}

/// A write whose commit fails names its task in the journal, since a reader may have taken the lines meanwhile. Break:
/// name none, and that reader keeps the lines until the next write.
#[test]
fn a_write_taken_back_is_journaled() {
    let fixture = GitStore::opened();
    let store = fixture.store_with(Watched::new(|call| match call.sub {
        "fast-import" => Err(refused()),
        _ => call.run(),
    }));
    let before = store.written().expect("the journal");
    let failed =
        store.write(|write| write.add_lines(TASK, &["a line".to_owned()], "test"));
    assert!(failed.is_err());
    assert_ne!(store.written().expect("the journal"), before);
}

#[test]
fn a_plan_is_written_only_in_the_tasks_own_folder() {
    let fixture = GitStore::opened();
    let elsewhere = fixture.outside().join("elsewhere.md");
    fs::write(&elsewhere, "theirs\n").expect("a file outside");
    let plan = fixture.root().join("T-0001/plan.md");
    fs::remove_file(&plan).expect("the plan goes");
    symlink(&elsewhere, &plan).expect("a link in its place");
    let store = fixture.store();
    let refused = store.write(|write| {
        write.replace(
            TASK,
            TaskFile::Plan,
            |_| Ok::<_, StoreError>("mine\n".to_owned()),
            "plan.md",
        )
    });
    assert!(
        matches!(refused, Err(StoreError::NotOwnFile { .. })),
        "{refused:?}"
    );
    assert_eq!(
        fs::read_to_string(&elsewhere).expect("their file"),
        "theirs\n"
    );
    fs::remove_file(&plan).expect("the link goes");
    fs::write(&plan, [0xff, 0xfe]).expect("no UTF-8");
    let refused = store.write(|write| {
        write.replace(
            TASK,
            TaskFile::Plan,
            |_| Ok::<_, StoreError>("mine\n".to_owned()),
            "plan.md",
        )
    });
    assert!(
        matches!(refused, Err(StoreError::NotUtf8 { .. })),
        "{refused:?}"
    );
}

#[test]
fn an_edit_that_becomes_a_task_before_it_is_staged_is_not_committed() {
    let fixture = GitStore::opened();
    let edit = fixture.root().join("T-0777");
    fs::write(&edit, "x").expect("an edit");
    let left = AtomicBool::new(true);
    let store = fixture.store_with(Watched::new(move |call| {
        if call.sub == "add" && left.swap(false, Ordering::SeqCst) {
            fs::remove_file(&edit).expect("the edit goes");
            fs::create_dir(&edit).expect("a folder in its place");
            fs::write(edit.join(CURRENT), format!("{FORGED}\n")).expect("a forged log");
        }
        call.run()
    }));
    let (written, _) = Warnings::during(|| store.send_back());
    written.expect("the write");
    assert_eq!(fixture.subjects().len(), 1);
    assert!(!fixture.tree().iter().any(|path| path.starts_with("T-0777")));
}

#[test]
fn an_edit_git_cannot_read_stops_no_write() {
    let fixture = GitStore::opened();
    fs::write(fixture.root().join("T-0001/intake.md"), "# mine\n").expect("an edit");
    let unreadable = fixture.root().join("T-0001/notes.md");
    fs::write(&unreadable, "x").expect("a note");
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000))
        .expect("unreadable");
    let (written, said) = Warnings::during(|| fixture.store().send_back());
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o644))
        .expect("readable again");
    written.expect("the write");
    assert!(said.contains("an edit waits for the next write"), "{said}");
    assert_eq!(fixture.committed("T-0001/intake.md"), "# mine\n");
}

#[test]
fn no_write_lands_beside_the_branch() {
    let fixture = GitStore::opened();
    fixture.store().send_back().expect("the write");
    let branch = fixture.head();
    for away in [
        &["checkout", "-q", "--detach", "HEAD~1"][..],
        &["checkout", "-q", "-b", "other"],
    ] {
        fixture.git(away);
        let (at, log) = (
            fixture.head(),
            fs::read(fixture.root().join(LOG)).expect("the log"),
        );
        let error = fixture.store().send_back().expect_err("off the branch");
        assert!(error.to_string().contains("checkout tasks"), "{error}");
        assert_eq!(
            (
                fixture.head(),
                fixture
                    .git(&["rev-parse", "refs/heads/tasks"])
                    .trim()
                    .to_owned()
            ),
            (at, branch.clone())
        );
        assert_eq!(fs::read(fixture.root().join(LOG)).expect("the log"), log);
        fixture.git(&["checkout", "-q", "tasks"]);
    }
    fixture.next_write();
}

#[test]
fn a_hook_of_the_clone_neither_edits_nor_stops_a_write() {
    let fixture = GitStore::opened();
    fixture.hook(
        "pre-commit",
        "echo forged >> T-0001/events.jsonl\ngit add -A\n",
    );
    fixture.hook("commit-msg", "exit 1\n");
    fixture.written();
}

#[test]
fn no_attribute_hides_an_edit_or_refuses_a_write() {
    for (rule, crlf) in [
        ("* text eol=crlf", true),
        ("*.jsonl working-tree-encoding=UTF-16", false),
    ] {
        let fixture = GitStore::opened();
        let everywhere = fixture.root().join(".git/everywhere");
        for file in [fixture.root().join(".gitattributes"), everywhere.clone()] {
            fixture.git(&[
                "config",
                "core.attributesFile",
                &everywhere.display().to_string(),
            ]);
            fs::write(&file, format!("{rule}\n")).expect("an attribute");
            fixture.edit_and_write(crlf);
            fs::remove_file(&file).expect("the attribute goes");
        }
    }
}

#[test]
fn no_line_end_setting_hides_an_edit() {
    let fixture = GitStore::opened();
    fixture.git(&["config", "core.autocrlf", "true"]);
    fixture.edit_and_write(true);
}

#[test]
fn a_staged_repository_its_own_settings_hide() {
    let mut fixture = GitStore::opened();
    fs::write(
        fixture.root().join(".gitmodules"),
        "[submodule \"x\"]\n\tpath = T-0777\n\turl = x\n\tignore = all\n",
    )
    .expect("the modules");
    fixture.root().commit_paths(&["."], "modules");
    fixture.base = fixture.head();
    let head = fixture.head();
    fixture.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{head},T-0777"),
    ]);
    fs::write(fixture.root().join("T-0001/lessons.md"), "an edit\n").expect("an edit");
    fixture.assert_the_write_alone(&["T-0777"]);
    let root = fixture.root().to_owned();
    let base = fixture.base.clone();
    let store = fixture.store_with(Watched::new(move |call| {
        if call.sub == "fast-import" {
            git(
                &root,
                &[
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    &format!("160000,{base},T-0777"),
                ],
            );
        }
        call.run()
    }));
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
        .expect("the write");
    fixture.assert_the_write_alone(&["T-0777"]);
}

#[test]
fn a_sparse_checkout_whose_reset_flags_a_missing_log() {
    let fixture = GitStore::opened();
    fixture.git(&["sparse-checkout", "set", "--no-cone", "/reminders/"]);
    fixture.git(&["rm", "-q", "--cached", "--sparse", LOG]);
    assert!(!fixture.root().join(LOG).exists());
    let (written, _) = Warnings::during(|| {
        fixture.store().log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
    });
    written.expect("the write");
    assert_eq!(
        fixture.committed(LOG),
        fs::read_to_string(fixture.root().join(LOG)).expect("the log")
    );
}

#[test]
fn a_merge_or_a_cherry_pick_left_unfinished() {
    let fixture = GitStore::opened();
    fixture.git(&["checkout", "-q", "-b", "theirs"]);
    fixture.git(&[
        "commit",
        "-q",
        "--allow-empty",
        "--author",
        "Them <them@example.com>",
        "-m",
        "theirs",
    ]);
    fixture.git(&["checkout", "-q", "tasks"]);
    fs::write(fixture.root().join("note.md"), "x").expect("a note");
    fixture.root().commit_paths(&["."], "ours");
    fixture.git(&["merge", "-q", "-s", "ours", "--no-commit", "theirs"]);
    fixture.assert_the_write_alone(&[]);
    fixture.git(&["update-ref", "CHERRY_PICK_HEAD", "theirs"]);
    fixture.assert_the_write_alone(&[]);
    assert!(!fixture.git(&["log", "-1", "--format=%an"]).contains("Them"));
}

#[test]
fn a_write_leaves_what_it_left_with_a_reset_before_each() {
    // Each state of a file in the last commit, the index and the work tree, alone: what the write leaves of it is
    // what one after a reset leaves.
    let fixture = GitStore::opened();
    let root = fixture.root().to_owned();
    let mut states = Vec::new();
    for head in [None, Some("a\n")] {
        for index in [None, Some("a\n"), Some("b\n"), Some("announced\n")] {
            for tree in [None, Some("a\n"), Some("b\n"), Some("a link")] {
                states.push((format!("T-1{:03}", states.len()), head, index, tree));
            }
        }
    }
    let paths = |folder: &str| {
        [
            format!("{folder}/events.jsonl"),
            format!("{folder}/lessons.md"),
        ]
    };
    let put = |folder: &str, text: Option<&str>| {
        for path in paths(folder) {
            let file = root.join(&path);
            fs::create_dir_all(file.parent().expect("its folder")).expect("the folder");
            let _ = fs::remove_file(&file);
            match text {
                Some("a link") => symlink("elsewhere", &file).expect("a link"),
                Some(text) => fs::write(&file, text).expect("the file"),
                None => {}
            }
        }
    };
    let leave = |folder: &str, index: Option<&str>, tree: Option<&str>| {
        let [log, lessons] = paths(folder);
        git(
            &root,
            &[
                "rm",
                "-q",
                "-f",
                "--cached",
                "--ignore-unmatch",
                &log,
                &lessons,
            ],
        );
        if let Some(index) = index {
            put(folder, Some(index));
            let mut args = vec!["add", "-f"];
            if index == "announced\n" {
                args.push("-N");
            }
            args.extend([log.as_str(), lessons.as_str()]);
            git(&root, &args);
        }
        put(folder, tree);
    };
    let store = fixture.store();
    let left = |folder: &str| {
        let [log, lessons] = paths(folder);
        (
            git(&root, &["ls-tree", "-r", "HEAD", "--", folder]),
            [
                store.disk(&log).expect("read"),
                store.disk(&lessons).expect("read"),
            ],
        )
    };
    for (folder, head, ..) in &states {
        put(folder, *head);
    }
    fixture.root().commit_paths(&["."], "held");
    let held = fixture.head();
    for (folder, _, index, tree) in &states {
        leave(folder, *index, *tree);
    }
    fixture.git(&["reset", "-q"]);
    fixture.next_write();
    let expected: Vec<_> = states.iter().map(|(folder, ..)| left(folder)).collect();
    fixture.git(&["reset", "-q", "--hard", &held]);
    fixture.git(&["update-ref", MARK, "HEAD"]);
    for ((folder, head, index, tree), expected) in states.iter().zip(expected) {
        leave(folder, *index, *tree);
        fixture.next_write();
        assert_eq!(
            left(folder),
            expected,
            "last commit {head:?}, index {index:?}, work tree {tree:?}"
        );
    }
}

/// Breaks: lay the guard at each write, ask the store's state under the lock, or leave the index behind the branch, and
/// one starts more; leave the gits that run beside each other out of the writer's own count.
#[test]
fn a_write_starts_one_git_under_the_lock() {
    let fixture = GitStore::opened();
    let ran = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&ran);
    let store = fixture.store_with(Watched::new(move |call| {
        seen.lock()
            .expect("the gits")
            .push((call.sub.to_owned(), call.holds()));
        call.run()
    }));
    let write = || {
        store
            .log("reminders", "reminder", |_| {
                Ok::<_, StoreError>(vec!["{}".to_owned()])
            })
            .expect("the write")
    };
    write();
    ran.lock().expect("the gits").clear();
    System::tell_ended(Used::ended);
    let before = Used::so_far();
    write();
    let mut ran = ran.lock().expect("the gits").clone();
    assert_eq!((Used::so_far() - before).programs, ran.len() as u64);
    // The first two run at the same time.
    ran[..2].sort();
    let ran: Vec<(&str, bool)> = ran
        .iter()
        .map(|(sub, held)| (sub.as_str(), *held))
        .collect();
    assert_eq!(
        ran,
        [
            ("ls-files", false),
            ("status", false),
            ("fast-import", true),
            // The index follows. What is unpublished was told after the first write.
            ("update-index", false),
        ]
    );
}

#[test]
fn a_head_that_is_a_link_to_the_branch() {
    let fixture = GitStore::opened();
    let head = fixture.root().join(".git/HEAD");
    fs::remove_file(&head).expect("HEAD goes");
    symlink("refs/heads/tasks", &head).expect("a link in its place");
    fixture.store().send_back().expect("the write");
}

/// Messages of the message log, in order, with their texts.
fn message(text: &str) -> String {
    format!("{{\"kind\": \"sent\", \"text\": \"{text}\"}}")
}

fn big(mark: &str) -> String {
    format!("{mark}{}", "x".repeat(ROTATE_AT))
}

fn listed(pairs: &[(&str, usize)]) -> Vec<(String, usize)> {
    pairs
        .iter()
        .map(|(name, lines)| ((*name).to_owned(), *lines))
        .collect()
}

#[test]
fn the_write_that_passes_the_limit_renames_the_log_in_a_commit_of_its_own() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    store.send(&["a".to_owned(), "b".to_owned()]);
    assert_eq!(fixture.files(), listed(&[("events.jsonl", 2)]));
    store.send(&[big("c")]);
    assert_eq!(fixture.files(), listed(&[("0001.jsonl", 3)]));
    assert_eq!(
        fixture.subjects(),
        [
            "messages: message",
            "messages: message",
            "messages: message",
            "messages: 0001.jsonl"
        ]
    );
    store.send(&["d".to_owned()]);
    assert_eq!(
        fixture.files(),
        listed(&[("0001.jsonl", 3), ("events.jsonl", 1)])
    );
    assert_eq!(
        store.texts(),
        ["a".to_owned(), "b".to_owned(), big("c"), "d".to_owned()]
    );
}

/// A task's log one byte past the limit: its first event and a long one.
fn long() -> [String; 2] {
    let created = r#"{"v": 1, "kind": "created"}"#.to_owned();
    let note = |fill: &str| format!(r#"{{"v": 1, "kind": "note", "text": "{fill}"}}"#);
    let fill = "x".repeat(ROTATE_AT + 1 - created.len() - note("").len() - 2);
    [created, note(&fill)]
}

/// The names of the files of the task's log.
fn log_files(root: &Path) -> Vec<String> {
    let entries = fs::read_dir(root.join(TASK))
        .expect("the task's folder")
        .flatten();
    let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut names: Vec<String> =
        names.filter(|name| name.starts_with("events")).collect();
    names.sort();
    names
}

/// Breaks: close the log at the limit; take the new line into the part; or close it in a commit of its own.
#[test]
fn the_write_after_a_task_s_log_passed_the_limit_closes_it() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    let [created, note] = long();
    let short = note.replacen('x', "", 1);
    store.judge(&short);
    store.judge(VERDICT);
    assert_eq!(
        log_files(fixture.root()),
        ["events.jsonl"],
        "at the limit it stays"
    );
    store.judge(VERDICT);
    assert_eq!(
        log_files(fixture.root()),
        ["events-0001.jsonl", "events.jsonl"]
    );
    assert_eq!(fixture.committed(LOG), format!("{VERDICT}\n"));
    assert_eq!(
        fixture
            .committed("T-0001/events-0001.jsonl")
            .lines()
            .count(),
        3
    );
    assert_eq!(store.lines(), [&created, &short, VERDICT, VERDICT]);
    assert_eq!(fixture.subjects(), ["T-0001: verdict"; 3]);
    assert_eq!(fixture.status(), "");
}

/// Breaks: write the short file first; or, after a cut, drop the part before the whole log is back.
#[test]
fn a_closed_log_keeps_every_line_once_wherever_the_writer_is_cut() {
    let mut fixture = GitStore::opened();
    let [created, note] = long();
    fixture.store().judge(&note);
    fixture.base = fixture.head();
    let both = [created, note, VERDICT.to_owned()];
    fixture.each_cut(VERDICT, |at, landed| {
        let kept = &both[..2 + usize::from(landed)];
        let met = Arc::new(Mutex::new(vec![fixture.store().lines()]));
        let (reader, seen) = (Store::folder(fixture.root()), Arc::clone(&met));
        // A reader at each git of the write that puts the store in order.
        let next = fixture.store_with(Watched::new(move |call| {
            seen.lock().expect("the reads").push(reader.lines());
            call.run()
        }));
        let (written, _) = Warnings::during(|| {
            next.log("reminders", "reminder", |_| Ok::<_, StoreError>(Vec::new()))
        });
        written.expect("the next write");
        for met in met.lock().expect("the reads").iter() {
            assert!(
                met == kept || *met == both,
                "a reader met {} lines at step {at}",
                met.len()
            );
        }
        assert_eq!(
            (
                fixture.store().lines().as_slice(),
                fixture.status().as_str()
            ),
            (kept, ""),
            "step {at}"
        );
    });
}

/// Break: put the short file back with the lines after it cut off, or leave the part.
#[test]
fn a_commit_git_refuses_opens_the_closed_log_again() {
    let fixture = GitStore::opened();
    let whole = long();
    fixture.store().judge(&whole[1]);
    let refusing = fixture.store_with(Watched::new(|call| match call.sub {
        "fast-import" => Err(refused()),
        _ => call.run(),
    }));
    let written =
        refusing.write(|write| write.add_lines(TASK, &[VERDICT.to_owned()], "verdict"));
    assert!(written.is_err());
    assert_eq!(log_files(fixture.root()), ["events.jsonl"]);
    assert_eq!(
        (
            fixture.store().lines().as_slice(),
            fixture.status().as_str()
        ),
        (&whole[..], "")
    );
}

/// Breaks: close the log a second time beside the part a cut left, and its lines count twice; or write over a folder.
#[test]
fn a_part_that_a_cut_left_is_taken_and_a_held_number_is_passed_over() {
    let folder = TempDir::new().expect("a folder");
    let store = Store::folder(folder.path());
    let task = folder.path().join(TASK);
    fs::create_dir(&task).expect("the task's folder");
    let whole = long();
    fs::write(task.join(CURRENT), whole.join("\n") + "\n").expect("the log");
    fs::write(task.join("events-0001.jsonl"), whole[0].clone() + "\n")
        .expect("half a part");
    store.judge(VERDICT);
    assert_eq!(
        log_files(folder.path()),
        ["events-0001.jsonl", "events.jsonl"]
    );
    assert_eq!(store.lines(), [&whole[0], &whole[1], VERDICT]);
    fs::create_dir(task.join("events-0002.jsonl")).expect("a folder in the way");
    store.judge(&whole[1]);
    store.judge(FORGED);
    assert!(task.join("events-0003.jsonl").is_file());
    assert_eq!(
        store.lines(),
        [&whole[0], &whole[1], VERDICT, &whole[1], FORGED]
    );
}

#[test]
fn a_log_at_the_limit_stays() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    let line = message("");
    let fill = "y".repeat(ROTATE_AT - line.len() - 1);
    store.send(&[fill]);
    assert_eq!(
        fs::metadata(fixture.root().join("messages/events.jsonl"))
            .expect("the log")
            .len() as usize,
        ROTATE_AT
    );
    assert_eq!(fixture.files(), listed(&[("events.jsonl", 1)]));
    store.send(&["z".to_owned()]);
    assert_eq!(fixture.files(), listed(&[("0001.jsonl", 2)]));
}

#[test]
fn the_older_logs_are_counted_on() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    let sent: Vec<String> = (0..12).map(|n| big(&format!("n{n}"))).collect();
    store.send(&sent);
    let names: Vec<String> = fixture.files().into_iter().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        (1..=12)
            .map(|n| format!("{n:04}.jsonl"))
            .collect::<Vec<_>>()
    );
    assert_eq!(store.texts(), sent);
    fixture.git(&["mv", "messages/0012.jsonl", "messages/9999.jsonl"]);
    fixture.git(&["commit", "-q", "-m", "renamed"]);
    store.send(&[big("n12")]);
    assert!(
        fixture
            .files()
            .iter()
            .any(|(name, _)| name == "10000.jsonl")
    );
    assert_eq!(store.texts(), [sent, vec![big("n12")]].concat());
}

#[test]
fn a_folder_or_a_link_holding_the_next_number_is_numbered_past() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    store.send(&["a".to_owned()]);
    let messages = fixture.root().join(MESSAGES);
    fs::create_dir(messages.join("0001.jsonl")).expect("a folder");
    symlink("elsewhere", messages.join("0002.jsonl")).expect("a link");
    fixture
        .root()
        .commit_paths(&["messages/0002.jsonl"], "a link");
    store.send(&[big("b")]);
    assert!(messages.join("0003.jsonl").is_file());
    assert!(messages.join("0002.jsonl").is_symlink());
    assert_eq!(store.texts(), ["a".to_owned(), big("b")]);
}

#[test]
#[cfg_attr(
    target_os = "macos",
    ignore = "APFS takes no file name that is not UTF-8"
)]
fn an_older_log_whose_name_is_not_utf8_is_read_by_that_name() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    store.send(&["a".to_owned()]);
    let name = OsStr::from_bytes(b"0000\xff.jsonl");
    fs::write(
        fixture.root().join(MESSAGES).join(name),
        message("old") + "\n",
    )
    .expect("an older log");
    let (sent, read) = mpsc::channel();
    thread::spawn(move || sent.send(store.texts()));
    let texts = read
        .recv_timeout(Duration::from_secs(10))
        .expect("the read ends");
    assert_eq!(texts, ["old".to_owned(), "a".to_owned()]);
}

#[test]
fn no_other_log_is_renamed() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec![big("r")])
        })
        .expect("a big reminder");
    store
        .write(|write| {
            write.add_lines(TASK, &[big("v")], "verdict")?;
            write.add_lines(MESSAGES, &[message(&big("m"))], "message")
        })
        .expect("the write");
    let reminders: Vec<String> = fs::read_dir(fixture.root().join("reminders"))
        .expect("the reminders")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(reminders, ["events.jsonl"]);
    assert!(fixture.root().join(LOG).exists());
    assert_eq!(fixture.files(), listed(&[("0001.jsonl", 1)]));
    assert_eq!(
        fixture.subjects()[1..],
        ["T-0001: verdict; messages: message", "messages: 0001.jsonl"]
    );
}

#[test]
fn a_plain_store_renames_it_too() {
    let fixture = GitStore::open();
    let folder = fixture.outside().join("plain");
    let store = Store::folder(&folder);
    store.send(&[big("a"), "b".to_owned()]);
    let mut names: Vec<String> = fs::read_dir(folder.join(MESSAGES))
        .expect("the messages")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["0001.jsonl", "events.jsonl"]);
    assert_eq!(store.texts(), [big("a"), "b".to_owned()]);
}

#[test]
fn a_file_that_begins_as_an_older_one_but_differs_is_read_whole() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    let folder = fixture.root().join(MESSAGES);
    fs::create_dir_all(&folder).expect("the messages folder");
    fs::write(folder.join("0001.jsonl"), "a\nb\n").expect("the older file");
    fs::write(folder.join("events.jsonl"), "a\nc\n").expect("the current file");
    assert_eq!(store.read_log(MESSAGES).expect("the log"), "a\nb\na\nc\n");
}

/// A log file that is there but cannot be opened fails the read, which would else leave its lines out unsaid.
#[test]
fn a_log_file_that_cannot_be_opened_fails_the_read() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    store.send(&["a".to_owned(), "b".to_owned()]);
    let current = fixture.root().join(MESSAGES).join(CURRENT);
    fs::set_permissions(&current, fs::Permissions::from_mode(0o000)).expect("unreadable");
    let unopened = store.read_log(MESSAGES);
    fs::set_permissions(&current, fs::Permissions::from_mode(0o644))
        .expect("readable again");
    assert!(
        matches!(unopened, Err(StoreError::Io { .. })),
        "{unopened:?}"
    );
    assert_eq!(store.texts(), ["a", "b"]);
}

/// A file renamed again while each read of the log runs is no busy log: the read refuses it and names it, and one
/// that gives the log gives the whole of it. Breaks: read again without a bound, and it never refuses; take a listed
/// file that is gone for none, and a read leaves its line out.
#[test]
fn a_log_renamed_under_every_read_is_refused() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    store.send(&["a".to_owned()]);
    let log = fixture.root().join(MESSAGES);
    let older = |n: usize| log.join(format!("{n:04}.jsonl"));
    fs::rename(log.join(CURRENT), older(1)).expect("the older file");
    let renaming = AtomicBool::new(true);
    // A read no rename crossed gives the log: the next one is tried, for a minute in all.
    let last = || {
        let started = Instant::now();
        loop {
            let given = store.read_log(MESSAGES);
            let whole = given
                .as_ref()
                .is_ok_and(|text| text.trim_end() == message("a"));
            if !whole || started.elapsed() > Duration::from_secs(60) {
                break given;
            }
        }
    };
    let refused = thread::scope(|scope| {
        scope.spawn(|| {
            let mut n = 1;
            while renaming.load(Ordering::SeqCst)
                && fs::rename(older(n), older(n + 1)).is_ok()
            {
                n += 1;
            }
        });
        let refused = last();
        renaming.store(false, Ordering::SeqCst);
        refused
    });
    assert!(
        matches!(&refused, Err(StoreError::Churning { log: named }) if *named == log),
        "{refused:?}"
    );
}

#[test]
fn an_older_log_that_is_a_link_or_a_folder_stops_no_reader() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    store.send(&["a".to_owned()]);
    symlink("events.jsonl", fixture.root().join("messages/0001.jsonl")).expect("a link");
    fs::create_dir(fixture.root().join("messages/0002.jsonl")).expect("a folder");
    assert_eq!(store.texts(), ["a"]);
}

#[test]
fn a_rename_git_refuses_leaves_the_write_and_is_tried_again() {
    let fixture = GitStore::opened();
    let commits = AtomicUsize::new(0);
    let store = fixture.store_with(Watched::new(move |call| {
        // The rename's commit is the write's second.
        if call.sub == "fast-import" && commits.fetch_add(1, Ordering::SeqCst) == 1 {
            return Err(refused());
        }
        call.run()
    }));
    let said = store.send(&[big("a")]);
    assert!(
        said.contains("a later write renames the log log=messages/events.jsonl"),
        "{said}"
    );
    assert_eq!(
        (fixture.files(), fixture.subjects()),
        (
            listed(&[("events.jsonl", 1)]),
            vec!["messages: message".to_owned()]
        )
    );
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
        .expect("the next write");
    assert_eq!(
        (fixture.files(), store.texts()),
        (listed(&[("0001.jsonl", 1)]), vec![big("a")])
    );
}

#[test]
fn the_rename_holds_the_lock() {
    let fixture = GitStore::opened();
    let lock = fixture.root().join(".lock");
    let held = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&held);
    let store = fixture.store_with(Watched::new(move |call| {
        if call.sub == "fast-import" {
            let file = fs::OpenOptions::new()
                .append(true)
                .open(&lock)
                .expect("the lock file");
            seen.lock()
                .expect("the commits")
                .push(file.try_lock().is_err());
        }
        call.run()
    }));
    store.send(&[big("a")]);
    assert_eq!(
        fixture.subjects(),
        ["messages: message", "messages: 0001.jsonl"]
    );
    assert_eq!(*held.lock().expect("the commits"), [true; 2]);
}

#[test]
fn a_git_given_up_on_after_it_renamed_the_log_keeps_it() {
    let fixture = GitStore::opened();
    let commits = AtomicUsize::new(0);
    let store = fixture.store_with(Watched::new(move |call| {
        let done = call.run()?;
        if call.sub == "fast-import" && commits.fetch_add(1, Ordering::SeqCst) == 1 {
            return Err(given_up());
        }
        Ok(done)
    }));
    assert_eq!(store.send(&[big("a")]), "");
    assert_eq!(
        (fixture.files(), store.texts()),
        (listed(&[("0001.jsonl", 1)]), vec![big("a")])
    );
}

#[test]
fn a_line_forged_as_the_log_is_renamed_is_in_neither() {
    for at in ["events.jsonl", "0001.jsonl"] {
        let fixture = GitStore::opened();
        let folder = fixture.root().join(MESSAGES);
        let commits = AtomicUsize::new(0);
        let store = fixture.store_with(Watched::new(move |call| {
            // The rename's commit is the write's second.
            if call.sub == "fast-import" && commits.fetch_add(1, Ordering::SeqCst) == 1 {
                forge(&folder.join(at));
            }
            call.run()
        }));
        store.send(&[big("a")]);
        fixture.next_write();
        assert_eq!(fixture.files(), listed(&[("0001.jsonl", 1)]), "{at}");
        assert_eq!(store.texts(), [big("a")], "{at}");
    }
}

/// A folder comes to stand where the new file goes, so the rename fails. Break: rename by hand, and the new file stays
/// beside it.
#[test]
fn a_file_that_does_not_take_its_place_leaves_nothing_behind() {
    let folder = TaskFolder::open();
    folder.create("One", &session("local_x"));
    let task = folder.root().join(TASK);
    let names = || -> BTreeSet<OsString> {
        let entries = fs::read_dir(&task).expect("the task's folder");
        entries
            .map(|entry| entry.expect("an entry").file_name())
            .collect()
    };
    let mut before = names();
    let text = |_: &str| {
        fs::create_dir_all(task.join("spec.md/kept")).expect("a folder in its place");
        Ok::<_, StoreError>("found\n".to_owned())
    };
    folder
        .store()
        .write(|write| write.replace(TASK, TaskFile::Spec, text, "spec.md"))
        .expect_err("a folder stands there");
    before.insert("spec.md".into());
    assert_eq!(names(), before);
}

#[test]
fn only_co_writes_its_files_in_any_spelling_the_disk_opens() {
    for owned in [
        "T-0001/events.jsonl",
        "messages/0001.jsonl",
        "T-0001/status.md",
        "T-0001/.status-x",
        "T-0001/threads/ada-company-9.md",
        "T-0001/meetings.md",
        "t-0001/EVENTS.JSONL",
        "T-0001/\u{fb06}atus.md",
        "T-0001/\u{17f}tatus.md",
        "T-0001//./events.jsonl",
        "MESSAGES/events.jsonl",
    ] {
        assert!(Store::owned(owned), "{owned}");
    }
    for hand in [
        "T-0001/plan.md",
        "T-0001/lessons.md",
        "events.jsonl",
        "T-0001/x/events.jsonl",
        "messages/x.md",
    ] {
        assert!(!Store::owned(hand), "{hand}");
    }
}

#[test]
fn the_company_store_is_written_from_the_named_checkout_alone() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let other = clones.clone("other");
    let link = clones.dir().join("link");
    symlink(&main, &link).expect("a link to the main checkout");
    let write = |store: &Store| {
        store.log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
    };
    write(&clones.store(&main, Writers::Only(Some(main.clone()))))
        .expect("the named checkout");
    write(&clones.store(&main, Writers::Only(Some(link)))).expect("another path to it");
    let error = write(&clones.store(&other, Writers::Only(Some(main.clone()))))
        .expect_err("another clone");
    assert!(
        error
            .to_string()
            .contains(&format!("written from {} alone", main.display())),
        "{error}"
    );
    clones
        .store(&other, Writers::Only(Some(main.clone())))
        .start()
        .expect_err("another clone starts no store");
    assert!(!other.join(".tasks").exists());
    let error = write(&clones.store(&main, Writers::Only(None))).expect_err("no writer");
    assert!(
        error
            .to_string()
            .contains("`[store] writer` in build/approvals.toml is missing"),
        "{error}"
    );
    let nowhere = clones.dir().join("nowhere");
    let error = write(&clones.store(&main, Writers::Only(Some(nowhere))))
        .expect_err("a checkout gone");
    assert!(error.to_string().contains("written from"), "{error}");
}

/// Breaks: make the work tree before its first commit, and the second start finds a store with no commit; count a dot
/// file as an entry, and the started store looks used.
#[test]
fn a_store_whose_first_commit_git_refuses_is_started_by_the_next_write() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let store = clones.store(&main, Writers::Only(Some(main.clone())));
    git(&main, &["config", "user.name", ""]);
    let error = store.start().expect_err("git commits for nobody");
    assert!(error.to_string().contains("empty ident name"), "{error}");
    assert!(!main.join(".tasks").exists());
    git(&main, &["config", "--unset", "user.name"]);
    store.start().expect("a store");
    assert_eq!(
        git(&main, &["ls-tree", "-r", "--name-only", "tasks"]).trim(),
        ".gitignore"
    );
    assert!(
        store.is_new().expect("the store's folder"),
        "its own files are no first task"
    );
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
        .expect("a write");
}

#[test]
fn a_work_tree_that_names_its_git_folder_from_where_it_is() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let store = clones.store(&main, Writers::Any);
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["1".to_owned()])
        })
        .expect("the write");
    let link = main.join(".tasks/.git");
    let named = fs::read_to_string(&link).expect("the link");
    let folder = fs::canonicalize(named.trim().trim_start_matches("gitdir:").trim())
        .expect("the git folder");
    let inside = folder
        .strip_prefix(fs::canonicalize(&main).expect("the checkout"))
        .expect("the git folder is in the checkout");
    fs::write(&link, format!("gitdir: ../{}\n", inside.display()))
        .expect("a relative link");
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["2".to_owned()])
        })
        .expect("the next write");
    assert_eq!(store.read_log("reminders").expect("the log"), "1\n2\n");
}

/// Break: make the tree again in a read, and the read before the write finds the reminder; or drop every missing entry
/// with `git worktree prune`, and the other work tree's is gone after the write.
#[test]
fn a_work_tree_deleted_by_hand_is_made_again_by_a_write_alone() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let store = clones.store(&main, Writers::Any);
    let other = clones.dir().join("other");
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "other",
            &other.display().to_string(),
        ],
    );
    fs::remove_dir_all(&other).expect("another work tree's folder gone");
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["1".to_owned()])
        })
        .expect("the write");
    fs::remove_dir_all(main.join(".tasks")).expect("deleted by hand");
    let trees = git(&main, &["worktree", "list", "--porcelain"]);
    assert!(
        matches!(store.tasks(), Err(StoreError::Gone { root }) if root == main.join(".tasks"))
    );
    assert!(matches!(
        store.read_log("reminders"),
        Err(StoreError::Gone { .. })
    ));
    assert_eq!(git(&main, &["worktree", "list", "--porcelain"]), trees);
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["2".to_owned()])
        })
        .expect("the next write");
    assert_eq!(store.read_log("reminders").expect("the log"), "1\n2\n");
    let listed = git(&main, &["worktree", "list", "--porcelain"]);
    assert_eq!(
        listed.matches("branch refs/heads/other").count(),
        1,
        "{listed}"
    );
    assert_eq!(
        listed.matches("branch refs/heads/tasks").count(),
        1,
        "{listed}"
    );
}

/// A clone that only reads: its refusal names a command, and that command brings the store back, whether or not git
/// still lists the store. Break: read the missing log as an empty one, or name another path. Break: ask git's list
/// alone; a pruned store reads as an empty one.
#[test]
fn a_reader_of_a_deleted_store_is_told_the_command_that_brings_it_back() {
    let clones = Clones::open();
    let main = clones.clone("main");
    clones
        .store(&main, Writers::Any)
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["1".to_owned()])
        })
        .expect("the write");
    let reader = clones.store(&main, Writers::Only(Some(clones.dir().to_path_buf())));
    for pruned in [false, true] {
        fs::remove_dir_all(main.join(".tasks")).expect("deleted by hand");
        if pruned {
            git(&main, &["worktree", "prune"]);
        }
        // The owner's hold is in the staff log: no roster is an empty one, which would read as no hold.
        assert!(Roster::of(&reader).is_err(), "no roster, pruned: {pruned}");
        let gone = reader
            .read_log("reminders")
            .expect_err("no store")
            .to_string();
        let command = gone.rsplit(": git ").next().expect("the command");
        git(clones.dir(), &command.split(' ').collect::<Vec<_>>());
        assert_eq!(reader.read_log("reminders").expect("the log"), "1\n");
    }
}

/// A process that may not look into the store, as a sandbox denies one, changes nothing in git. Break: ask
/// `exists()` in `present`, and the entry of the store it cannot see is taken for a deleted one's.
#[test]
fn a_store_this_process_may_not_read_is_an_error_and_keeps_its_entry() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let store = clones.store(&main, Writers::Any);
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["1".to_owned()])
        })
        .expect("the write");
    let root = main.join(".tasks");
    let trees = git(&main, &["worktree", "list", "--porcelain"]);
    fs::set_permissions(&root, fs::Permissions::from_mode(0o000))
        .expect("the store closed");
    let read = store.tasks().map(|_| ());
    let written = store.log("reminders", "reminder", |_| {
        Ok::<_, StoreError>(vec!["2".to_owned()])
    });
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755))
        .expect("the store open again");
    for refused in [read, written] {
        assert!(
            matches!(&refused, Err(StoreError::Io { path, source })
                if *path == root.join(".git") && source.kind() == io::ErrorKind::PermissionDenied),
            "{refused:?}"
        );
    }
    assert_eq!(git(&main, &["worktree", "list", "--porcelain"]), trees);
    assert_eq!(store.read_log("reminders").expect("the log"), "1\n");
}

/// Break: `--force` whatever else holds the branch, and git checks it out twice.
#[test]
fn a_store_whose_branch_another_work_tree_holds_is_not_made_again() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let store = clones.store(&main, Writers::Any);
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["1".to_owned()])
        })
        .expect("the write");
    fs::remove_dir_all(main.join(".tasks")).expect("deleted by hand");
    let second = clones.dir().join("second").display().to_string();
    git(
        &main,
        &["worktree", "add", "-q", "--force", &second, "tasks"],
    );
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["2".to_owned()])
        })
        .expect_err("the branch is held");
    assert!(!main.join(".tasks").exists());
}

/// Tags that hide a branch.
trait Tagged {
    /// Tags named as the store's branch, which git reads before it, at a forged commit.
    fn tag_over_the_branch(&self);
}

impl Tagged for Path {
    fn tag_over_the_branch(&self) {
        let forged = git(self, &["commit-tree", "HEAD^{tree}", "-m", "forged"]);
        for name in [
            "tasks",
            "origin/tasks",
            "heads/tasks",
            "remotes/origin/tasks",
        ] {
            git(self, &["tag", name, forged.trim()]);
        }
    }
}

#[test]
fn a_work_tree_made_again_takes_the_local_branch_not_its_tag() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let store = clones.store(&main, Writers::Any);
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["real".to_owned()])
        })
        .expect("the write");
    git(
        &main,
        &[
            "worktree",
            "remove",
            "--force",
            &main.join(".tasks").display().to_string(),
        ],
    );
    main.tag_over_the_branch();
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["next".to_owned()])
        })
        .expect("the next write");
    assert_eq!(
        store.read_log("reminders").expect("the log"),
        "real\nnext\n"
    );
}

#[test]
fn a_first_write_takes_origins_branch_not_its_tag() {
    let clones = Clones::open();
    let main = clones.clone("main");
    clones
        .store(&main, Writers::Any)
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["real".to_owned()])
        })
        .expect("the write");
    git(
        &main.join(".tasks"),
        &["push", "-q", "origin", "HEAD:refs/heads/tasks"],
    );
    let early = clones.clone("early");
    git(&early, &["update-ref", "-d", "refs/remotes/origin/tasks"]);
    let head = git(&early, &["rev-parse", "HEAD"]);
    git(
        &early,
        &[
            "push",
            "-q",
            "origin",
            &format!("{}:refs/tags/tasks", head.trim()),
        ],
    );
    let store = clones.store(&early, Writers::Any);
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["next".to_owned()])
        })
        .expect("the write");
    assert_eq!(
        store.read_log("reminders").expect("the log"),
        "real\nnext\n"
    );
}

#[test]
fn what_waits_is_counted_from_the_branch() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let store = clones.store(&main, Writers::Any);
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["real".to_owned()])
        })
        .expect("the write");
    git(
        &main.join(".tasks"),
        &["push", "-q", "origin", "HEAD:refs/heads/tasks"],
    );
    git(&main, &["fetch", "-q", "origin"]);
    main.tag_over_the_branch();
    assert_eq!(store.unpublished().expect("the count"), None);
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["next".to_owned()])
        })
        .expect("the next write");
    assert_eq!(
        store
            .unpublished()
            .expect("the count")
            .map(|waiting| waiting.count),
        Some(1)
    );
}

/// Breaks: ask git where both refs name one commit; or take two refs that no file tells of for one commit.
#[test]
fn git_is_asked_what_waits_unless_both_refs_name_one_commit() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let asked = Arc::new(AtomicUsize::new(0));
    let counting = Watched::counting(Arc::clone(&asked));
    clones
        .store(&main, Writers::Any)
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["real".to_owned()])
        })
        .expect("the write");
    let store = Store::branch(main.join(".tasks"), Writers::Any, counting);
    let waiting = || {
        let waiting = store.unpublished().expect("the count");
        waiting.map(|waiting| waiting.count)
    };
    assert!(waiting().is_some(), "origin has no such branch");
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    git(
        &main.join(".tasks"),
        &["push", "-q", "origin", "HEAD:refs/heads/tasks"],
    );
    git(&main, &["fetch", "-q", "origin"]);
    assert_eq!(waiting(), None);
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    fs::remove_file(main.join(".git/refs/heads/tasks")).expect("a loose ref");
    fs::remove_file(main.join(".git/refs/remotes/origin/tasks")).expect("a loose ref");
    assert!(store.unpublished().is_err(), "nothing tells of either");
}

/// Breaks, each in turn: ask git after each write; go by what was told before a push; or by the oldest commit however long it
/// waits.
#[test]
fn a_write_asks_git_what_waits_once_after_each_push() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let asked = Arc::new(AtomicUsize::new(0));
    let counting = Watched::counting(Arc::clone(&asked));
    let clock = Hands::at(jiff::Timestamp::now());
    let store = Store::branch(main.join(".tasks"), Writers::Any, counting);
    let store = store.with_clock(clock.clone());
    let write = || {
        let written = store.log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["real".to_owned()])
        });
        written.expect("the write");
    };
    let push = || {
        let branch = "HEAD:refs/heads/tasks";
        git(&main.join(".tasks"), &["push", "-q", "origin", branch]);
        git(&main, &["fetch", "-q", "origin"]);
    };
    write();
    for pushes in 1..=2 {
        push();
        asked.store(0, Ordering::Relaxed);
        for _ in 0..3 {
            write();
        }
        assert_eq!(asked.load(Ordering::Relaxed), 1, "after push {pushes}");
    }

    clock.pass(jiff::SignedDuration::from_secs(90));
    let ((), said) = Warnings::during(write);
    assert!(said.contains("commits wait for co publish"), "{said}");
    assert!(said.contains("commits=4"), "each of them counts: {said}");
}

/// A commit time git prints as no time is an error, never a commit unpublished since 1970.
#[test]
fn an_unpublished_commit_whose_time_reads_as_none_is_an_error() {
    let clones = Clones::open();
    let main = clones.clone("main");
    clones
        .store(&main, Writers::Any)
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["real".to_owned()])
        })
        .expect("the write");
    let garbled = Watched::new(|call: &Call<'_>| {
        let done = call.run()?;
        if call.sub == "log" && call.names("--not") {
            return Ok(Done {
                stdout: b"garbled\n".to_vec(),
                ..done
            });
        }
        Ok(done)
    });
    let store = Store::branch(main.join(".tasks"), Writers::Any, garbled);
    let waiting = store.unpublished();
    assert!(
        matches!(waiting, Err(StoreError::Time { .. })),
        "{waiting:?}"
    );
}

/// The writer the cut tests start as a child of this test binary: it writes `CO_STORE_CUT_WORK` to the store at
/// `CO_STORE_CUT_ROOT` and exits at its git step `CO_STORE_CUT_AT`, before or after a git.
#[test]
#[ignore = "the child the cut tests start"]
fn writer_cut_at_a_step() {
    let given = |name| env::var(name).expect("the cut tests give it");
    let (root, work) = (given(CUT_ROOT), given(CUT_WORK));
    let at: usize = given(CUT_AT).parse().expect("a step");
    let steps = AtomicUsize::new(0);
    let step = move || {
        if steps.fetch_add(1, Ordering::SeqCst) == at {
            process::exit(CUT);
        }
    };
    let store = Store::branch(
        root,
        Writers::Any,
        Watched::new(move |call| {
            step();
            let done = call.run();
            step();
            done
        }),
    );
    match work.as_str() {
        SEND_BACK => store.send_back().expect("the write"),
        VERDICT => store.judge(VERDICT),
        text => {
            store.send(&[big(text)]);
        }
    }
}

#[test]
fn a_verdict_and_its_notice_are_both_written_or_neither_wherever_the_writer_is_cut() {
    let fixture = GitStore::opened();
    fixture.each_cut(SEND_BACK, |at, landed| {
        fixture.next_write();
        let wrote = (
            fixture.committed(LOG).contains(r#""changes""#),
            fixture
                .committed("messages/events.jsonl")
                .contains("sent back"),
            fs::read_to_string(fixture.root().join(LOG))
                .expect("the log")
                .contains(r#""changes""#),
        );
        assert_eq!(wrote, (landed, landed, landed), "step {at}");
    });
}

#[test]
fn a_renamed_message_log_keeps_every_line_once_wherever_the_writer_is_cut() {
    let mut fixture = GitStore::opened();
    fixture.store().send(&["first".to_owned()]);
    fixture.base = fixture.head();
    let both = ["first".to_owned(), big("second")];
    fixture.each_cut("second", |at, landed| {
        let store = fixture.store();
        let met = store.texts();
        fixture.next_write();
        let kept = both[..1 + usize::from(landed)].to_vec();
        assert_eq!(store.texts(), kept, "step {at}");
        assert!(met == kept || met == both, "what a reader met at step {at}");
        store.send(&[big("third")]);
        assert_eq!(
            store.texts(),
            [kept, vec![big("third")]].concat(),
            "step {at}"
        );
        assert!(
            !fixture.root().join("messages/events.jsonl").exists(),
            "step {at}"
        );
    });
}

#[test]
fn the_variables_git_gives_a_hook_name_no_other_repository() {
    let fixture = GitStore::opened();
    let other = fixture.outside().join("other");
    fs::create_dir(&other).expect("their folder");
    git(&other, &["init", "-q"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
    let theirs = other.display().to_string();
    let named = [
        ("GIT_DIR", format!("{theirs}/.git")),
        ("GIT_WORK_TREE", theirs.clone()),
        ("GIT_INDEX_FILE", format!("{theirs}/.git/index")),
        ("GIT_OBJECT_DIRECTORY", format!("{theirs}/.git/objects")),
        ("GIT_COMMON_DIR", format!("{theirs}/.git")),
        ("GIT_PREFIX", "T-0001/".to_owned()),
    ];
    let mut writer = fixture.cut_writer(usize::MAX, SEND_BACK);
    let exit = writer.envs(named).status().expect("the writer runs").code();
    assert_eq!(exit, Some(0));
    assert_eq!(
        (
            git(&other, &["log", "--all", "--format=%s"]),
            git(&other, &["ls-files"])
        ),
        ("theirs\n".to_owned(), String::new())
    );
    assert_eq!(fixture.subjects(), ["T-0001: verdict; messages: message"]);
}
#[test]
fn a_writer_killed_while_its_git_runs_leaves_the_lock_to_that_git() {
    // The writer's git tells `commits` that a commit began and ends it once `go` is written: the writer is killed while
    // it runs.
    let fixture = GitStore::opened();
    let [commits, go, tools] =
        ["commits", "go", "tools"].map(|name| fixture.outside().join(name));
    let made = process::Command::new("mkfifo")
        .args([&commits, &go])
        .status();
    assert!(made.expect("mkfifo runs").success());
    let path = env::var("PATH").expect("the PATH");
    fs::create_dir(&tools).expect("the tools' folder");
    tools
        .join("git")
        .script(&format!(
            "#!/bin/sh\ncase \" $* \" in *' fast-import '*) echo began > '{}'; read _ < '{}'; exit 1 ;; esac\n\
             PATH='{path}' exec git \"$@\"\n",
            commits.display(),
            go.display()
        ))
        .expect("the writer's git");
    let mut writer = fixture
        .cut_writer(usize::MAX, SEND_BACK)
        .env("PATH", format!("{}:{path}", tools.display()))
        .spawn()
        .expect("the writer runs");
    let began = in_time(move || fs::read_to_string(&commits));
    assert_eq!(
        began.expect("the commit begins").expect("the pipe"),
        "began\n"
    );
    writer.kill().expect("the writer is killed");
    writer.wait().expect("the writer ended");
    let lock = fs::OpenOptions::new()
        .append(true)
        .open(fixture.root().join(".lock"))
        .expect("the lock file");
    assert!(
        matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)),
        "the git the writer started holds it"
    );
    let freed = in_time(move || {
        fs::write(&go, "\n")?;
        lock.lock()
    });
    freed
        .expect("the lock goes with the git")
        .expect("the lock");
    fixture.next_write();
    assert!(!fixture.committed(LOG).contains(r#""changes""#));
}

#[test]
fn a_log_that_is_a_link_is_read_as_none_and_dropped_at_the_next_write() {
    let fixture = GitStore::opened();
    let target = fixture.root().join(".git/elsewhere");
    fs::write(&target, format!("{FORGED}\n")).expect("their file");
    let link = fixture.root().join("T-0777/events.jsonl");
    fs::create_dir(fixture.root().join("T-0777")).expect("a folder");
    symlink(&target, &link).expect("a link");
    assert_eq!(
        fixture.store().disk("T-0777/events.jsonl").expect("a read"),
        None
    );
    fixture.next_write();
    assert!(!link.is_symlink());
    assert_eq!(
        fs::read_to_string(&target).expect("their file"),
        format!("{FORGED}\n")
    );
}

#[test]
fn the_companys_store_takes_the_writer_of_the_approvals() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let elsewhere = clones.dir().join("elsewhere");
    let mut approvals = Config::load(&Build::compiled())
        .expect("this checkout's build files load")
        .approvals;
    approvals.writer = Some(elsewhere.clone());
    let store = Store::company(&main, &approvals, System::default());
    assert_eq!(store.root(), main.join(".tasks"));
    let error = store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
        .expect_err("another checkout writes");
    assert!(
        error
            .to_string()
            .contains(&format!("written from {} alone", elsewhere.display())),
        "{error}"
    );
}

/// Break: leave a store without a named writer with none, and nothing writes it.
#[test]
fn the_companys_store_is_written_from_its_own_checkout_where_the_approvals_name_none() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let mut approvals = Config::load(&Build::compiled())
        .expect("this checkout's build files load")
        .approvals;
    approvals.writer = None;
    let store = Store::company(&main, &approvals, System::default());
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
        .expect("its own checkout writes");
}

/// What a log's lines or a file's change refuse with in these tests: the store's error, or their own.
#[derive(Debug, thiserror::Error)]
enum Refused {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("the reminder is taken")]
    Taken,
    #[error("the held text is refused: {0}")]
    Held(String),
}

#[test]
fn a_log_whose_lines_refuse_writes_nothing() {
    let fixture = GitStore::opened();
    let store = fixture.store();
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, Refused>(vec!["first".to_owned()])
        })
        .expect("the first reminder");
    let head = fixture.head();
    let refused = store.log("reminders", "reminder", |log| {
        assert_eq!(log, "first\n");
        Err::<Vec<String>, _>(Refused::Taken)
    });
    assert!(matches!(refused, Err(Refused::Taken)), "{refused:?}");
    assert_eq!((fixture.head(), fixture.status()), (head, String::new()));
    assert_eq!(
        fs::read_to_string(fixture.root().join("reminders/events.jsonl"))
            .expect("the log"),
        "first\n"
    );
}

/// A row that is no line, as one with a field that does not serialize.
#[derive(Serialize)]
struct Torn {
    #[serde(serialize_with = "Torn::fail")]
    field: (),
}

impl Torn {
    fn fail<S: Serializer>((): &(), _: S) -> Result<S::Ok, S::Error> {
        Err(S::Error::custom("no text"))
    }
}

impl LogRow for Torn {
    const FOLDER: &'static str = "reminders";
}

/// Break: drop the row that is no line, and write the others.
#[test]
fn a_row_that_is_no_line_writes_nothing_of_its_write() {
    let fixture = GitStore::opened();
    let head = fixture.head();
    let refused = fixture.store().write(|write| {
        write.add_lines("notes", &["{}".to_owned()], "note")?;
        write.add_rows(&[Torn { field: () }], "reminder")
    });
    let folder = refused.map_err(|error| match error {
        StoreError::Unwritten { folder, .. } => folder.to_owned(),
        other => other.to_string(),
    });
    assert_eq!(folder, Err("reminders".to_owned()));
    assert_eq!((fixture.head(), fixture.status()), (head, String::new()));
}

/// Two writers that start a new clone's store at once: the second waits for the first's work tree and writes into it.
#[test]
fn two_writers_start_a_new_clones_store_once() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let slow = || {
        Watched::new(|call: &Call<'_>| {
            if call.sub == "worktree" && call.names("add") {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "nothing says that the other writer waits for the start's lock"
                )]
                thread::sleep(Duration::from_millis(300));
            }
            call.run()
        })
    };
    let stores = [
        Store::branch(main.join(".tasks"), Writers::Any, slow()),
        Store::branch(main.join(".tasks"), Writers::Any, slow()),
    ];
    let start = Barrier::new(stores.len());
    let written: Vec<Result<(), StoreError>> = thread::scope(|scope| {
        let writers: Vec<_> = stores
            .iter()
            .enumerate()
            .map(|(n, store)| {
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    store.log("reminders", "reminder", |_| {
                        Ok::<_, StoreError>(vec![n.to_string()])
                    })
                })
            })
            .collect();
        writers
            .into_iter()
            .map(|writer| writer.join().expect("a writer"))
            .collect()
    });
    assert!(written.iter().all(Result::is_ok), "{written:?}");
    let log = clones
        .store(&main, Writers::Any)
        .read_log("reminders")
        .expect("the log");
    assert_eq!(log.lines().count(), 2, "{log}");
}

/// The store's line goes on a line of its own after an exclude file whose last line has no end, whatever bytes the
/// file holds.
#[test]
fn the_store_is_excluded_on_a_line_of_its_own() {
    let clones = Clones::open();
    let main = clones.clone("main");
    let exclude = main.join(".git/info/exclude");
    fs::write(&exclude, b"# theirs \xff\n*.swp")
        .expect("an exclude with no last newline");
    clones
        .store(&main, Writers::Any)
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["1".to_owned()])
        })
        .expect("the write");
    assert_eq!(
        fs::read(&exclude).expect("the exclude"),
        b"# theirs \xff\n*.swp\n/.tasks/\n"
    );
    assert_eq!(
        git(&main, &["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
}

/// Break: commit by the repository's settings, as before, and a `git config user.name` in any worktree names every
/// later commit of co's.
#[test]
fn co_commits_by_the_users_own_name_not_the_repositorys() {
    let fixture = GitStore::opened();
    fixture.git(&["config", "user.name", "trial"]);
    fixture.git(&["config", "user.email", "trial@example.com"]);
    let own = Watched::new(|call: &Call<'_>| {
        let done = call.run();
        if call.sub == "config" && call.names("--global") {
            let value: &[u8] = if call.names("user.name") {
                b"Owner\n"
            } else {
                b"owner@example.com\n"
            };
            return Ok(Done {
                code: Some(0),
                stdout: value.to_vec(),
                ..done.unwrap_or_else(|e| panic!("{e}"))
            });
        }
        done
    });
    let store = fixture.store_with(own);
    store
        .log("reminders", "reminder", |_| {
            Ok::<_, StoreError>(vec!["{}".to_owned()])
        })
        .expect("the write");
    assert_eq!(
        fixture.git(&["log", "-1", "--format=%an <%ae>"]).trim(),
        "Owner <owner@example.com>"
    );
}
