//! The checks duty: when each check runs, what is told of it, and which rows `checks.toml` may hold.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::symlink,
    path::Path,
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicBool,
            Ordering,
        },
    },
    thread,
    time::Duration,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    Env,
    Home,
    MANAGER,
    Pid,
    RunError,
    System,
};
use co_docker::{
    Docker as Dockers,
    TRIMMER,
    UNHURRIED,
};
use co_fixtures::{
    Program as _,
    github::FakeGitHub,
};
use co_messages::messages::record::Wake;
use co_store::store::ReadStore;
use co_watch::{
    checks::{
        Check,
        Checks,
        ChecksTold,
        OwnChecks,
        OwnCosts,
        TestsOf,
    },
    dockerkeep::DockerNews,
    duty::{
        Duty,
        RETRY,
        Tell,
    },
    tried::{
        Failing,
        Tried,
    },
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::duties::store_id;

/// Two checks: one told once a day, one looked at every ten minutes.
const ROWS: &str = r#"
[[check]]
name = "disk"
run = "disk"
every = "1d"
to = "manager"

[[check]]
name = "queue"
run = "queue"
every = "10m"
to = "team-lead"
"#;
const NOON: &str = "2026-12-08T12:00:00Z";

/// A main checkout with a `checks.toml` and its programs.
pub(crate) struct Checkout(TempDir);

impl Checkout {
    pub(crate) fn new() -> Checkout {
        let root = tempfile::tempdir().expect("a checkout");
        fs::create_dir_all(root.path().join("build/checks")).expect("its folders");
        Checkout(root)
    }

    pub(crate) fn program(&self, name: &str, text: &str) {
        let path = self.root().join("build/checks").join(name);
        path.script(&format!("#!/bin/sh\n{text}\n"))
            .expect("a program");
    }

    fn build(&self) -> Build {
        Build::at(self.0.path().join("build"))
    }

    fn load(&self, rows: &str) -> Result<Vec<Check>, String> {
        fs::write(self.build().path().join("checks.toml"), rows).expect("the rows");
        Check::all(&self.build()).map_err(|e| e.to_string())
    }

    pub(crate) fn duty(&self) -> Checks<System> {
        Checks::new(
            self.load(ROWS).expect("the checks"),
            self.0.path().to_owned(),
            System::default(),
            Env::current(),
            own(),
        )
    }

    fn root(&self) -> &Path {
        self.0.path()
    }
}

/// A company whose tests leave no container, and the cost of this test program.
fn own() -> OwnChecks {
    own_at(Path::new("/nowhere"))
}

/// The same with its home at `home`.
fn own_at(home: &Path) -> OwnChecks {
    OwnChecks {
        tests: TestsOf {
            home: Home::at(home),
            store: Arc::new(ReadStore::folder("/nowhere")),
            labels: Box::new(|| Ok(None)),
        },
        costs: Box::new(OwnCosts::of(&Home::at("/nowhere"), &store_id('0'))),
        github: Arc::new(FakeGitHub::default()),
    }
}

fn at(time: &str) -> Timestamp {
    time.parse().expect("a time")
}

/// Break: run each check at every pass, forget the times with the daemon, or wait for the longest pace.
#[test]
fn each_check_runs_at_its_pace_across_a_restart_and_what_it_prints_is_told() {
    let checkout = Checkout::new();
    checkout.program("disk", "echo ran >> disk.log; echo 'The disk is full.'");
    checkout.program("queue", "echo ran >> queue.log");
    let mut told = ChecksTold::default();
    let mut duty = checkout.duty();

    let first = duty.pass(&mut told, at(NOON)).expect("a pass");
    assert_eq!(
        first,
        [Tell::notice(MANAGER, "The disk is full.", Wake::Now)]
    );
    assert_eq!(duty.every(at(NOON)), Duration::from_secs(600));

    let mut restarted = checkout.duty();
    let later = at("2026-12-08T12:04:00Z");
    assert!(restarted.pass(&mut told, later).expect("a pass").is_empty());
    assert_eq!(restarted.every(later), Duration::from_secs(360));
    restarted
        .pass(&mut told, at("2026-12-08T12:10:00Z"))
        .expect("a pass");
    let runs = |log: &str| {
        fs::read_to_string(checkout.root().join(log))
            .expect("a log")
            .lines()
            .count()
    };
    assert_eq!((runs("disk.log"), runs("queue.log")), (1, 2));

    assert_eq!(
        restarted
            .pass(&mut told, at("2026-12-09T12:00:00Z"))
            .expect("a pass"),
        first
    );
}

/// Breaks: run it while Docker is off, and its day is lost; or let a pass without Docker hold up the next check.
#[test]
fn a_check_that_needs_docker_waits_until_it_answers() {
    let checkout = Checkout::new();
    checkout.program("disk", "echo cleaned");
    checkout.program("queue", "echo 'Four wait.'");
    let rows = ROWS.replacen("every = \"1d\"", "every = \"1d\"\nneeds = \"docker\"", 1);
    let checks = |rows: &str| {
        let checks = checkout.load(rows).expect("the checks");
        Checks::new(
            checks,
            checkout.root().to_owned(),
            System::default(),
            Env::current(),
            own(),
        )
    };
    let (docker, heard) = DockerNews::of();
    let mut duty = checks(&rows).hearing(Some(heard));
    let mut told = ChecksTold::default();
    let cleaned = Tell::notice(MANAGER, "cleaned", Wake::Now);
    let queue = Tell::notice("team-lead", "Four wait.", Wake::Now);

    assert_eq!(duty.pass(&mut told, at(NOON)).expect("a pass"), [queue]);
    assert_eq!(duty.every(at(NOON)), Duration::from_secs(600));

    let mut news = duty.news().expect("a bell").expect("news of Docker");
    docker.answered();
    news.wait().expect("its ring");
    let later = at("2026-12-08T12:05:00Z");
    assert_eq!(
        duty.pass(&mut told, later).expect("a pass"),
        slice::from_ref(&cleaned)
    );
    assert!(
        duty.pass(&mut told, later).expect("a pass").is_empty(),
        "a day apart"
    );

    docker.off();
    let next_day = at("2026-12-09T12:05:00Z");
    assert!(
        !duty
            .pass(&mut told, next_day)
            .expect("a pass")
            .contains(&cleaned)
    );

    // No keeper of the machine, so nobody would tell of it.
    let mut alone = checks(&rows);
    assert!(
        alone
            .pass(&mut told, next_day)
            .expect("a pass")
            .contains(&cleaned)
    );
}

/// Notes how long each program may run.
#[derive(Clone, Default)]
struct Noted(Arc<Mutex<Vec<Duration>>>);

impl CommandRunner for Noted {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let mut noted = self.0.lock().expect("the notes");
        noted.push(command.deadline());
        System::default().run(command)
    }
}

/// Breaks: stop each program after the same time; or start a long one in a pass that has something to send or to store,
/// and both wait until it ended.
#[test]
fn a_long_program_has_its_time_and_starts_once_the_others_are_told() {
    let checkout = Checkout::new();
    checkout.program("disk", "true");
    checkout.program("queue", "echo 'Four wait.'");
    let rows = ROWS.replacen("every = \"1d\"", "every = \"1d\"\nwithin = \"15m\"", 1);
    let noted = Noted::default();
    let mut duty = Checks::new(
        checkout.load(&rows).expect("the checks"),
        checkout.root().to_owned(),
        noted.clone(),
        Env::current(),
        own(),
    );
    let mut told = ChecksTold::default();
    let times = || noted.0.lock().expect("the notes").clone();
    let (short, long) = (Duration::from_secs(120), Duration::from_secs(900));

    let first = duty.pass(&mut told, at(NOON)).expect("a pass");
    assert_eq!(first, [Tell::notice("team-lead", "Four wait.", Wake::Now)]);
    assert_eq!(times(), [short]);
    assert!(duty.every(at(NOON)) <= Duration::from_secs(1));

    assert!(duty.pass(&mut told, at(NOON)).expect("a pass").is_empty());
    assert_eq!(times(), [short, long]);
}

/// Breaks: try a long program again after five minutes, and it starts anew as soon as it was stopped; or tell its
/// failure only once it failed again, a whole pace later.
#[test]
fn a_long_program_that_fails_waits_for_its_next_turn() {
    let checkout = Checkout::new();
    checkout.program("walk", "echo ran >> walk.log; exit 3");
    let row = "[[check]]\nname = \"walk\"\nrun = \"walk\"\nevery = \"6h\"\nwithin = \"15m\"\nto = \"manager\"\n";
    let mut duty = Checks::new(
        checkout.load(row).expect("the check"),
        checkout.root().to_owned(),
        System::default(),
        Env::current(),
        own(),
    );
    let mut told = ChecksTold::default();
    let mut runs = |time: &str| {
        duty.pass(&mut told, at(time)).expect("a pass");
        let failed = duty.tried().iter().any(|tried| tried.failed.is_some());
        let log = fs::read_to_string(checkout.root().join("walk.log")).expect("a log");
        (log.lines().count(), failed)
    };

    assert_eq!(runs(NOON), (1, true));
    assert_eq!(runs("2026-12-08T12:20:00Z"), (1, false), "not tried");
    assert_eq!(runs("2026-12-08T18:00:00Z"), (2, true));

    let heard = Failing::default().after(MANAGER, duty.tried(), at(NOON));
    assert!(heard.is_some(), "its first failure is told");
}

/// Breaks: leave a check's program running as the daemon ends, beside the run that the next daemon starts; keep its note; or take
/// its end for a failure or for a run.
#[test]
fn a_program_that_a_daemon_leaves_is_ended_with_its_group() {
    let checkout = Checkout::new();
    checkout.program("walk", "sleep 600 & echo $! > child; echo $$ > own; wait");
    let row = "[[check]]\nname = \"walk\"\nrun = \"walk\"\nevery = \"6h\"\nwithin = \"15m\"\nto = \"manager\"\n";
    let state = tempfile::tempdir().expect("a state folder");
    let running = OwnChecks::programs(state.path());
    let mut duty = Checks::new(
        checkout.load(row).expect("the check"),
        checkout.root().to_owned(),
        running,
        Env::current(),
        own(),
    );
    let pass = thread::spawn(move || {
        let mut told = ChecksTold::default();
        let tells = duty.pass(&mut told, at(NOON)).expect("a pass");
        (tells, told, duty.tried().len())
    });
    let own = checkout.root().join("own");
    let notes = state.path().join("check-programs");
    // The program runs before it is noted, and only a noted one is ended.
    while !fs::read_to_string(&own).is_ok_and(|pid| notes.join(pid.trim()).is_file()) {
        #[expect(
            clippy::disallowed_methods,
            reason = "nothing announces a file or another's child"
        )]
        thread::sleep(Duration::from_millis(20));
    }
    OwnChecks::programs(state.path()).end().expect("its end");
    assert_eq!(
        pass.join().expect("the pass"),
        (Vec::new(), ChecksTold::default(), 0),
        "it stays due, and no failure is told"
    );
    for file in ["own", "child"] {
        let pid = fs::read_to_string(checkout.root().join(file)).expect("a pid");
        let pid = Pid(pid.trim().parse().expect("a number"));
        while pid.read().is_some() {
            #[expect(
                clippy::disallowed_methods,
                reason = "nothing announces a file or another's child"
            )]
            thread::sleep(Duration::from_millis(20));
        }
    }
    let notes = fs::read_dir(notes).expect("the notes");
    assert_eq!(notes.count(), 0);
}

/// Docker's machine, which goes off while the first program runs.
#[derive(Clone)]
struct GoesOff {
    docker: Arc<DockerNews>,
    gone: Arc<AtomicBool>,
}

impl CommandRunner for GoesOff {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let done = System::default().run(command);
        if !self.gone.swap(true, Ordering::Relaxed) {
            self.docker.off();
        }
        done
    }
}

/// Break: record the run whatever became of Docker, and the check's day is lost.
#[test]
fn a_check_that_docker_left_while_it_ran_stays_due() {
    let (log, long) = ("echo ran >> disk.log", "within = \"15m\"\n");
    docker_leaves(log, "");
    docker_leaves(&format!("{log}; exit 3"), long);
}

/// Docker goes off during the first run of `program`, whose row also holds `more`.
fn docker_leaves(program: &str, more: &str) {
    let checkout = Checkout::new();
    checkout.program("disk", program);
    let row = "[[check]]\nname = \"disk\"\nrun = \"disk\"\nevery = \"1d\"\nneeds = \"docker\"\nto = \"manager\"\n";
    let (docker, heard) = DockerNews::of();
    docker.answered();
    let mac = GoesOff {
        docker: Arc::new(docker),
        gone: Arc::default(),
    };
    let checks = checkout.load(&format!("{row}{more}")).expect("the check");
    let mut duty = Checks::new(
        checks,
        checkout.root().to_owned(),
        mac.clone(),
        Env::current(),
        own(),
    )
    .hearing(Some(heard));
    let mut told = ChecksTold::default();
    let mut runs_after = |now| {
        duty.pass(&mut told, at(now)).expect("a pass");
        let log = fs::read_to_string(checkout.root().join("disk.log")).expect("a log");
        log.lines().count()
    };

    assert_eq!(runs_after(NOON), 1);
    assert_eq!(runs_after("2026-12-08T12:10:00Z"), 1, "Docker is off");
    mac.docker.answered();
    assert_eq!(runs_after("2026-12-08T12:20:00Z"), 2, "at the next hold");
    assert_eq!(runs_after("2026-12-08T12:30:00Z"), 2, "its day has run");
}

/// Break: record a failed run, and the check is quiet for a day; or let it end the pass, and the next check waits.
#[test]
fn a_failed_check_is_known_as_failed_stays_due_and_holds_up_no_other() {
    let checkout = Checkout::new();
    checkout.program("disk", "echo half; exit 3");
    checkout.program("queue", "echo 'Four wait.'");
    let mut told = ChecksTold::default();
    let mut duty = checkout.duty();

    let told_first = duty.pass(&mut told, at(NOON)).expect("a pass");
    assert_eq!(
        told_first,
        [Tell::notice("team-lead", "Four wait.", Wake::Now)]
    );
    assert_eq!(duty.every(at(NOON)), RETRY);
    let failed = |tried: &[Tried]| -> Vec<(String, String, bool)> {
        let one = |one: &Tried| (one.what.clone(), one.to.clone(), one.failed.is_some());
        tried.iter().map(one).collect()
    };
    let disk = |failed| ("the check `disk`".to_owned(), MANAGER.to_owned(), failed);
    let queue = (
        "the check `queue`".to_owned(),
        "team-lead".to_owned(),
        false,
    );
    assert_eq!(failed(duty.tried()), [disk(true), queue]);
    let keys: Vec<String> = duty.tried().iter().map(|one| one.key.to_string()).collect();
    assert_eq!(keys, ["check disk", "check queue"]);

    checkout.program("disk", "echo whole");
    let told_next = duty
        .pass(&mut told, at("2026-12-08T12:05:00Z"))
        .expect("a pass");
    assert_eq!(told_next, [Tell::notice(MANAGER, "whole", Wake::Now)]);
    assert_eq!(failed(duty.tried()), [disk(false)], "the other wasn't due");
}

/// Break: hand the daemon's environment on, follow a link, or send all that is printed.
#[test]
fn a_check_gets_a_small_environment_and_is_a_file_of_the_folder_and_its_text_is_cut() {
    let checkout = Checkout::new();
    checkout.program(
        "disk",
        "/usr/bin/env | /usr/bin/cut -d= -f1 | /usr/bin/sort | /usr/bin/tr '\\n' ' '",
    );
    checkout.program(
        "queue",
        "/usr/bin/head -c 5000 /dev/zero | /usr/bin/tr '\\0' x",
    );
    let given = ["HOME", "PATH", "LANG", "GH_TOKEN", "HTTPS_PROXY"]
        .map(|name| (name.into(), "/x".into()));
    let mut duty = Checks::new(
        checkout.load(ROWS).expect("the checks"),
        checkout.root().to_owned(),
        System::default(),
        Env(BTreeMap::from(given)),
        own(),
    );
    let tells = duty
        .pass(&mut ChecksTold::default(), at(NOON))
        .expect("a pass");
    let names: Vec<&str> = tells[0].text.split(' ').collect();
    assert!(
        names.contains(&"HOME") && names.contains(&"LANG") && names.contains(&"PATH"),
        "{names:?}"
    );
    assert!(
        !names.contains(&"GH_TOKEN") && !names.contains(&"HTTPS_PROXY"),
        "{names:?}"
    );
    assert!(tells[1].text.ends_with("\n… cut at 4000 characters"));
    assert!(tells[1].text.chars().count() < 4_100);

    let queue = checkout.root().join("build/checks/queue");
    fs::remove_file(&queue).expect("the program goes");
    symlink("/bin/echo", &queue).expect("a link");
    let tells = checkout
        .duty()
        .pass(&mut ChecksTold::default(), at(NOON))
        .expect("a pass");
    assert_eq!(tells.len(), 1, "the link is not followed");
}

/// Break: join the name unchecked, and a row starts any program of the machine.
#[test]
fn a_row_names_a_file_of_the_folder_a_pace_and_a_name_of_its_own() {
    let checkout = Checkout::new();
    let row = |run: &str, every: &str| {
        let row = format!(
            "[[check]]\nname = \"a\"\nrun = \"{run}\"\nevery = \"{every}\"\nto = \"manager\"\n"
        );
        checkout.load(&row).map(|checks| checks.len())
    };
    assert_eq!(row("a", "1d"), Ok(1));
    for outside in [
        "/bin/sh", "../a", "..", ".", "a/b", "a/", "./a", "", ".a", "-a",
    ] {
        let refused = row(outside, "1d").expect_err(outside);
        assert!(
            refused.contains(&format!("{outside:?} is no name of a program's file")),
            "{refused}"
        );
    }
    for short in ["59s", "0s", "-1h"] {
        let refused = row("a", short).expect_err(short);
        assert!(
            refused.contains("a check runs once a minute at most"),
            "{refused}"
        );
    }
    assert!(row("a", "daily").is_err());

    let missing = Check::all(&Checkout::new().build()).expect("no file is no check");
    assert_eq!(missing.len(), 0);
    let twice = checkout
        .load(&format!("{ROWS}{ROWS}"))
        .expect_err("two of a name");
    assert_eq!(twice, "checks.toml: two checks are named disk");
    assert_eq!(checkout.load("# None.\n").map(|checks| checks.len()), Ok(0));
}

/// Docker as a look at its disk meets it: `df` in a container prints the space on it, `docker system df` what it keeps, and
/// each fails without its text; and whether it is on.
#[derive(Clone)]
struct Docker {
    space: Arc<Mutex<Option<String>>>,
    kept: Arc<Mutex<Option<String>>>,
    on: Arc<AtomicBool>,
    /// Whether it has the image that a look at the disk runs from.
    has_image: Arc<AtomicBool>,
}

impl Docker {
    /// Docker with a disk of 50 GB, `taken` GB of it.
    fn with(taken: f64) -> Docker {
        let docker = Docker {
            space: Arc::default(),
            kept: Arc::default(),
            on: Arc::new(AtomicBool::new(true)),
            has_image: Arc::new(AtomicBool::new(true)),
        };
        docker.takes(taken);
        docker
    }

    /// `taken` GB of the disk are taken, and its images, which share most of their layers, count for 90 GB.
    fn takes(&self, taken: f64) {
        let free = ((50.0 - taken) * 1e9).round();
        let space = format!("  1B-blocks       Avail\n50000000000 {free}\n");
        let kept = [
            ("Images", "90GB"),
            ("Containers", "1500MB"),
            ("Local Volumes", "0B"),
        ]
        .map(|(kind, size)| {
            format!("{{\"Active\":\"1\",\"Size\":\"{size}\",\"Type\":\"{kind}\"}}\n")
        });
        *self.space.lock().expect("the space") = Some(space);
        *self.kept.lock().expect("what it keeps") = Some(kept.concat());
    }
}

impl CommandRunner for Docker {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let asked = command.argv()[1..].join(" ");
        let on = self.on.load(Ordering::Relaxed);
        let has_image = self.has_image.load(Ordering::Relaxed);
        let said = if asked.starts_with("image ls") {
            Some(if has_image { "sha256:391b\n" } else { "" }.to_owned())
        } else if asked.starts_with("system df") {
            self.kept.lock().expect("what it keeps").clone()
        } else if asked.contains("--entrypoint /usr/sbin/fstrim") {
            None
        } else if asked.contains("--entrypoint /bin/df") {
            let space = self.space.lock().expect("the space").clone();
            space.filter(|_| has_image)
        } else {
            Some("6.8.0".to_owned())
        };
        let said = said.filter(|_| on);
        Ok(Done {
            program: "docker".to_owned(),
            code: Some(i32::from(said.is_none())),
            signal: None,
            stdout: said.unwrap_or_default().into_bytes(),
            stderr: Vec::new(),
        })
    }
}

const DISK: &str = r#"
[[check]]
name = "docker-disk"
every = "10m"
to = "team-lead"
docker_disk = { percent = 80 }
"#;

impl Docker {
    /// What the check of Docker's disk tells at each of `looks`, ten minutes apart, each with what `before` it does to it; the duty and its record are read anew before each.
    fn disk_looks(&self, before: &[&dyn Fn(&Docker)]) -> Vec<Vec<String>> {
        let checkout = Checkout::new();
        let mut kept = serde_json::to_string(&ChecksTold::default()).expect("a record");
        let looks = before.iter().zip(0..).map(|(before, look)| {
            before(self);
            let checks = checkout.load(DISK).expect("the check");
            let mut duty = Checks::new(
                checks,
                checkout.root().to_owned(),
                self.clone(),
                Env::current(),
                own(),
            );
            let mut told = serde_json::from_str(&kept).expect("the record");
            let now = at(NOON) + Duration::from_secs(600 * look);
            let tells = duty.pass(&mut told, now).expect("a pass");
            kept = serde_json::to_string(&told).expect("a record");
            tells.into_iter().map(|tell| tell.text).collect()
        });
        looks.collect()
    }
}

/// Breaks: go by what Docker counts, in place of the disk's own space; tell every look over the bar; forget with the daemon that it was told; or count a look while Docker is off as
/// one under the bar.
#[test]
fn docker_s_disk_over_its_bar_is_told_once_until_it_was_under_it() {
    let docker = Docker::with(40.0);
    let told = docker.disk_looks(&[
        &|_| {},
        &|docker| docker.takes(40.1),
        &|docker| docker.takes(45.0),
        &|docker| docker.on.store(false, Ordering::Relaxed),
        &|docker| docker.on.store(true, Ordering::Relaxed),
        &|docker| docker.takes(20.0),
        &|docker| docker.takes(50.0),
    ]);
    let counts: Vec<usize> = told.iter().map(Vec::len).collect();
    assert_eq!(counts, [0, 1, 0, 0, 0, 0, 1], "{told:?}");
    let first = &told[1][0];
    assert!(
        first.starts_with(
            "Docker's disk has 9.9 GB free of 50.0 GB: over 80 % is taken. Docker counts, in GB, images 90.0, containers 1.5, \
             local volumes 0.0;"
        ),
        "{first}"
    );
    assert!(told[6][0].contains("has 0.0 GB free"), "{told:?}");
}

/// Break: write a run without a bar passed as anything else than its time, and an older record no longer reads.
#[test]
fn a_record_of_times_alone_reads_and_writes_back_as_it_was() {
    let record = format!("{{\"docker-disk\":\"{NOON}\"}}");
    let mut told: ChecksTold = serde_json::from_str(&record).expect("the record");
    let docker = Docker::with(45.0);
    let checkout = Checkout::new();
    let checks = checkout.load(DISK).expect("the check");
    let mut duty = Checks::new(
        checks,
        checkout.root().to_owned(),
        docker,
        Env::current(),
        own(),
    );
    assert!(
        duty.pass(&mut told, at("2026-12-08T12:09:00Z"))
            .expect("a pass")
            .is_empty()
    );
    assert_eq!(serde_json::to_string(&told).expect("a record"), record);
    assert_eq!(
        duty.pass(&mut told, at("2026-12-08T12:10:00Z"))
            .expect("a pass")
            .len(),
        1
    );
}

/// Breaks: say it in Docker's words, and nobody reads what brings the image; or say it of a Docker that fails with the image
/// there, or of one that is off.
#[test]
fn a_look_or_a_trim_without_its_image_names_what_fetches_it() {
    let docker = Docker::with(20.0);
    let fetches = format!("`docker pull {TRIMMER}` fetches it");
    let looks = || {
        Dockers::of_account(&docker)
            .space()
            .map_err(|error| error.to_string())
    };
    let trims = || {
        let gave = Dockers::of_account(&docker).give_back(UNHURRIED);
        gave.map_err(|error| error.to_string())
    };

    docker.has_image.store(false, Ordering::Relaxed);
    for why in [looks().map(drop), trims().map(drop)] {
        assert!(
            why.as_ref().is_err_and(|why| why.contains(&fetches)),
            "{why:?}"
        );
    }

    docker.has_image.store(true, Ordering::Relaxed);
    *docker.space.lock().expect("the space") = None;
    for why in [looks().map(drop), trims().map(drop)] {
        assert!(
            why.as_ref().is_err_and(|why| !why.contains("docker pull")),
            "{why:?}"
        );
    }

    docker.has_image.store(false, Ordering::Relaxed);
    docker.on.store(false, Ordering::Relaxed);
    assert_eq!(looks(), Ok(None));
    assert!(trims().is_err_and(|why| !why.contains("docker pull")));
}

/// Break: take every failed look for Docker being off, and a check that no longer reads the disk is never noticed.
#[test]
fn a_docker_that_answers_but_not_what_it_keeps_is_a_failed_check() {
    let docker = Docker::with(20.0);
    let checkout = Checkout::new();
    let none = || None;
    for (space, kept) in [
        (none(), none()),
        (Some("no table"), none()),
        (Some("1B-blocks Avail\n50000000000\n"), none()),
        (Some("1B-blocks Avail\n50000000000 0\n"), none()),
        (
            Some("1B-blocks Avail\n50000000000 0\n"),
            Some(r#"{"Type":"Images","Size":"20 parsecs"}"#),
        ),
    ] {
        *docker.space.lock().expect("the space") = space.map(str::to_owned);
        *docker.kept.lock().expect("what it keeps") = kept.map(str::to_owned);
        let checks = checkout.load(DISK).expect("the check");
        let mut duty = Checks::new(
            checks,
            checkout.root().to_owned(),
            docker.clone(),
            Env::current(),
            own(),
        );
        assert!(
            duty.pass(&mut ChecksTold::default(), at(NOON))
                .expect("a pass")
                .is_empty()
        );
        assert!(duty.tried()[0].failed.is_some(), "{space:?} {kept:?}");
        assert_eq!(duty.every(at(NOON)), RETRY);
    }
}

/// Breaks: tell a copy that is the same; pass over a file that is gone, which the program names beside its answer; tell what
/// a program that failed printed; or keep its colours.
#[test]
fn a_copy_that_differs_is_told_with_its_mend_and_a_failed_look_without_its_words() {
    let checkout = Checkout::new();
    let home = checkout.root().join("home");
    let folder = home.join("menus");
    fs::create_dir_all(&folder).expect("the copy's folder");
    let row = r#"
[[check]]
name = "menus"
every = "1d"
to = "manager"
same_copy = { folder = "menus", run = ["/bin/sh", "compare", "--look"], same = "Nothing changed", mend = "Copy it." }
"#;
    let place = folder.display();
    let differs = format!("The copy in {place} differs. Copy it.\n");
    let failed = format!(
        "`/bin/sh compare --look` in {place} failed, so nobody knows whether the copy there is the same. Run it there and \
         read why. Copy it."
    );
    for (program, said) in [
        ("echo 'Nothing changed: it matches.'", None),
        (
            r"printf 'Changes:\n \033[31mM\033[m soup.md\n'; echo $1",
            Some(format!("{differs}Changes:\n M soup.md\n--look")),
        ),
        (
            "echo 'Nothing changed: it matches.'; echo 'gone: tea.md' >&2",
            Some(format!(
                "{differs}Nothing changed: it matches.\ngone: tea.md"
            )),
        ),
        ("echo 'the key of the safe'; exit 1", Some(failed)),
    ] {
        fs::write(folder.join("compare"), program).expect("the program");
        let mut duty = Checks::new(
            checkout.load(row).expect("the check"),
            checkout.root().to_owned(),
            System::default(),
            Env::current(),
            own_at(&home),
        );
        let tells = duty
            .pass(&mut ChecksTold::default(), at(NOON))
            .expect("a pass");
        let said: Vec<Tell> = said
            .into_iter()
            .map(|said| Tell::notice(MANAGER, said, Wake::Now))
            .collect();
        assert_eq!(tells, said, "{program}");
        assert_eq!(duty.tried()[0].failed, None, "{program}");
    }
}

/// Breaks: take the program where a row names two works; let `needs` stand beside a check of co's own; give a figure a
/// default; or pass over an unknown key.
#[test]
fn a_row_names_one_check_with_all_its_figures() {
    let checkout = Checkout::new();
    let row = |work: &str| {
        let head = "[[check]]\nname = \"disk\"\nevery = \"10m\"\nto = \"team-lead\"\n";
        checkout.load(&format!("{head}{work}\n"))
    };
    let disk = "docker_disk = { percent = 80 }";
    assert!(row(disk).is_ok());
    // As an earlier version asks for it.
    assert!(row("docker_disk = { gb = 50, percent = 80 }").is_ok());
    for (work, says) in [
        ("", "exactly one"),
        (&format!("run = \"disk\"\n{disk}"), "exactly one"),
        (&format!("needs = \"docker\"\n{disk}"), "`needs`"),
        (&format!("within = \"15m\"\n{disk}"), "goes with `run`"),
        ("run = \"disk\"\nwithin = \"30d\"", "shorter than `every`"),
        ("run = \"disk\"\nwithin = \"45s\"", "`within` is for"),
        ("run = \"disk\"\nwithin = \"long\"", "`within`:"),
        ("docker_disc = { gb = 50, percent = 80 }", "docker_disc"),
        ("docker_disk = { gb = 50 }", "percent"),
        ("docker_disk = { gb = 50, percent = 101 }", "101 %"),
        ("docker_disk = { gb = 50, percent = 80, mb = 1 }", "mb"),
        (
            &format!("docker_tests = {{ closed_for = \"24h\", removes = true }}\n{disk}"),
            "exactly one",
        ),
        ("docker_tests = { closed_for = \"24h\" }", "removes"),
        ("docker_tests = { removes = true }", "closed_for"),
        (
            &format!("daemon_cost = {{ mb = 250, thousand_commands = \"25s\" }}\n{disk}"),
            "exactly one",
        ),
        ("daemon_cost = { mb = 250 }", "thousand_commands"),
        ("daemon_cost = { percent = 3 }", "mb"),
        ("daemon_cost = { mb = 0, percent = 3 }", "0 MB"),
        (
            "daemon_cost = { mb = 250, thousand_commands = \"0s\" }",
            "over 0",
        ),
        ("daemon_cost = { mb = 250, percent = 3, gb = 1 }", "gb"),
        (
            &format!("role_pin = {{ branch = \"main\", mend = \"m\" }}\n{disk}"),
            "exactly one",
        ),
        ("role_pin = { mend = \"m\" }", "branch"),
        ("role_pin = { branch = \"main\" }", "mend"),
        ("mcp_server = { entry = \"menu\" }", "url"),
        (
            "mcp_server = { entry = \"m\", url = \"menu/mcp\", helper = \"h\", answers = 401, mend = \"m\" }",
            "no address",
        ),
        ("deployed_image = { called = \"the oven\" }", "pods"),
        (
            "same_copy = { folder = \"menus\", run = [\"compare\"], same = \"Same.\" }",
            "mend",
        ),
    ] {
        let refused = row(work).expect_err(work);
        assert!(refused.contains(says), "{work}: {refused}");
    }
}
