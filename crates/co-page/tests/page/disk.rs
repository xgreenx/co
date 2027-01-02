//! `disk.look`: what the page reads of the machine's disk, what a new look reads, and what a press deletes.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs::{
        self,
        File,
    },
    os::unix::fs::MetadataExt as _,
    path::PathBuf,
    slice,
    sync::{
        Arc,
        Mutex,
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
        SystemTime,
    },
};

use co_core::{
    Build,
    Clock,
    Command,
    CommandRunner,
    Done,
    MANAGER,
    Refusal,
    RunError,
    System,
    SystemClock,
    daemon::Serves as _,
};
use co_disk::{
    Answers,
    CameTo,
    Closes,
    EndsFolders as _,
    FreesItself as _,
    GIVEN_UP,
    IsClosed,
    KindName,
    Ran,
    Round,
    RunLog,
    Work,
};
use co_docker::{
    Because,
    GaveBack,
    Given,
    Hold as DockerHold,
    Holder,
    OwnersMachine,
    Power,
    Stands,
    Wish,
};
use co_fixtures::github::{
    FakeGitHub,
    Repo as _,
};
use co_messages::{
    answer::{
        Answer as _,
        Asking,
    },
    button::Mark,
    members::{
        Reach,
        Staff,
    },
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        room::{
            Part,
            Room,
        },
    },
    msg::press::routes::OwnersDisk as _,
};
use co_page::{
    disk::{
        DiskLooker,
        DiskLooks,
        DiskStands,
        asked::{
            AskedDisk,
            Frees,
        },
    },
    machine::ShownHolder,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        Directory,
        FOLDER,
        Hold,
    },
    store::Store,
};
use co_sys::LSOF;
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::day::{
    LIST,
    Listed,
};

/// The settings that let the cache go.
const CACHE: &str = r#"
repos = []
clones = []
[[caches]]
path = "cache"
"#;

/// The same, and without a press under any free space once nobody used it for a day.
const BY_ITSELF: &str = r#"
repos = []
clones = []
[[caches]]
path = "cache"
[by_itself]
below_gb = 1000000
kinds = ["caches"]
unused = "24h"
"#;

/// A clock that runs so far ahead of the machine's.
struct Ahead(SignedDuration);

impl Clock for Ahead {
    fn now(&self) -> Timestamp {
        SystemClock.now() + self.0
    }
}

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
            LSOF => {
                let go = self.go.lock().expect("one look at a time");
                go.recv_timeout(Duration::from_secs(30))
                    .expect("the test's go");
                (0, "p1\ncinit\nn/\n")
            }
            // What `fstrim` says instead of a number.
            "docker" if command.argv()[1] == "run" => (0, "T-0008 is no disk"),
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

/// A machine that stands so, and that a member and the owner hold.
struct Held(Power);

impl OwnersMachine for Held {
    fn stands(&self) -> Stands {
        let moment =
            |time: &str| format!("2100-01-01T{time}:00Z").parse().expect("a moment");
        let hold = |holder: Holder, because: Option<&str>| DockerHold {
            holder,
            because: because
                .map(|text| Because::try_from(text.to_owned()).expect("a reason")),
            since: moment("10:00"),
            until: moment("10:30"),
            reminded: false,
        };
        let member = |task: &str| Holder::Member {
            name: "dev-1".parse().expect("a name"),
            task: task.parse().expect("a task"),
        };
        Stands {
            power: self.0,
            on_since: Some(moment("10:00")),
            holds: vec![
                hold(member("T-0001"), Some("the tests")),
                hold(member("T-0008"), Some("as T-0008 asks")),
                hold(Holder::Owner, None),
            ],
            off_at: None,
            refused: None,
            kernel: None,
            given: Given {
                cores: 4,
                memory_gib: 8,
                mounts: Vec::new(),
                longest: SignedDuration::from_mins(30),
            },
        }
    }

    fn wish(&self, _: Wish) -> Result<(), Refusal> {
        Ok(())
    }
}

/// No member may remove a file named `closed`.
struct Closed;

impl Closes for Closed {
    fn closed(&self) -> Result<IsClosed, Refusal> {
        Ok(Box::new(|path| path.ends_with("closed")))
    }
}

/// A home whose cache holds one file, and the company's checkout beside it.
struct Page {
    home: TempDir,
    room: Arc<Room>,
    store: Arc<Store>,
    looks: DiskLooks,
    go: Sender<()>,
}

impl Page {
    /// A page over settings that origin's main holds as `main`, and the working tree as `tree`.
    fn open(main: &str, tree: &str, docker: i32) -> Page {
        Page::beside(main, tree, docker, Power::On)
    }

    /// The same beside a machine that stands so.
    fn beside(main: &str, tree: &str, docker: i32, power: Power) -> Page {
        Page::at(main, tree, (docker, power), SystemClock)
    }

    /// A page that frees its disk by itself, by settings that origin's main holds as `main`, `later` after its files came.
    fn itself(main: &str, later: SignedDuration) -> Page {
        Page::at(main, BY_ITSELF, (0, Power::On), Ahead(later))
    }

    fn at(
        main: &str,
        tree: &str,
        (docker, power): (i32, Power),
        clock: impl Clock + Send + Sync + 'static,
    ) -> Page {
        let home = tempfile::tempdir().expect("a folder");
        let company = home.path().join("company");
        fs::create_dir_all(home.path().join("cache")).expect("a cache");
        fs::write(home.path().join("cache/package"), "x".repeat(5000))
            .expect("a package");
        fs::create_dir_all(company.join("build")).expect("a build folder");
        fs::write(company.join("build/disk.toml"), main).expect("the settings");
        company.init("main");
        company.commit_paths(&["build/disk.toml"], "the settings");
        company.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        fs::write(company.join("build/disk.toml"), tree).expect("the settings");

        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started = "2026-12-18T09:00:00+00:00".parse().expect("a moment");
        let mailroom = Mailroom::start(&home.path().join("messages"), &history, started)
            .expect("a start");
        let room = Arc::new(Room::of(mailroom));
        fs::write(company.join("build/page.toml"), LIST).expect("a list");
        fs::create_dir_all(home.path().join("tasks")).expect("the store's folder");
        let store = Arc::new(Store::folder(home.path().join("tasks")));
        let (go, wait) = mpsc::channel();
        let looks = DiskLooks::of(DiskLooker {
            build: Build::at(company.join("build")),
            home: home.path().to_owned(),
            runner: Arc::new(Machine {
                go: Mutex::new(wait),
                docker,
            }),
            clock: Arc::new(clock),
            room: Arc::clone(&room),
            store: Arc::clone(store.reading()),
            log: home.path().join("runs"),
            screens: Arc::new(Listed(Build::at(company.join("build")))),
            docker: Some(Arc::new(Held(power))),
            closes: Arc::new(Closed),
        });
        Page {
            home,
            room,
            store,
            looks,
            go,
        }
    }

    fn ask(&self) -> DiskStands {
        self.looks.serve(()).expect("an answer")
    }

    /// The answer once a look that begins now is ready.
    fn looked(&self) -> DiskStands {
        self.looks.measure().expect("a look");
        assert!(self.ask().facts.looking);
        self.go.send(()).expect("a machine");
        self.settled()
    }

    /// The answer once neither a look nor a run goes on.
    fn settled(&self) -> DiskStands {
        let deadline = Instant::now() + Duration::from_secs(30);
        let settled =
            |stands: &DiskStands| !stands.facts.looking && stands.facts.freeing.is_none();
        let ready = self
            .room
            .wait(deadline, |_| Some(self.ask()).filter(settled));
        ready.expect("the end")
    }

    fn has_package(&self) -> bool {
        self.home.path().join("cache/package").exists()
    }

    /// The owner stops all work at `at`.
    fn stops(&self, at: &str) {
        let hold = Hold {
            at: at.parse().expect("a moment"),
            entry: "W-0001".to_owned(),
            words: "Stop all work.".to_owned(),
            except: Default::default(),
        };
        let line = Change::from(hold).line().expect("a line");
        let held = self
            .store
            .write(|write| write.add_lines(FOLDER, slice::from_ref(&line), "held"));
        held.expect("a hold");
    }

    /// Asserts that a press on `marks` is refused with `why`, and deletes nothing.
    fn refuses(&self, marks: &[Mark], why: &str) {
        let refused = self.looks.free(marks).expect_err("a refusal");
        assert!(refused.to_string().contains(why), "{refused}");
        assert!(self.has_package() && self.ask().facts.freeing.is_none());
    }
}

/// Two days.
const LATER: SignedDuration = SignedDuration::from_hours(48);

impl Page {
    /// What a run that begins now without a press came to.
    fn freed(&self) -> CameTo {
        let began = self.looks.begin().expect("a run").expect("one begins");
        assert_eq!(
            self.looks.came_to(began).expect("an answer"),
            CameTo::GoesOn
        );
        assert_eq!(self.looks.begin().expect("an answer"), None);
        // The look, what is taken, and the look after it each ask who uses what. Where nothing is taken, one answer is
        // left over, so that a later look of this page waits for none.
        for _ in 0..3 {
            self.go.send(()).expect("a machine");
        }
        self.settled();
        self.looks.came_to(began).expect("an answer")
    }
}

/// Break: go by a press alone.
#[test]
fn what_nobody_used_for_a_day_goes_without_a_press() {
    let page = Page::itself(BY_ITSELF, LATER);
    assert_eq!(
        page.looks.below().expect("the settings"),
        Some(1_000_000_000_000_000)
    );
    let CameTo::Went(ran) = page.freed() else {
        panic!("nothing went")
    };
    assert_eq!(
        (ran.went[0].kind, ran.went[0].things),
        (KindName::Caches, 1)
    );
    assert!(ran.ended.is_some() && !page.has_package());
}

/// Break: go by the time a file was written alone. An installed package keeps the one it had elsewhere.
#[test]
fn what_came_lately_stays_whatever_time_it_bears() {
    let page = Page::itself(BY_ITSELF, SignedDuration::from_hours(1));
    let year = Duration::from_secs(365 * 24 * 3600);
    for path in ["cache/package", "cache"] {
        let held = File::open(page.home.path().join(path)).expect("a path");
        held.set_modified(SystemTime::now() - year).expect("a time");
    }
    assert_eq!(page.freed(), CameTo::Nothing);
    assert!(page.has_package());
}

/// Break: tell of an earlier run without a press.
#[test]
fn a_run_that_found_nothing_is_not_told_as_the_one_before_it() {
    let page = Page::itself(BY_ITSELF, SignedDuration::from_hours(1));
    let earlier = r#"{"began":{"at":"2026-12-01T00:00:00+00:00","free":1,"by_itself":true}}
{"takes":{"kind":"caches","name":"cache","aside":"/gone","dev":1,"ino":1,"paths":[]}}
{"went":{"aside":"/gone","bytes":5000}}
{"ended":{"at":"2026-12-01T00:01:00+00:00","free":5001}}
"#;
    fs::write(page.home.path().join("runs"), earlier).expect("the log");
    let run = page.ask().facts.run.expect("the earlier run");
    assert!(run.lost.is_empty());
    assert_eq!((run.went.len(), page.freed()), (1, CameTo::Nothing));
}

/// Break: tell of the last run, whoever asked for it.
#[test]
fn a_press_after_a_run_without_one_is_not_told_as_that_run() {
    let page = Page::itself(BY_ITSELF, LATER);
    fs::write(page.home.path().join("cache/closed"), "").expect("a file");
    let began = page.looks.begin().expect("a run").expect("one begins");
    for _ in 0..2 {
        page.go.send(()).expect("a machine");
    }
    let marks = [page.settled().kinds[1].mark.clone()];
    page.looks.free(&marks).expect("a press");
    for _ in 0..2 {
        page.go.send(()).expect("a machine");
    }
    assert!(page.settled().facts.run.is_some() && !page.has_package());
    let came_to = page.looks.came_to(began).expect("an answer");
    assert_eq!(came_to, CameTo::Nothing);
}

/// Breaks: leave out the age, the closed paths, or what goes at a press alone.
#[test]
fn what_is_new_closed_or_the_owners_to_press_stays_without_a_press() {
    let new = Page::itself(BY_ITSELF, SignedDuration::from_hours(1));
    assert_eq!(new.freed(), CameTo::Nothing);
    assert!(new.has_package());
    let left = new.looks.by_press().expect("a look");
    assert_eq!((left[0].kind, left[0].things), (KindName::Caches, 1));

    let closed = Page::itself(BY_ITSELF, LATER);
    fs::write(closed.home.path().join("cache/closed"), "").expect("a file");
    assert_eq!(closed.freed(), CameTo::Nothing);
    assert!(closed.has_package());

    let by_press =
        BY_ITSELF.replace("path = \"cache\"", "path = \"cache\"\nby_press = true");
    let pressed = Page::itself(&by_press, LATER);
    assert_eq!(pressed.freed(), CameTo::Nothing);
    assert!(pressed.has_package());
    let shown = Page::itself(&by_press, LATER).looked();
    assert_eq!(shown.kinds[1].things, 1);
}

/// Breaks: go by the working tree's word alone; or by a stop's time, as after a press.
#[test]
fn the_owners_stop_and_settings_of_the_tree_alone_begin_no_run() {
    let page = Page::itself(BY_ITSELF, LATER);
    page.stops("2026-12-18T09:00:00+00:00");
    assert_eq!(page.looks.begin().expect("an answer"), None);

    let page = Page::itself(CACHE, LATER);
    let began = page.looks.begin().expect("a run").expect("one begins");
    page.go.send(()).expect("a machine");
    page.settled();
    assert_eq!(
        page.looks.came_to(began).expect("an answer"),
        CameTo::Nothing
    );
    assert!(page.has_package());
}

/// Breaks: begin a look at every ask; clear the last look when the next begins.
#[test]
fn the_last_look_is_answered_until_the_next_is_ready() {
    let page = Page::open(CACHE, CACHE, 0);
    let first = page.ask();
    assert_eq!((first.facts.looked_at, first.facts.looking), (None, false));
    assert!(first.facts.free > 0 && first.kinds.is_empty());

    let looked = page.looked();
    assert!(
        looked.facts.looked_at.is_some()
            && !looked.facts.looking
            && !looked.facts.docker_off
            && looked.facts.users_unknown.is_none()
    );
    let caches = &looked.kinds[1];
    assert_eq!((caches.kind, caches.things), (KindName::Caches, 1));
    assert!(caches.bytes >= 5000);

    // The next look waits for its go meanwhile.
    page.looks.measure().expect("a look");
    let meanwhile = page.ask();
    assert!(meanwhile.facts.looking);
    assert_eq!(meanwhile.kinds, looked.kinds);
    page.go.send(()).expect("a machine");
}

/// Breaks: begin a second look beside the first; or leave the other open pages with the old one.
#[test]
fn a_press_measures_once_and_tells_each_page() {
    let page = Page::open(CACHE, CACHE, 0);
    let moves = page.room.moves(Part::Disk);
    page.looks.measure().expect("a look");
    let begun = page.room.moves(Part::Disk);
    assert!(begun > moves && page.ask().facts.looking);
    page.looks.measure().expect("the same look");
    assert_eq!(page.room.moves(Part::Disk), begun);

    page.go.send(()).expect("a machine");
    assert!(page.settled().facts.looked_at.is_some());
}

/// Break: leave a hold's reason or its task unscreened, and the page names what it never shows.
#[test]
fn the_machine_stands_beside_the_disk_with_who_holds_it() {
    let page = Page::open(CACHE, CACHE, 0);
    let docker = page.ask().facts.docker.expect("a machine");
    let size = (docker.cores, docker.memory_gib, docker.minutes);
    assert_eq!((docker.power, size), (Power::On, (4, 8, 30)));
    let because: Vec<Option<&str>> = docker
        .holds
        .iter()
        .map(|hold| hold.because.as_deref())
        .collect();
    assert_eq!(
        because,
        [
            Some("the tests"),
            Some("a name the page does not show"),
            None
        ]
    );
    let holder = |task: Option<&str>| {
        Some(ShownHolder {
            name: Some("dev-1".parse().expect("a name")),
            task: task.map(|task| task.parse().expect("a task")),
        })
    };
    let by: Vec<Option<ShownHolder>> =
        docker.holds.into_iter().map(|hold| hold.by).collect();
    assert_eq!(by, [holder(Some("T-0001")), holder(None), None]);
}

/// Break: read the settings from the working tree.
#[test]
fn a_line_of_the_working_tree_alone_lets_nothing_go() {
    let page = Page::open(NOTHING, CACHE, 0);
    assert!(page.looked().kinds.iter().all(|kind| kind.goes.is_empty()));
}

/// Break: tell of a run before the look that says what a press could free after it.
#[test]
fn a_run_goes_on_until_the_look_after_it_ended() {
    let page = Page::itself(BY_ITSELF, SignedDuration::from_hours(1));
    let began = page.looks.begin().expect("a run").expect("one begins");
    page.go.send(()).expect("a machine");
    let deadline = Instant::now() + Duration::from_secs(30);
    let looks = page.room.wait(deadline, |_| {
        Some(page.ask()).filter(|stands| stands.facts.freeing.is_none())
    });
    assert!(looks.expect("the run's end").facts.looking);
    let came_to = || page.looks.came_to(began).expect("an answer");
    assert_eq!(came_to(), CameTo::GoesOn);
    page.go.send(()).expect("a machine");
    page.settled();
    assert_eq!(came_to(), CameTo::Nothing);
}

/// Break: tell what a press could free by an earlier look, where the last one failed.
#[test]
fn a_look_that_failed_tells_nothing_of_what_a_press_frees() {
    let page = Page::itself(BY_ITSELF, LATER);
    page.looked();
    assert_eq!(page.looks.by_press().expect("a look").len(), 1);
    let company = page.home.path().join("company");
    fs::write(company.join("build/disk.toml"), "caches = 1").expect("the settings");
    company.commit_paths(&["build/disk.toml"], "settings that do not read");
    company.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    page.looks.measure().expect("a look");
    assert!(page.settled().facts.failed.is_some());
    assert_eq!(page.looks.by_press(), None);
}

/// Break: answer an empty look for settings that do not read.
#[test]
fn a_look_without_settings_says_why_it_failed() {
    let page = Page::open("caches = 1", CACHE, 0);
    page.looks.measure().expect("a look");
    let stands = page.settled();
    assert_eq!(stands.facts.looked_at, None);
    assert!(stands.facts.failed.expect("a reason").contains("disk.toml"));
}

/// Break: let what stays go without a word on why.
#[test]
fn all_stays_while_docker_does_not_answer() {
    let page = Page::open(CACHE, CACHE, 1);
    let looked = page.looked();
    assert!(looked.facts.docker_off);
    let why = looked.facts.users_unknown.expect("a reason");
    assert!(why.contains("docker"), "{why}");
    assert!(looked.kinds.iter().all(|kind| kind.goes.is_empty()));
    assert!(page.has_package());
}

/// Breaks: judge by the settings while the machine starts; or call the look one that Docker answered.
#[test]
fn a_look_goes_by_the_machine_s_settings_only_while_it_is_off() {
    for (power, off) in [(Power::Off, true), (Power::Starting, false)] {
        let page = Page::beside(CACHE, CACHE, 1, power);
        let own = page.home.path().join(".colima/default");
        fs::create_dir_all(&own).expect("the machine's folder");
        fs::write(own.join("colima.yaml"), "mounts:\n  - location: ~/shared\n")
            .expect("its file");
        let looked = page.looked();
        assert_eq!(
            (looked.facts.by_settings, looked.facts.docker_off),
            (off, !off),
            "{power:?}"
        );
        assert_eq!(looked.kinds[1].things, usize::from(off), "{power:?}");
    }
}

/// Breaks: begin a second run at a second press; or show the page the old look once the run ended.
#[test]
fn a_press_deletes_what_was_read_once_and_a_new_look_follows() {
    let page = Page::open(CACHE, CACHE, 0);
    let read = page.looked();
    let marks = [read.kinds[1].mark.clone()];
    let moves = page.room.moves(Part::Disk);
    let began = page.looks.free(&marks).expect("a run");
    assert!(page.room.moves(Part::Disk) > moves);
    page.looks.measure().expect("no look beside the run");
    assert_eq!(page.ask().facts.freeing, Some(began));
    assert_eq!(page.looks.free(&marks).expect("the same run"), began);

    // One go for the thing it deletes, one for the look.
    page.go.send(()).expect("a machine");
    page.go.send(()).expect("a machine");
    let after = page.settled();
    assert!(!page.has_package());
    assert_eq!(after.facts.run_failed, None);
    // The new look finds nothing left.
    assert_eq!(after.kinds[1].things, 0);
    let run = after.facts.run.expect("a run");
    assert!(run.ended.is_some());
    assert_eq!(
        (run.went[0].kind, run.went[0].things),
        (KindName::Caches, 1)
    );
}

/// Breaks: go by a mark of other names than the last look's; or have the mark cover a size.
#[test]
fn a_press_on_other_things_deletes_nothing() {
    let page = Page::open(CACHE, CACHE, 0);
    let marks = [page.looked().kinds[1].mark.clone()];
    fs::write(page.home.path().join("cache/another"), "x".repeat(9000))
        .expect("a package");
    assert_eq!(page.looked().kinds[1].mark, marks[0]);
    let other = Mark::of(&(KindName::Caches, ["another cache"])).expect("a mark");
    page.refuses(&[other], "the list has changed");
    page.refuses(&[], "nothing is chosen");
}

/// Breaks: count a stop from before the press, or none that comes after it.
#[test]
fn a_press_is_the_later_word_than_a_stop_before_it_and_a_stop_after_it_ends_the_run() {
    let two = format!("{CACHE}\n[[caches]]\npath = \"smaller\"\n");
    let page = Page::open(&two, &two, 0);
    fs::create_dir(page.home.path().join("smaller")).expect("a cache");
    let smaller = page.home.path().join("smaller/package");
    fs::write(&smaller, "a package").expect("a package");
    page.stops("2026-12-18T09:00:00+00:00");
    let marks = [page.looked().kinds[1].mark.clone()];
    page.looks.free(&marks).expect("a run");

    // The larger one waits for its go meanwhile, where the run came to it already.
    page.stops("2100-01-01T00:00:00+00:00");
    page.go.send(()).expect("a machine");
    page.go.send(()).expect("a machine");
    let after = page.settled();
    assert!(after.facts.run.expect("a run").ended.is_some());
    assert!(smaller.exists());
    let refused = page
        .looks
        .free(&[after.kinds[1].mark.clone()])
        .expect_err("a refusal");
    assert!(refused.to_string().contains("stopped"), "{refused}");
}

/// Breaks: send a folder's name as it stands, or Docker's words.
#[test]
fn a_text_with_what_the_page_never_shows_has_a_stand_in_there() {
    let settings = CACHE.replace("\"cache\"", "\"T-0008\"");
    let page = Page::open(&settings, &settings, 0);
    fs::rename(
        page.home.path().join("cache"),
        page.home.path().join("T-0008"),
    )
    .expect("another name");
    let looked = page.looked();
    assert_eq!(
        looked.kinds[1].goes[0].name,
        "a name the page does not show"
    );

    page.looks
        .free(&[looked.kinds[1].mark.clone()])
        .expect("a run");
    page.go.send(()).expect("a machine");
    page.go.send(()).expect("a machine");
    let run = page.settled().facts.run.expect("a run");
    let stand_in = "a name the page does not show".to_owned();
    assert_eq!(run.docker, Some(GaveBack::Nothing(stand_in)));
}

/// Break: end nothing that a dead run left where a look finds nothing else to go.
#[test]
fn a_run_without_a_press_ends_what_a_dead_one_moved_aside() {
    let page = Page::itself(BY_ITSELF, LATER);
    let aside = page.home.path().join("cache/.co-disk-goes");
    fs::create_dir(&aside).expect("a folder");
    fs::rename(page.home.path().join("cache/package"), aside.join("0")).expect("a move");
    let held = fs::symlink_metadata(&aside).expect("the folder");
    let line = format!(
        r#"{{"takes":{{"kind":"caches","name":"cache","aside":"{}","dev":{},"ino":{},"paths":[]}}}}"#,
        aside.display(),
        held.dev(),
        held.ino()
    );
    fs::write(page.home.path().join("runs"), line).expect("the log");
    page.freed();
    assert!(!aside.exists(), "what was moved aside stays on the disk");
}

/// Break: answer a press with the run that no press began.
#[test]
fn a_press_beside_a_run_without_one_deletes_or_is_refused() {
    let page = Page::itself(BY_ITSELF, LATER);
    fs::write(page.home.path().join("cache/closed"), "").expect("a file");
    let marks = [page.looked().kinds[1].mark.clone()];
    page.looks.begin().expect("a run").expect("one begins");
    let pressed = page.looks.free(&marks);
    for _ in 0..5 {
        page.go.send(()).expect("a machine");
    }
    page.settled();
    assert!(
        pressed.is_err() || !page.has_package(),
        "the press came to nothing: {pressed:?}"
    );
}

/// Break: keep no reason of a run without a press that failed.
#[test]
fn a_run_without_a_press_that_fails_says_why() {
    let under_a_file =
        format!("keep = [\"company/build/page.toml/within\"]\n{BY_ITSELF}");
    let page = Page::itself(&under_a_file, LATER);
    let CameTo::Failed(why) = page.freed() else {
        panic!("it says nothing")
    };
    assert!(why.contains("page.toml/within"), "{why}");
    assert!(page.has_package());
}

/// Break: begin a run while a look goes on.
#[test]
fn no_run_without_a_press_begins_beside_a_look() {
    let page = Page::itself(BY_ITSELF, LATER);
    page.looks.measure().expect("a look");
    assert_eq!(page.looks.begin().expect("an answer"), None);
    page.go.send(()).expect("a machine");
    assert!(page.settled().facts.freeing.is_none() && page.has_package());
}

/// Break: skip the run when nothing can go, or discard its report when nothing went.
#[test]
fn missing_keep_paths_are_reported_even_when_nothing_goes() {
    let settings = format!("keep = [\"old\", \"renamed\", \"company\"]\n{BY_ITSELF}");
    let page = Page::itself(&settings, SignedDuration::from_hours(1));
    let CameTo::Went(ran) = page.freed() else {
        panic!("no report of the missing folders");
    };
    assert!(ran.went.is_empty() && page.has_package());
    assert!(ran.docker.is_none());
    assert_eq!(ran.lost, ["old", "renamed"].map(PathBuf::from));
}

/// Break: stop the clean-up at a missing keep path.
#[test]
fn a_missing_keep_path_does_not_stop_the_run() {
    let settings = format!("keep = [\"old\"]\n{BY_ITSELF}");
    let page = Page::itself(&settings, LATER);
    let CameTo::Went(ran) = page.freed() else {
        panic!("no clean-up report");
    };
    assert_eq!(ran.lost, [PathBuf::from("old")]);
    assert!(!page.has_package());
}

/// A staff whose manager is `local_manager`.
struct Managed;

impl Staff for Managed {
    fn reach(&self) -> Result<Reach, Refusal> {
        let managers = BTreeSet::from(["local_manager".to_owned()]);
        Ok(Reach {
            directory: Arc::new(Directory {
                roles: BTreeMap::from([(MANAGER.to_owned(), managers)]),
                ..Directory::default()
            }),
        })
    }
}

impl Page {
    /// What `session` hears that asks for `frees`, on a machine that answers who uses what `asked` times.
    fn frees(&self, session: &str, frees: Frees, asked: usize) -> Result<Ran, String> {
        for _ in 0..asked {
            self.go.send(()).expect("a machine");
        }
        let disk = AskedDisk {
            looks: self.looks.clone(),
            staff: Arc::new(Managed),
        };
        let asking = Asking {
            name: "ada".parse().expect("a name"),
            member: session.parse().expect("a session"),
            session: session.parse().expect("a session"),
        };
        disk.answer(&asking, frees)
            .map_err(|refused| refused.to_string())
    }

    fn runs(&self) -> Vec<Ran> {
        let log = RunLog::at(self.home.path().join("runs"));
        log.runs().expect("the log")
    }
}

/// Two caches, `cache` and `smaller`.
fn two_caches() -> Page {
    let two = format!("{CACHE}\n[[caches]]\npath = \"smaller\"\n");
    let page = Page::open(&two, &two, 0);
    fs::create_dir(page.home.path().join("smaller")).expect("a cache");
    fs::write(page.home.path().join("smaller/package"), "a package").expect("a package");
    page
}

/// Breaks: free all for one name; or write down no member.
#[test]
fn the_manager_frees_one_entry_by_its_name_and_then_all() {
    let page = two_caches();
    let smaller = page.home.path().join("smaller/package");
    // The look before the run, the thing it takes, and the look after it.
    let ran = page
        .frees("local_manager", Frees::One("smaller".to_owned()), 3)
        .expect("a run");
    assert_eq!((ran.went[0].things, ran.went[0].bytes > 0), (1, true));
    assert!(ran.ended.is_some() && !smaller.exists() && page.has_package());

    // It waits for the look after the first run, and takes one of its own where that one ended already.
    let ran = page.frees("local_manager", Frees::All, 3).expect("a run");
    assert_eq!(ran.went[0].things, 1);
    assert!(!page.has_package());
    let by = page.runs().into_iter().map(|run| run.asked_by);
    let ada = Some("ada".parse().expect("a name"));
    assert_eq!(by.collect::<Vec<_>>(), [ada.clone(), ada]);
}

/// Breaks: take the word of any member, a name the list does not hold, or a name that stays there.
#[test]
fn what_is_not_the_managers_to_free_is_refused_and_begins_no_run() {
    let page = Page::open(CACHE, CACHE, 0);
    let refused = page.frees("local_developer", Frees::All, 0);
    assert_eq!(refused, Err("only the manager frees the disk".to_owned()));
    let other = page
        .frees("local_manager", Frees::One("company".to_owned()), 1)
        .expect_err("a refusal");
    assert!(other.contains("lists no `company`"), "{other}");

    let unknown = Page::open(CACHE, CACHE, 1);
    let why = unknown
        .frees("local_manager", Frees::All, 1)
        .expect_err("a refusal");
    assert!(why.contains("everything stays"), "{why}");

    let kept = format!("keep = [\"cache\"]\n{CACHE}");
    let keeps = Page::open(&kept, &kept, 0);
    let stays = keeps
        .frees("local_manager", Frees::One("cache".to_owned()), 1)
        .expect_err("a refusal");
    assert!(stays.starts_with("cache stays: "), "{stays}");
    for page in [page, unknown, keeps] {
        assert!(page.has_package() && page.runs().is_empty());
    }
}

/// Break: answer a press with the manager's run, which may leave what the press chose.
#[test]
fn a_press_beside_the_managers_run_is_refused() {
    let page = Page::open(CACHE, CACHE, 0);
    let marks = [page.looked().kinds[1].mark.clone()];
    thread::scope(|scope| {
        let run = scope.spawn(|| page.frees("local_manager", Frees::All, 1));
        let deadline = Instant::now() + Duration::from_secs(30);
        let began = page
            .room
            .wait(deadline, |_| page.ask().facts.freeing.map(drop));
        began.expect("a run");
        let refused = page.looks.free(&marks).expect_err("a refusal");
        assert!(refused.to_string().contains("the manager"), "{refused}");
        // What it takes, and the look after it.
        page.go.send(()).expect("a machine");
        page.go.send(()).expect("a machine");
        run.join().expect("no panic").expect("a run");
    });
    assert!(!page.has_package());
}

/// Break: go by a stop's time, as after a press.
#[test]
fn the_managers_command_frees_nothing_under_the_owners_stop() {
    let page = Page::open(CACHE, CACHE, 0);
    page.stops("2026-12-18T09:00:00+00:00");
    let why = page
        .frees("local_manager", Frees::All, 0)
        .expect_err("a refusal");
    assert!(why.contains("stopped all work"), "{why}");
    assert!(page.has_package() && page.runs().is_empty());
}

/// The settings by which the folders of `work/ada` go once their work is done.
const FINISHED: &str = r#"
repos = []
clones = ["work/ada"]
[finished]
only_names = false
rests = "1h"
trial = "24h"
rebuilt = []
"#;

/// Breaks: delete under the owner's stop, or where the settings ask for nothing; keep nothing of a round, so that no
/// command can print it; or end no folder where the answers of earlier rounds do not read.
#[test]
fn a_round_over_the_members_folders_is_kept() {
    let round = |page: &Page| {
        let folder = page.home.path().join("work/ada/old");
        fs::create_dir_all(&folder).expect("a folder");
        fs::write(folder.join(GIVEN_UP), "").expect("the owner's word");
        let ended =
            page.looks
                .round(&Work::default(), &BTreeMap::new(), &FakeGitHub::default());
        (ended.expect("an answer"), folder.exists())
    };
    assert_eq!(round(&Page::itself(BY_ITSELF, LATER)), (None, true));
    let stopped = Page::itself(FINISHED, LATER);
    stopped.stops("2026-12-18T09:00:00+00:00");
    assert_eq!(round(&stopped), (None, true));

    let page = Page::itself(FINISHED, LATER);
    page.go.send(()).expect("a machine");
    let answers = page.home.path().join(Answers::FILE);
    fs::write(&answers, "[").expect("a file that was cut off");
    let (ended, is_there) = round(&page);
    let ended = ended.expect("a round");
    let kept = fs::read(&answers).expect("the answers");
    serde_json::from_slice::<Answers>(&kept).expect("whole ones");
    assert!(!is_there, "{ended:?}");
    assert_eq!(ended.ends[0].name, "work/ada/old");
    let kept = fs::read(page.home.path().join(Round::FILE)).expect("its file");
    let kept: Round = serde_json::from_slice(&kept).expect("a round");
    assert_eq!(kept, ended);
}
