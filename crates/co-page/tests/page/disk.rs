//! `disk.look`: what the page reads of the machine's disk, and what a new look reads.

use std::fs;
use std::path::Path;
use std::process;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use co_core::daemon::Serves as _;
use co_core::{Build, Command, CommandRunner, Done, RunError, System, SystemClock};
use co_disk::KindName;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::room::{Part, Room};
use co_page::disk::{AskDisk, DiskLooker, DiskLooks, DiskStands};
use tempfile::TempDir;

/// The settings that let the cache go.
const CACHE: &str = r#"
repos = []
clones = []
[[caches]]
name = "packages"
path = "cache"
"#;

/// The settings that let nothing go.
const NOTHING: &str = "repos = []\nclones = []\n";

/// git as it is, and a machine where nobody uses anything: `lsof` answers once the test lets it, and Docker as told.
struct Machine {
    go: Mutex<Receiver<()>>,
    docker: i32,
}

impl CommandRunner for Machine {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let (code, stdout) = match command.argv()[0].as_str() {
            "lsof" => {
                let go = self.go.lock().expect("one look at a time");
                go.recv_timeout(Duration::from_secs(30)).expect("the test's go");
                (0, "p1\ncinit\nn/\n")
            }
            "docker" => (self.docker, ""),
            _ => return System::default().run(command),
        };
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(code),
            signal: None,
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }
}

/// A home whose cache holds one file, and the company's checkout beside it.
struct Page {
    home: TempDir,
    room: Arc<Room>,
    looks: DiskLooks,
    go: Sender<()>,
}

impl Page {
    /// A page over settings that origin's main holds as `main`, and the working tree as `tree`.
    fn open(main: &str, tree: &str, docker: i32) -> Page {
        let home = tempfile::tempdir().expect("a folder");
        let company = home.path().join("company");
        fs::create_dir_all(home.path().join("cache")).expect("a cache");
        fs::write(home.path().join("cache/package"), "x".repeat(5000)).expect("a package");
        fs::create_dir_all(company.join("build")).expect("a build folder");
        fs::write(company.join("build/disk.toml"), main).expect("the settings");
        company.git(&["init", "--quiet", "--initial-branch=main"]);
        company.git(&["add", "build/disk.toml"]);
        company.git(&["-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "the settings"]);
        company.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        fs::write(company.join("build/disk.toml"), tree).expect("the settings");

        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started = "2026-12-18T09:00:00+00:00".parse().expect("a moment");
        let mailroom = Mailroom::start(&home.path().join("messages"), &history, started).expect("a start");
        let room = Arc::new(Room::of(mailroom));
        let (go, wait) = mpsc::channel();
        let looks = DiskLooks::of(DiskLooker {
            build: Build::at(company.join("build")),
            home: home.path().to_owned(),
            runner: Arc::new(Machine {
                go: Mutex::new(wait),
                docker,
            }),
            clock: Arc::new(SystemClock),
            room: Arc::clone(&room),
        });
        Page { home, room, looks, go }
    }

    fn ask(&self, again: bool) -> DiskStands {
        self.looks.serve(AskDisk { again }).expect("an answer")
    }

    /// The answer once a look that begins now is ready.
    fn looked(&self) -> DiskStands {
        let before = self.room.moves(Part::Disk);
        self.go.send(()).expect("a machine");
        assert!(self.ask(true).looking);
        let deadline = Instant::now() + Duration::from_secs(30);
        let ready = self
            .room
            .wait(deadline, |_| (self.room.moves(Part::Disk) > before).then_some(()));
        ready.expect("the look's end");
        self.ask(false)
    }
}

/// git in a folder.
trait InGit {
    fn git(&self, args: &[&str]);
}

impl InGit for Path {
    fn git(&self, args: &[&str]) {
        let who = ["-c", "user.name=Ada", "-c", "user.email=ada@acme.test"];
        let run = process::Command::new("git")
            .args(who)
            .args(args)
            .current_dir(self)
            .status();
        assert!(run.expect("git runs").success(), "{args:?}");
    }
}

/// Breaks: begin a look at every ask; clear the last look when the next begins.
#[test]
fn the_last_look_is_answered_until_the_next_is_ready() {
    let page = Page::open(CACHE, CACHE, 0);
    let first = page.ask(false);
    assert_eq!((first.looked_at, first.looking), (None, false));
    assert!(first.free > 0 && first.kinds.is_empty());

    let looked = page.looked();
    assert!(looked.looked_at.is_some() && !looked.looking && !looked.docker_off);
    let caches = &looked.kinds[1];
    assert_eq!((caches.kind, caches.things), (KindName::Caches, 1));
    assert!(caches.bytes >= 5000);

    // The next look waits for its go meanwhile.
    let meanwhile = page.ask(true);
    assert!(meanwhile.looking);
    assert_eq!(meanwhile.kinds, looked.kinds);
    page.go.send(()).expect("a machine");
}

/// Break: read the settings from the working tree.
#[test]
fn a_line_of_the_working_tree_alone_lets_nothing_go() {
    let page = Page::open(NOTHING, CACHE, 0);
    assert!(page.looked().kinds.iter().all(|kind| kind.goes.is_empty()));
}

/// Break: answer an empty look for settings that do not read.
#[test]
fn a_look_without_settings_says_why_it_failed() {
    let page = Page::open("caches = 1", CACHE, 0);
    let before = page.room.moves(Part::Disk);
    page.ask(true);
    let deadline = Instant::now() + Duration::from_secs(30);
    let ended = page
        .room
        .wait(deadline, |_| (page.room.moves(Part::Disk) > before).then_some(()));
    ended.expect("the look's end");
    let stands = page.ask(false);
    assert_eq!(stands.looked_at, None);
    assert!(stands.failed.expect("a reason").contains("disk.toml"));
}

/// Break: take a Docker that does not answer for one without containers.
#[test]
fn all_stays_while_docker_does_not_answer() {
    let page = Page::open(CACHE, CACHE, 1);
    let looked = page.looked();
    assert!(looked.docker_off);
    assert!(looked.kinds.iter().all(|kind| kind.goes.is_empty()));
    assert!(page.home.path().join("cache/package").exists());
}
