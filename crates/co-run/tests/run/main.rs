//! co-run's suite: runs in processes of their own that take turns, a dead one and what it left, a stop, the files a run
//! tests, and a run taken out. Each command says over a named pipe that it started and goes on when a second one says
//! so, so no test waits for a time.

mod away;
mod beside;
mod builds;
mod cache;
mod copies;
mod door;
mod each;
mod kept;
mod lanes;
mod machine;
mod nextest;
mod pack;
mod pinned;
mod reading;
mod report;
mod server;
mod starts;
mod there;

use std::{
    cell::Cell,
    collections::{
        BTreeMap,
        BTreeSet,
        VecDeque,
    },
    fs::{
        self,
        File,
        Permissions,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Read as _,
        Write as _,
    },
    num::NonZeroUsize,
    os::unix::{
        fs::{
            MetadataExt as _,
            PermissionsExt as _,
        },
        process::CommandExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
        SystemTime,
    },
};

use co_core::{
    At,
    Build,
    Clock as _,
    Home,
    LastTest,
    Refusal,
    Sha,
    System,
    SystemClock,
    TaskId,
    company::Settings,
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
    group::{
        FORKS,
        KILLS,
    },
    logs::Warnings,
};
use co_run::{
    Carries,
    Cleared,
    End,
    Entry,
    Files,
    Follow,
    GRACE,
    Host,
    InTurn,
    KeptPrograms,
    Lane,
    Lanes,
    OfPush,
    Offers,
    Out,
    Over,
    Pack,
    Parts,
    PickedTests,
    Place,
    Places,
    ProgramFolders,
    Programs,
    Reach,
    Runs,
    RunsError,
    Said,
    SaysClippy,
    Sends,
    Shut,
    Silence,
    Standing,
    Starts,
    State,
    Stays,
    Stop,
    Tested,
    Turn,
    What,
};
use co_sys::{
    Bytes,
    FreeSpace as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use nix::{
    sys::{
        signal::{
            Signal,
            kill,
        },
        stat::Mode,
    },
    unistd::{
        Pid,
        mkfifo,
    },
};
use rustix::process::setsid;
use serde::Deserialize;
use serde_json::value::RawValue;
use tempfile::TempDir;

/// Files that go over as they are.
struct Plain<'a>(&'a [u8]);

impl Carries for Plain<'_> {
    fn pack(&self, _held: Option<&Sha>) -> Result<Pack, Stays> {
        let tree = "1".repeat(40).parse();
        Ok(Pack {
            tree: tree.map_err(|_| Stays::Here("no tree".to_owned()))?,
            bytes: self.0.to_vec(),
        })
    }
}

/// What a stand-in for the other machine's call begins with, in bash: it reads the order into `order`, and of its files the
/// `tree` and the length of the pack into `size`. The pack comes next.
const TAKES: &str = "read -r order || exit 255; echo 'holds nothing'; read -r tree size";
/// The same with the pack, which goes nowhere. A call that ends before it read all breaks its caller's write now and then.
const TAKES_ALL: &str = "read -r order || exit 255; echo 'holds nothing'; read -r tree size; head -c \"$size\" > /dev/null";

/// The queue's folder, for the process of a run.
const RUNS: &str = "CO_RUN_TEST_RUNS";
/// The run, for its process.
const ENTRY: &str = "CO_RUN_TEST_ENTRY";
/// The script that starts the run's command.
const SCRIPT: &str = "CO_RUN_TEST_SCRIPT";
/// The script that has another machine run the command.
const AWAY: &str = "CO_RUN_TEST_AWAY";
/// The folder of a bench whose `call` reaches another machine.
const THERE: &str = "CO_RUN_TEST_THERE";
/// A pipe on which the call says that it began, where GitHub answers no sooner.
const CALLED: &str = "CO_RUN_TEST_CALLED";
/// Set where GitHub tells the repository to nobody who does not sign in.
const HIDDEN: &str = "CO_RUN_TEST_HIDDEN";
/// Set where the program that signs in to GitHub fails too.
const UNSIGNED: &str = "CO_RUN_TEST_UNSIGNED";
/// How many places the main lane has; one where it is not set.
const PLACES: &str = "CO_RUN_TEST_PLACES";
/// How many places the lane of the other machine has; one where it is not set.
const AWAY_PLACES: &str = "CO_RUN_TEST_AWAY_PLACES";
/// The file that holds what this machine says of a run of Clippy: nothing, what it finds, or no file where it does not say.
const SAYS: &str = "CO_RUN_TEST_SAYS";
/// The ending of the file with the compiler's lines that offer a rewrite.
const OFFERS: &str = "offers";
/// How long the run's command may say nothing.
const SILENCE: &str = "CO_RUN_TEST_SILENCE";
/// Set where the run's process ends as soon as it has its turn.
const ENDS: &str = "CO_RUN_TEST_ENDS";

/// What a run says once a stop holds it.
const HELD: &str = "held";

/// A stop that holds while a file stands, is lifted by a word on a pipe, and takes a run out by the word in another file.
struct FileStop(PathBuf);

impl Stop for FileStop {
    fn holds(&self) -> bool {
        self.0.join("stop").exists()
    }

    fn lifted(&self) -> Result<(), Refusal> {
        writeln!(io::stdout(), "{HELD}")
            .map_err(|error| Refusal::new(error.to_string()))?;
        fs::read(self.0.join("lift"))
            .map(drop)
            .map_err(|error| Refusal::new(error.to_string()))
    }

    fn takes_out(&self) -> Option<Out> {
        let word = fs::read_to_string(self.0.join("takes_out")).ok()?;
        Some(serde_json::from_str(&word).expect("a word"))
    }
}

/// News of the queue's folder that come as a word on a pipe.
struct Told(PathBuf);

impl Follow for Told {
    fn until(
        &self,
        _: &Path,
        come: impl Fn() -> Result<bool, RunsError>,
    ) -> Result<(), Refusal> {
        let refusal = |error: io::Error| Refusal::new(error.to_string());
        while !come()? {
            fs::write(self.0.join("news.up"), "up\n").map_err(refusal)?;
            fs::read(self.0.join("news.go")).map_err(refusal)?;
        }
        Ok(())
    }
}

/// A line of the compiler's data.
#[derive(Deserialize)]
struct Line {
    message: Box<RawValue>,
}

/// Says what stands in a file, and offers what the compiler's lines beside it do, which name files from the folder `rust`.
struct Says(PathBuf);

impl SaysClippy for Says {
    fn said(&self, what: &What, log: &mut dyn io::Write) -> Result<Said, Refusal> {
        let said = fs::read_to_string(&self.0).map_err(Refusal::of)?;
        write!(log, "{said}").map_err(Refusal::of)?;
        let lines = fs::read_to_string(self.0.with_extension(OFFERS)).unwrap_or_default();
        let lines = lines
            .lines()
            .filter_map(|line| serde_json::from_str::<Line>(line).ok());
        let remarks = lines.map(|line| line.message.get().to_owned()).collect();
        let offers = BTreeMap::from([("rust".into(), remarks)]);
        Ok(Said {
            is_clean: said.is_empty(),
            patch: Offers::patch_of(&offers, what, &System::default()),
        })
    }
}

/// The pipes of [`a_server`]: the one that hears that it is up, and the one that ends it.
const UP: &str = "CO_RUN_TEST_UP";
const GO: &str = "CO_RUN_TEST_GO";

#[test]
#[ignore = "a server that a run leaves behind, outside its group"]
fn a_server() {
    setsid().expect("a session of its own");
    let pipe = |name| std::env::var(name).expect("the test names it");
    fs::write(pipe(UP), "up").expect("a word");
    fs::read(pipe(GO)).expect("a word");
}

#[test]
#[ignore = "the process of a run, which the other tests start"]
fn a_run() {
    let var = |name| std::env::var(name).expect("the test names it");
    let runs = PathBuf::from(var(RUNS));
    let folder = runs.parent().expect("a folder").to_owned();
    let (stop, news) = (FileStop(folder.clone()), Told(folder));
    let entry: Entry = serde_json::from_str(&var(ENTRY)).expect("a run");
    let queue = Runs::at(runs).expect("the queue");
    let held = queue.folder().to_owned();
    let silence = std::env::var(SILENCE)
        .ok()
        .map(|time| time.parse().expect("a time"));
    let mut turn = Turn::take(queue, entry, io::stdin())
        .expect("its place")
        .ended_after(silence);
    let of = |name| {
        std::env::var(name).map_or(NonZeroUsize::MIN, |places| {
            places.parse().expect("a number")
        })
    };
    let places = Places {
        main: of(PLACES),
        away: of(AWAY_PLACES),
    };
    let programs = without_copies(&held);
    while turn
        .wait(places, &stop, &news, &SystemClock)
        .expect("a turn")
    {
        if std::env::var_os(ENDS).is_some() {
            std::process::exit(0);
        }
        let script = if turn.lane() == Lane::Away {
            AWAY
        } else {
            SCRIPT
        };
        let there = std::env::var(THERE)
            .ok()
            .filter(|_| turn.lane() == Lane::Away);
        let github = there.as_ref().map(|there| format!("file://{there}/github"));
        let at = there.as_ref().map(PathBuf::from).unwrap_or_default();
        let hears = away::Github {
            shown: at.join("github/acme/tool"),
            line: Some(at.join("pushed")).filter(|line| line.exists()),
            queue: held.clone(),
        };
        let starts = match (&there, &github) {
            _ if turn.lane() == Lane::Clippy => {
                Starts::Said(Box::new(Says(PathBuf::from(var(SAYS)))))
            }
            (Some(there), Some(github)) => {
                let lanes = Lanes::of(&Build::at(there)).expect("the settings");
                Starts::There(Box::new(Sends {
                    leaves: lanes.leaving().expect("what may leave").clone(),
                    rows: away::rows(&at),
                    runners: co_run::Runners::default(),
                    github,
                    search: &away::Finds,
                    runner: match std::env::var_os(HIDDEN) {
                        Some(_) if std::env::var_os(UNSIGNED).is_some() => {
                            Arc::new(away::SignsIn(away::NO_ACCESS))
                        }
                        Some(_) => Arc::new(away::Hides),
                        None => Arc::new(away::AfterCall::of(std::env::var_os(CALLED))),
                    },
                    machine: Ok(co_run::Machine {
                        call: Reach::Program(vec![format!("{there}/call")]),
                        opens: Duration::from_secs(20),
                        silent: Duration::from_secs(20),
                        kept: 2_000_000,
                    }),
                    searched: PathBuf::from(format!("{there}/searched")),
                    tests: &hears,
                }))
            }
            _ => std::env::var_os(script)
                .map_or(Starts::Folder, |script| Starts::Script(script.into())),
        };
        let Some(back) = turn.run(starts, &programs, &SystemClock).expect("an end")
        else {
            break;
        };
        turn = back;
    }
}

/// The programs of the PATH alone: `home` holds neither rustup nor Foundry, whose programs have copies.
fn without_copies(home: &Path) -> Programs<'static> {
    Programs {
        kept: KeptPrograms::of(&Home::at(home), home, ProgramFolders::default()),
        lays: &|kept| unreachable!("a copy of {kept}"),
        cargo_home: None,
        closed: Vec::new(),
    }
}

/// A queue, a clone of one file, and the pipes its commands speak over.
struct Machine {
    folder: TempDir,
    runs: Runs,
}

impl Machine {
    fn new() -> Machine {
        let folder = tempfile::tempdir().expect("a folder");
        let clone = folder.path().join("clone");
        fs::create_dir(&clone).expect("a folder");
        fs::write(clone.join("tested"), "as added\n").expect("a file");
        clone.init("main");
        let runs = Runs::at(folder.path().join("runs")).expect("a queue");
        Machine { folder, runs }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn clone(&self) -> PathBuf {
        self.path("clone")
    }

    fn pipe(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        mkfifo(&path, Mode::S_IRWXU).expect("a pipe");
        path
    }

    /// A run that notes its start, says so, waits for the word to go on, and notes its end.
    fn talking(&self, name: &str) -> What {
        let (up, go) = (
            self.pipe(&format!("{name}.up")),
            self.pipe(&format!("{name}.go")),
        );
        let journal = self.path("journal");
        let script = format!(
            "echo {name} starts >> '{journal}'; echo up > '{up}'; read word < '{go}'; echo {name} ends >> '{journal}'",
            journal = journal.display(),
            up = up.display(),
            go = go.display(),
        );
        self.what(&["sh", "-c", &script])
    }

    /// [`talking`](Machine::talking) in a clone of its own.
    fn apart(&self, name: &str) -> What {
        let clone = self.path(&format!("clone of {name}"));
        clone.init("main");
        fs::write(clone.join("tested"), name).expect("a file");
        let files = Files::of(&clone, &Home::at("/nowhere")).expect("the files");
        What {
            clone: files.clone,
            commit: files.commit,
            of_commit: false,
            tree: Some(files.tree),
            ..self.talking(name)
        }
    }

    /// Adds a run to a main lane of two places.
    fn add_of_two(&self, what: What) -> u64 {
        self.add_with(what, &[(PLACES, Path::new("2"))])
    }

    fn place(&self, id: u64) -> Option<usize> {
        self.runs.one(id).expect("the run").entry.place
    }

    /// A run of `owner` for another machine: two named tests where `is_short`, else a whole suite.
    fn suite(&self, owner: &str, is_short: bool) -> What {
        let named: &[&str] = if is_short {
            &["a_name", "another"]
        } else {
            &[]
        };
        let words = [&["cargo", "test", "-p", "engine"], named].concat();
        What {
            owner: owner.to_owned(),
            lane: Lane::Away,
            ..self.what(&words)
        }
    }

    fn what(&self, command: &[&str]) -> What {
        let files = Files::of(&self.clone(), &Home::at("/nowhere")).expect("the files");
        What {
            folder: files.folder,
            commit: files.commit,
            tree: Some(files.tree),
            ..What::of("Ada", files.clone, command.iter().copied())
        }
    }

    /// The run of [`Machine::talking`] whose command first leaves a server behind, outside its group: both have started.
    fn leaving(&self, name: &str) -> u64 {
        let (up, go) = (self.pipe("server.up"), self.pipe("server.go"));
        let mut what = self.talking(name);
        let program = std::env::current_exe().expect("this program");
        // The lock of the build is its standard input, which a shell takes from what it starts beside itself.
        let server = format!(
            "{{ {UP}='{}' {GO}='{}' '{}' --exact a_server --ignored <&3 & }} 3<&0; ",
            up.display(),
            go.display(),
            program.display()
        );
        what.command[2].insert_str(0, &server);
        let id = self.add(what);
        self.started("server");
        self.started(name);
        id
    }

    fn add(&self, what: What) -> u64 {
        self.add_with(what, &[])
    }

    fn add_with(&self, what: What, env: &[(&str, &Path)]) -> u64 {
        let place = self
            .runs
            .add(what, SystemClock.now().into())
            .expect("a place");
        self.begins(place, env)
    }

    /// Starts the process of the run at `place`, which knows it by its file.
    fn begins(&self, place: Place, env: &[(&str, &Path)]) -> u64 {
        let id = place.id();
        let entry = self.runs.one(id).expect("the run").entry;
        let entry = serde_json::to_string(&entry).expect("a document");
        let mut command = Command::new(std::env::current_exe().expect("this program"));
        command
            .args(["--exact", "a_run", "--ignored"])
            .env(RUNS, self.path("runs"))
            .env(ENTRY, entry)
            .envs(env.iter().copied());
        let mut process = place.hand_to(&mut command).expect("a process");
        // As the system does for a run whose starter has ended.
        thread::spawn(move || process.wait());
        id
    }

    /// Waits until the run's command has started.
    fn started(&self, name: &str) {
        fs::read(self.path(&format!("{name}.up"))).expect("a word");
    }

    /// Lets the run's command end.
    fn go(&self, name: &str) {
        fs::write(self.path(&format!("{name}.go")), "go\n").expect("a word");
    }

    /// Lets a place go. A program that another test starts at that moment holds its lock too, until it is its own.
    fn leaves(&self, place: Place) {
        let id = place.id();
        drop(place);
        self.ended(id);
    }

    /// Writes the file of a run.
    fn writes(&self, entry: &Entry) {
        let file = self.path(&format!("runs/{}.json", entry.id));
        fs::write(file, serde_json::to_vec(entry).expect("a run")).expect("its file");
    }

    /// Has a run its turn and its end, with no process.
    fn went(&self, place: Place) {
        let now = Some(SystemClock.now().into());
        self.writes(&Entry {
            started: now,
            ended: now,
            end: Some(End::Passed),
            ..place.entry().clone()
        });
        self.leaves(place);
    }

    /// Waits until the run's process is gone, and says how it stands.
    fn ended(&self, id: u64) -> State {
        let path = self.path(&format!("runs/{id}.lock"));
        // A run that waits anew has a new lock in the old one's place.
        loop {
            let lock = File::open(&path).expect("a lock");
            lock.lock_shared().expect("its process ends");
            let held = lock.metadata().expect("the lock").ino();
            if fs::metadata(&path).expect("the lock").ino() == held {
                return self.state(id);
            }
        }
    }

    fn state(&self, id: u64) -> State {
        self.runs.one(id).expect("the run").state
    }

    /// Kills the run's own process alone.
    fn kill(&self, id: u64) {
        let process = self
            .runs
            .one(id)
            .expect("the run")
            .entry
            .process
            .expect("its process");
        kill(Pid::from_raw(process.pid.0), Signal::SIGKILL).expect("a kill");
    }

    fn journal(&self) -> Vec<String> {
        let noted = fs::read_to_string(self.path("journal")).unwrap_or_default();
        noted.lines().map(str::to_owned).collect()
    }

    fn output(&self, id: u64) -> String {
        fs::read_to_string(self.runs.log(id)).expect("a log")
    }
}

/// A test that fails sends its runs no word any more, and a run outlives who added it.
impl Drop for Machine {
    fn drop(&mut self) {
        if !thread::panicking() {
            return;
        }
        let out = Out {
            by: "Ada".to_owned(),
            why: "the test failed".to_owned(),
            at: SystemClock.now().into(),
        };
        for run in self.runs.all().unwrap_or_default() {
            if run.state.open() {
                let _ = self.runs.take_out(run.entry.id, &out, GRACE);
            }
        }
    }
}

/// Breaks: leave the number to who reads the output; take a run whose output tells nothing for one that ran no test; or ask
/// for a number where no test was to run.
#[test]
fn a_run_here_writes_down_what_its_output_tells_of_its_tests() {
    let machine = Machine::new();
    let passes = "printf '\\033[1mtest result: ok. 3 passed; 0 failed;\\033[0m\\n'";
    let fails = "echo 'test result: FAILED. 1 passed; 1 failed;'; exit 1";
    for (command, tested) in [
        (&["sh", "-c", passes][..], Some(Tested::Ran(3))),
        (&["sh", "-c", fails], Some(Tested::Ran(2))),
        (&["sh", "-c", "true", "test"], Some(Tested::Unknown)),
        (&["true"], None),
    ] {
        let id = machine.add(machine.what(command));
        machine.ended(id);
        let entry = machine.runs.one(id).expect("the run").entry;
        assert_eq!(entry.tested, tested, "{command:?}");
    }
}

#[test]
fn two_of_a_lane_never_overlap_and_go_in_the_order_added() {
    let machine = Machine::new();
    let first = machine.add(machine.talking("first"));
    machine.started("first");
    let second = machine.add(machine.talking("second"));
    assert_eq!(machine.state(second), State::Waiting);
    machine.go("first");
    machine.started("second");
    machine.go("second");
    assert_eq!(machine.ended(first), State::Ended(End::Passed));
    assert_eq!(machine.ended(second), State::Ended(End::Passed));
    assert_eq!(
        machine.journal(),
        ["first starts", "first ends", "second starts", "second ends"]
    );
}

#[test]
fn as_many_go_at_once_as_the_main_lane_has_places_and_the_next_takes_the_one_that_frees()
{
    let machine = Machine::new();
    let first = machine.add_of_two(machine.apart("first"));
    machine.started("first");
    let second = machine.add_of_two(machine.apart("second"));
    machine.started("second");
    let third = machine.add_of_two(machine.apart("third"));
    machine.go("first");
    machine.started("third");
    assert_eq!(machine.state(second), State::Running);
    assert_eq!(
        [first, second, third].map(|id| machine.place(id)),
        [Some(1), Some(2), Some(1)]
    );
    machine.go("second");
    machine.go("third");
    machine.ended(second);
    machine.ended(third);
    assert_eq!(
        machine.journal()[..3],
        ["first starts", "second starts", "first ends"]
    );
}

#[test]
fn two_of_a_clone_never_overlap_and_hold_no_other_clone_s_back() {
    let machine = Machine::new();
    machine.add_of_two(machine.talking("first"));
    machine.started("first");
    let again = machine.add_of_two(machine.talking("again"));
    let other = machine.add_of_two(machine.apart("other"));
    machine.started("other");
    assert_eq!(machine.state(again), State::Waiting);
    machine.go("other");
    machine.ended(other);
    machine.go("first");
    machine.started("again");
    machine.go("again");
    machine.ended(again);
    assert_eq!(
        machine.journal(),
        [
            "first starts",
            "other starts",
            "other ends",
            "first ends",
            "again starts",
            "again ends"
        ]
    );
}

/// Break: count a push that goes on by the time of its commit, which a clock ahead of this one may have made.
#[test]
fn a_push_that_goes_on_has_its_commit_cleared_whenever_that_was_made() {
    let machine = Machine::new();
    let commit = "a".repeat(40).parse().expect("a commit");
    let repo = "acme/tool".parse().expect("a repository");
    let clone = machine.clone();
    let what = What::by_itself((&repo, &clone, &commit), vec!["git".to_owned()]);
    let place = machine.runs.add(what, SystemClock.now().into());
    let (id, place) = place.map(|place| (place.id(), place)).expect("a place");
    let (mut turn, _log) = place.taken(&machine.runs).expect("its turn");
    turn.clears(Cleared::Passed).expect("written");
    let later = At::from(SystemClock.now() + SignedDuration::from_hours(1));
    let cleared = machine.runs.cleared(&repo, &commit, later);
    let cleared = cleared
        .expect("the runs")
        .map(|(entry, how)| (entry.id, how));
    assert_eq!(cleared, Some((id, Cleared::Passed)));
}

/// Breaks: begin before the turn; wait in another lane than the runs of this machine; let the next run begin beside the work; end it with nothing said.
#[test]
fn work_of_this_process_takes_a_turn_as_a_run_does() {
    let machine = Machine::new();
    let first = machine.add(machine.talking("first"));
    machine.started("first");
    let commit = "a".repeat(40).parse().expect("a commit");
    let repo = "acme/tool".parse().expect("a repository");
    let clone = machine.clone();
    let what = What::by_itself((&repo, &clone, &commit), vec!["work".to_owned()]);
    let place = machine.runs.add(what, SystemClock.now().into());
    let place = place.expect("a place");
    let own = place.id();
    let standing =
        machine
            .runs
            .standing(place.entry(), NonZeroUsize::MIN, &mut Over::default());
    assert_eq!(
        standing.expect("a look"),
        Standing::Behind(vec![(first, Lane::Main)])
    );
    let (mut turn, mut log) = place.taken(&machine.runs).expect("its turn");
    let behind = machine.add(machine.apart("behind"));
    assert_eq!(machine.state(own), State::Waiting);

    machine.go("first");
    let places = Places {
        main: NonZeroUsize::MIN,
        away: NonZeroUsize::MIN,
    };
    let folder = machine.folder.path();
    let (stop, news) = (FileStop(folder.to_owned()), Told(folder.to_owned()));
    assert!(
        turn.wait(places, &stop, &news, &SystemClock)
            .expect("a turn")
    );
    assert_eq!(
        (machine.state(own), machine.state(behind)),
        (State::Running, State::Waiting)
    );
    writeln!(log, "it does not compile").expect("its output");
    turn.worked(false, &SystemClock).expect("its end");

    machine.started("behind");
    assert_eq!(machine.state(own), State::Ended(End::Failed(None)));
    let said = machine.runs.output(own).expect("its output");
    assert_eq!(said, "it does not compile\n");
    machine.go("behind");
    machine.ended(behind);
}

#[test]
fn a_run_alone_waits_for_each_place_and_holds_each() {
    let machine = Machine::new();
    machine.add_of_two(machine.apart("first"));
    machine.started("first");
    let alone = What {
        alone: true,
        ..machine.apart("alone")
    };
    let alone = machine.add_of_two(alone);
    let behind = machine.add_of_two(machine.apart("behind"));
    machine.go("first");
    machine.started("alone");
    assert_eq!(machine.state(behind), State::Waiting);
    machine.go("alone");
    machine.started("behind");
    machine.go("behind");
    machine.ended(alone);
    machine.ended(behind);
    assert_eq!(
        machine.journal(),
        [
            "first starts",
            "first ends",
            "alone starts",
            "alone ends",
            "behind starts",
            "behind ends"
        ]
    );
}

/// Breaks: let two that hold one name go side by side, in one lane or in two; or hold back one that holds another.
#[test]
fn a_run_waits_for_the_one_that_holds_the_same_name() {
    let machine = Machine::new();
    let holding = |name: &str, held: &str| What {
        held: Some(held.parse().expect("a name")),
        ..machine.apart(name)
    };
    let first = machine.add_of_two(holding("first", "port-1"));
    machine.started("first");
    let second = machine.add_of_two(holding("second", "port-1"));
    let short = machine.add_of_two(What {
        lane: Lane::Short,
        ..holding("short", "port-1")
    });
    let other = machine.add_of_two(holding("other", "port-2"));
    machine.started("other");
    assert_eq!(
        [second, short].map(|id| machine.state(id)),
        [State::Waiting, State::Waiting]
    );
    machine.go("other");
    machine.ended(other);
    machine.go("first");
    // Either of the two that wait may take the name next.
    thread::scope(|scope| {
        for name in ["second", "short"] {
            let machine = &machine;
            scope.spawn(move || {
                machine.started(name);
                machine.go(name);
            });
        }
    });
    for id in [first, second, short] {
        machine.ended(id);
    }
    let held = machine.journal();
    let held: Vec<&str> = held
        .iter()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| *name != "other")
        .collect();
    assert_eq!(held.len(), 6, "{held:?}");
    assert!(held.chunks(2).all(|pair| pair[0] == pair[1]), "{held:?}");
}

/// Breaks: have a run that waits for a name take the free place of its lane, as its holder goes on in the other one; or have a run
/// of the short lane wait for one of the main lane that only waits.
#[test]
fn a_run_that_waits_for_a_name_stands_in_nobody_s_way() {
    let machine = Machine::new();
    let of = |name: &str, lane: Lane, held: Option<&str>| What {
        lane,
        held: held.map(|held| held.parse().expect("a name")),
        ..machine.apart(name)
    };
    let holder = machine.add_of_two(of("holder", Lane::Short, Some("port-1")));
    machine.started("holder");
    let one = machine.add_of_two(of("one", Lane::Main, None));
    machine.started("one");
    let waits = machine.add_of_two(of("waits", Lane::Main, Some("port-1")));
    let two = machine.add_of_two(of("two", Lane::Main, None));
    machine.started("two");
    assert_eq!(machine.state(waits), State::Waiting);
    machine.go("holder");
    machine.ended(holder);
    // Both places of the main lane are taken, so nobody holds the name.
    let short = machine.add_of_two(of("short", Lane::Short, Some("port-1")));
    machine.started("short");
    assert_eq!(machine.state(waits), State::Waiting);
    for (name, id) in [("short", short), ("one", one), ("two", two)] {
        machine.go(name);
        machine.ended(id);
    }
    machine.started("waits");
    machine.go("waits");
    machine.ended(waits);
}

#[test]
fn what_a_killed_run_started_keeps_its_place() {
    let machine = Machine::new();
    let killed = machine.add_of_two(machine.apart("killed"));
    machine.started("killed");
    machine.kill(killed);
    assert_eq!(machine.ended(killed), State::Died { building: true });
    let second = machine.add_of_two(machine.apart("second"));
    machine.started("second");
    let third = machine.add_of_two(machine.apart("third"));
    machine.go("killed");
    machine.started("third");
    assert_eq!(
        [second, third].map(|id| machine.place(id)),
        [Some(2), Some(1)]
    );
    machine.go("second");
    machine.go("third");
    machine.ended(second);
    machine.ended(third);
}

/// Breaks: leave out the last number given, and the last run is not found; take an empty order for no runs, and none is; or
/// name a record that holds no run, or not the one that did not open, among those that the next look may read.
#[test]
fn only_the_runs_asked_for_are_read() {
    let machine = Machine::new();
    let ids = [(); 3].map(|()| machine.add(machine.what(&["true"])));
    for id in ids {
        machine.ended(id);
    }
    let [first, second, third] = ids;
    let only = |from| {
        let read = machine
            .runs
            .only(from, |id| id != second)
            .expect("the runs");
        read.iter().map(|seen| seen.entry.id).collect::<Vec<_>>()
    };
    assert_eq!(
        [only(0), only(second), only(third + 1)],
        [vec![first, third], vec![third], vec![]]
    );
    let record = machine.path(&format!("runs/{first}.json"));
    let unread = || machine.runs.look(0, |_| true).expect("the runs").unread;
    // What holds no run is none at the next look either.
    fs::write(&record, "{").expect("a file");
    assert!(unread().is_empty());
    fs::remove_file(&record).expect("no file");
    fs::create_dir(&record).expect("a folder");
    assert_eq!(unread(), [first].into());
    fs::remove_dir(&record).expect("no folder");
    assert_eq!(only(0), [third]);
    // Whoever gives a number empties the file before they write the next.
    fs::write(machine.path("runs/order"), "").expect("a file");
    assert_eq!([only(0), only(third + 1)], [vec![third], vec![]]);
}

/// Breaks: keep no run in `Runs::queued` that is over, and each look reads every run there was; leave out the row that a run
/// is for; or tell of a run that names no task.
#[test]
fn a_look_for_a_member_s_runs_reads_one_that_is_over_once() {
    let machine = Machine::new();
    let ended = machine.add(machine.what(&["true"]));
    machine.ended(ended);
    let task: TaskId = "T-0001".parse().expect("a task");
    let going = machine.add(What {
        task: Some(task.clone()),
        row: Some("Menu".to_owned()),
        ..machine.talking("going")
    });
    machine.started("going");
    // It waits behind that one, for no task.
    machine.add(machine.what(&["true"]));
    let menu = BTreeSet::from([(task, Some("Menu".to_owned()))]);
    let mut over = Over::default();
    let mut queued = |owner| {
        let each = machine.runs.queued(&mut over).expect("the runs");
        each.get(owner).cloned().unwrap_or_default()
    };
    assert_eq!(queued("Ada"), menu);
    fs::write(machine.path(&format!("runs/{ended}.json")), "no run").expect("a file");
    let ((), warned) = Warnings::during(|| {
        assert_eq!(queued("Ada"), menu);
        assert_eq!(queued("Bea"), BTreeSet::new());
        machine.go("going");
        machine.ended(going);
        assert_eq!(queued("Ada"), BTreeSet::new());
    });
    assert_eq!(warned, "");
}

/// Breaks: name every run ahead in `standing`, and each end wakes all that wait; or name the first clones, not the last.
#[test]
fn an_end_wakes_the_runs_it_may_let_go_and_no_other() {
    const PLACES: usize = 2;
    let machine = Machine::new();
    let places = NonZeroUsize::new(PLACES).expect("not zero");
    let mut waiting: VecDeque<Place> = (0..40)
        .map(|n| {
            let clone = machine.path(&format!("clone {n}"));
            let what = What {
                clone,
                ..machine.what(&["true"])
            };
            machine
                .runs
                .add(what, SystemClock.now().into())
                .expect("a place")
        })
        .collect();
    let mut looks: Vec<Over> = waiting.iter().map(|_| Over::default()).collect();
    for _ in 0..10 {
        let gone = waiting.front().expect("a run").id();
        let mut woken = 0;
        for (at, place) in waiting.iter().enumerate() {
            let over = &mut looks[usize::try_from(place.id()).expect("a number") - 1];
            match machine
                .runs
                .standing(place.entry(), places, over)
                .expect("a look")
            {
                Standing::First(_) => assert!(at < PLACES, "{at}"),
                Standing::Aside => panic!("it needs a place"),
                Standing::Behind(ahead) => {
                    assert!(at >= PLACES, "{at}");
                    woken += usize::from(ahead.iter().any(|(id, _)| *id == gone));
                }
            }
        }
        // The next in line alone.
        assert_eq!(woken, 1);
        waiting
            .pop_front()
            .into_iter()
            .for_each(|place| machine.leaves(place));
    }
}

/// Break: let a run that bars be one of several that a run waits for.
#[test]
fn a_run_waits_for_the_last_one_of_its_clone_alone() {
    let machine = Machine::new();
    let add = |clone: &str| {
        let what = What {
            clone: machine.path(clone),
            ..machine.what(&["true"])
        };
        machine
            .runs
            .add(what, SystemClock.now().into())
            .expect("a place")
    };
    let runs = ["mine", "other", "mine", "another", "mine"].map(add);
    let [.., last, _, mine] = &runs;
    let places = NonZeroUsize::new(3).expect("not zero");
    let standing = machine
        .runs
        .standing(mine.entry(), places, &mut Over::default());
    assert_eq!(
        standing.expect("a look"),
        Standing::Behind(vec![(last.id(), Lane::Main)])
    );
}

/// Break: name the last run alone in `standing`.
#[test]
fn a_further_part_hears_that_the_part_before_it_was_taken_out() {
    let machine = Machine::new();
    let add = |what| {
        machine
            .runs
            .add(what, SystemClock.now().into())
            .expect("a place")
    };
    let part = || What {
        front: Some("measurement".to_owned()),
        alone: true,
        ..machine.what(&["true"])
    };
    let longest = add(machine.what(&["true"]));
    let (first, second) = (add(part()), add(part()));
    let look = || {
        let standing = machine.runs.standing(
            second.entry(),
            NonZeroUsize::MIN,
            &mut Over::default(),
        );
        standing.expect("a look")
    };
    let behind = [longest.id(), first.id()].map(|id| (id, Lane::Main));
    assert_eq!(look(), Standing::Behind(behind.to_vec()));
    machine.leaves(first);
    assert_eq!(look(), Standing::First(1));
}

/// Breaks: settle no run at an add; settle one that goes on, or one after it; give a number below
/// it once the last one given is lost.
#[test]
fn no_look_opens_a_run_that_was_over_at_the_last_add() {
    let machine = Machine::new();
    let numbers = || {
        let seen = machine.runs.unsettled().expect("the runs");
        seen.iter().map(|seen| seen.entry.id).collect::<Vec<_>>()
    };
    let over = machine.add(machine.what(&["true"]));
    machine.ended(over);
    let going = machine.add(machine.talking("going"));
    machine.started("going");
    let after = machine.add(machine.what(&["true"]));
    assert_eq!(numbers(), [going, after]);
    // It waits for the one that goes on, in the same clone.
    machine.go("going");
    machine.ended(going);
    machine.ended(after);
    let last = machine.add(machine.what(&["true"]));
    machine.ended(last);
    assert_eq!(numbers(), [last]);
    for id in [over, going, after, last] {
        fs::remove_file(machine.path(&format!("runs/{id}.json"))).expect("its file");
    }
    fs::remove_file(machine.path("runs/order")).expect("the last number");
    let next = machine.add(machine.what(&["true"]));
    assert_eq!(next, last);
    machine.ended(next);
}

/// Break: settle a run that went alone as soon as it is over.
#[test]
fn a_run_that_went_alone_is_read_until_it_makes_no_run_a_further_part() {
    let machine = Machine::new();
    let alone = What {
        alone: true,
        ..machine.what(&["true"])
    };
    let first = machine.add(alone);
    machine.ended(first);
    let unsettled = |minutes| {
        let later = SystemClock.now() + SignedDuration::from_mins(minutes);
        machine.leaves(
            machine
                .runs
                .add(machine.what(&["true"]), later.into())
                .expect("a place"),
        );
        let seen = machine.runs.unsettled().expect("the runs");
        seen.iter().any(|seen| seen.entry.id == first)
    };
    assert!(unsettled(9));
    assert!(!unsettled(11));
}

/// Break: remember no run that is over.
#[test]
fn a_run_that_is_over_is_read_once() {
    let machine = Machine::new();
    let over = machine.add(machine.what(&["true"]));
    machine.ended(over);
    let mine = machine
        .runs
        .add(machine.what(&["true"]), SystemClock.now().into())
        .expect("a place");
    let (runs, entry) = (machine.runs.clone(), mine.entry().clone());
    let mut known = Over::default();
    let first = runs.standing(&entry, NonZeroUsize::MIN, &mut known);
    assert_eq!(first.expect("a look"), Standing::First(1));
    // Whoever opens a pipe without a writer waits for one.
    let file = format!("runs/{over}.json");
    fs::remove_file(machine.path(&file)).expect("its file");
    machine.pipe(&file);
    let (told, heard) = mpsc::channel();
    thread::spawn(move || {
        told.send(runs.standing(&entry, NonZeroUsize::MIN, &mut known))
    });
    let second = heard
        .recv_timeout(Duration::from_secs(10))
        .expect("no wait for the pipe");
    assert_eq!(second.expect("a look"), Standing::First(1));
}

#[test]
fn a_started_run_whose_file_names_no_place_has_the_first() {
    let machine = Machine::new();
    let first = machine.add_of_two(machine.apart("first"));
    machine.started("first");
    let entry = Entry {
        place: None,
        slow_server: None,
        compiled_anew: Default::default(),
        cleared: None,
        unsent: None,
        tested: None,
        tells: None,
        finds: None,
        shut: None,
        losses: 0,
        unsigned: 0,
        ..machine.runs.one(first).expect("the run").entry
    };
    let file = serde_json::to_vec(&entry).expect("a document");
    fs::write(machine.path(&format!("runs/{first}.json")), file).expect("its file");
    let second = machine.add_of_two(machine.apart("second"));
    machine.started("second");
    assert_eq!(machine.place(second), Some(2));
    machine.go("first");
    machine.go("second");
    machine.ended(first);
    machine.ended(second);
}

#[test]
fn a_run_of_the_other_lane_goes_beside_it() {
    let machine = Machine::new();
    let main = machine.add(machine.talking("main"));
    machine.started("main");
    let short = What {
        lane: Lane::Short,
        ..machine.talking("short")
    };
    let short = machine.add(short);
    machine.started("short");
    assert_eq!(
        [machine.state(main), machine.state(short)],
        [State::Running, State::Running]
    );
    machine.go("short");
    machine.go("main");
    machine.ended(main);
    machine.ended(short);
}

#[test]
fn a_run_alone_waits_for_both_lanes_and_holds_both() {
    let machine = Machine::new();
    machine.add(machine.talking("main"));
    machine.started("main");
    let short = What {
        lane: Lane::Short,
        ..machine.talking("short")
    };
    machine.add(short);
    machine.started("short");
    let alone = What {
        alone: true,
        ..machine.talking("alone")
    };
    let alone = machine.add(alone);
    let behind = What {
        lane: Lane::Short,
        ..machine.talking("behind")
    };
    let behind = machine.add(behind);
    machine.go("main");
    machine.go("short");
    machine.started("alone");
    assert_eq!(machine.state(behind), State::Waiting);
    machine.go("alone");
    machine.started("behind");
    machine.go("behind");
    machine.ended(alone);
    machine.ended(behind);
    let order = machine.journal();
    let mut before = order[..4].to_vec();
    before.sort();
    assert_eq!(
        before,
        ["main ends", "main starts", "short ends", "short starts"]
    );
    assert_eq!(
        order[4..],
        ["alone starts", "alone ends", "behind starts", "behind ends"]
    );
}

/// Breaks: let a quiet run go beside one of the other lane, wait for one that has not started, or wait for one on another
/// machine.
#[test]
fn a_quiet_run_goes_once_nothing_else_runs_here() {
    let machine = Machine::new();
    let main = machine.add(machine.talking("main"));
    machine.started("main");
    let (waits, away) = (machine.what(&["true"]), machine.what(&["true"]));
    let now = SystemClock.now().into();
    // It waits behind the one that runs.
    let _waits = machine.runs.add(waits, now).expect("a place");
    let away = What {
        lane: Lane::Away,
        ..away
    };
    let away = machine.runs.add(away, now).expect("a place");
    let mut there = away.entry().clone();
    there.started = Some(now);
    let file = machine.path(&format!("runs/{}.json", there.id));
    fs::write(file, serde_json::to_string(&there).expect("a document"))
        .expect("its file");

    let short = What {
        lane: Lane::Short,
        ..machine.apart("short")
    };
    let short = machine.runs.add(short, now).expect("a place");
    let standing = |quiet| {
        let entry = Entry {
            quiet,
            ..short.entry().clone()
        };
        let stands =
            machine
                .runs
                .standing(&entry, NonZeroUsize::MIN, &mut Over::default());
        stands.expect("a look")
    };
    assert_eq!(standing(false), Standing::First(1));
    assert_eq!(standing(true), Standing::Behind(vec![(main, Lane::Main)]));
    machine.go("main");
    machine.ended(main);
    assert_eq!(standing(true), Standing::First(1));
}

/// Breaks: count a run on another machine among those here; have a measurement here wait for it.
#[test]
fn a_run_on_another_machine_takes_no_turn_here() {
    let machine = Machine::new();
    let script = machine.path("away");
    script
        .script("#!/bin/sh\nshift 4\nexec \"$@\"\n")
        .expect("a script");
    let away = What {
        lane: Lane::Away,
        ..machine.talking("away")
    };
    let away = machine.add_with(away, &[(AWAY, &script)]);
    machine.started("away");
    let alone = What {
        alone: true,
        ..machine.talking("alone")
    };
    let alone = machine.add(alone);
    machine.started("alone");
    assert_eq!(
        [machine.state(away), machine.state(alone)],
        [State::Running, State::Running]
    );
    machine.go("alone");
    machine.go("away");
    assert_eq!(machine.ended(alone), State::Ended(End::Passed));
    assert_eq!(machine.ended(away), State::Ended(End::Passed));
}

/// Breaks: have Clippy, which this machine answers, wait for a place, there or here; count it among those that hold one; pass
/// one that it finds something in; or fail one that it does not answer, in place of sending it to the other machine.
#[test]
fn what_this_machine_says_of_clippy_waits_for_no_run() {
    let machine = Machine::new();
    let script = machine.path("away");
    script
        .script("#!/bin/sh\nshift 4\nexec \"$@\"\n")
        .expect("a script");
    let says = |name: &str, said: Option<&str>| {
        let (file, up) = (machine.path(name), machine.path("ran"));
        if let Some(said) = said {
            fs::write(&file, said).expect("a file");
        }
        let what = What {
            lane: Lane::Clippy,
            ..machine.what(&["sh", "-c", &format!("echo there >> '{}'", up.display())])
        };
        machine.add_with(what, &[(SAYS, &file), (AWAY, &script)])
    };
    let holds = [("tests", Lane::Away), ("alone", Lane::Main)].map(|(name, lane)| {
        let what = What {
            lane,
            alone: lane == Lane::Main,
            ..machine.talking(name)
        };
        let run = machine.add_with(what, &[(AWAY, &script)]);
        machine.started(name);
        run
    });
    let clean = says("clean", Some(""));
    assert_eq!(machine.ended(clean), State::Ended(End::Passed));
    let found = says("found", Some("error: unused `lamp`\n"));
    assert_eq!(machine.ended(found), State::Ended(End::Failed(Some(1))));
    assert!(machine.output(found).contains("error: unused `lamp`"));
    assert!(!machine.path("ran").exists());
    let unsaid = says("unsaid", None);
    machine.go("alone");
    machine.go("tests");
    assert_eq!(machine.ended(unsaid), State::Ended(End::Passed));
    let log = machine.output(unsaid);
    assert!(log.contains("goes to the other machine"), "{log}");
    assert!(machine.path("ran").exists());
    for run in holds {
        assert_eq!(machine.ended(run), State::Ended(End::Passed));
    }
}

/// Breaks: let two runs of a clone bar each other in `Runs::standing` there too; or leave the runs a member has going out
/// of `Parts::fair`, and the third of Ada's goes before Ben's.
#[test]
fn on_another_machine_runs_of_a_clone_go_together_and_a_free_place_goes_to_who_has_the_fewest()
 {
    let machine = Machine::new();
    let script = machine.path("away");
    script
        .script("#!/bin/sh\nshift 4\nexec \"$@\"\n")
        .expect("a script");
    let add = |owner: &str, name: &str| {
        let what = What {
            owner: owner.to_owned(),
            lane: Lane::Away,
            ..machine.talking(name)
        };
        machine.add_with(what, &[(AWAY, &script), (AWAY_PLACES, Path::new("2"))])
    };
    let [first, second] = ["first", "second"].map(|name| add("Ada", name));
    machine.started("first");
    machine.started("second");
    let third = add("Ada", "third");
    let other = add("Ben", "other");
    machine.go("first");
    machine.started("other");
    assert_eq!(machine.state(third), State::Waiting);
    machine.go("second");
    machine.started("third");
    machine.go("third");
    machine.go("other");
    for id in [first, second, third, other] {
        assert_eq!(machine.ended(id), State::Ended(End::Passed));
    }
}

/// Break: leave those that go next out of what `Standing::apart` waits for, and a run never hears that one was taken out.
#[test]
fn on_another_machine_a_run_waits_for_those_that_go_next_too() {
    let machine = Machine::new();
    let add = |owner: &str, front: Option<&str>| {
        let what = What {
            owner: owner.to_owned(),
            lane: Lane::Away,
            front: front.map(str::to_owned),
            ..machine.what(&["true"])
        };
        machine
            .runs
            .add(what, SystemClock.now().into())
            .expect("a place")
    };
    let waiting = [
        add("Ada", None),
        add("Ada", None),
        add("Ben", None),
        add("Cem", Some("logs")),
    ];
    let [ada, again, ben, front] = &waiting;
    let behind = |place: &Place, places| {
        let places = NonZeroUsize::new(places).expect("not zero");
        match machine
            .runs
            .standing(place.entry(), places, &mut Over::default())
        {
            Ok(Standing::Behind(ahead)) => {
                ahead.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(behind(ada, 1), [front.id()]);
    assert_eq!(behind(ben, 2), [front.id(), ada.id()]);
    assert_eq!(behind(again, 3), [front.id(), ada.id(), ben.id()]);
}

/// Breaks: give a place on another machine to a run whose folder there another one has, which keeps the runs of other branches
/// waiting; or hold back one of another repository, or one whose folder nobody knows yet.
#[test]
fn on_another_machine_a_run_waits_for_its_folder_without_a_place() {
    let machine = Machine::new();
    let add = |repo: &str, branch: Option<&str>| {
        let what = What {
            lane: Lane::Away,
            repo: Some(repo.parse().expect("a repository")),
            branch: branch.map(str::to_owned),
            ..machine.what(&["true"])
        };
        let place = machine.runs.add(what, SystemClock.now().into());
        place.expect("a place")
    };
    let first = add("ada/engine", Some("lights"));
    let second = add("ada/engine", Some("lights"));
    let other = add("ada/engine", Some("lamps"));
    let far = add("ada/loom", Some("lights"));
    let bare = add("ada/engine", None);
    let places = NonZeroUsize::new(4).expect("not zero");
    let goes = |place: &Place| {
        let looks = &mut Over::default();
        let standing = machine.runs.standing(place.entry(), places, looks);
        matches!(standing.expect("a look"), Standing::First(_))
    };
    assert_eq!([&first, &second].map(goes), [true, false]);
    assert_eq!([&other, &far, &bare].map(goes), [true; 3]);
    drop(first);
    assert!(goes(&second));
}

/// Breaks: let a run that nobody waits for go before one added later; or count it for its member, whose own run then waits
/// behind another member's, while it waits or once it goes; or name it among the runs that its member goes on after.
#[test]
fn on_another_machine_a_run_in_turn_goes_behind_all_others() {
    let machine = Machine::new();
    let add = |owner: &str, in_turn: Option<InTurn>| {
        let what = What {
            owner: owner.to_owned(),
            lane: Lane::Away,
            in_turn,
            ..machine.what(&["true"])
        };
        let place = machine.runs.add(what, SystemClock.now().into());
        place.expect("a place")
    };
    let turn = InTurn {
        tree: "a".repeat(40).parse().expect("a tree"),
        option: "--word".to_owned(),
        first: "0".to_owned(),
        words: vec!["1".to_owned()],
        names: Vec::new(),
        sets: Vec::new(),
    };
    let hint = add("Ada", Some(turn));
    let queued = machine.runs.queued(&mut Over::default());
    assert_eq!(queued.expect("the runs"), BTreeMap::new());
    let [ada, ben] = ["Ada", "Ben"].map(|owner| add(owner, None));
    let standing = |place: &Place, places| {
        let places = NonZeroUsize::new(places).expect("not zero");
        let looks = &mut Over::default();
        let standing = machine.runs.standing(place.entry(), places, looks);
        standing.expect("a look")
    };
    assert!(matches!(standing(&ada, 1), Standing::First(_)));
    let ahead = [ada.id(), ben.id()].map(|id| (id, Lane::Away));
    assert_eq!(standing(&hint, 2), Standing::Behind(ahead.into()));
    let turns = Parts::of(&[]).fair([hint.entry()], [ben.entry(), ada.entry()]);
    let turns: Vec<u64> = turns.into_iter().map(|entry| entry.id).collect();
    assert_eq!(turns, [ada.id(), ben.id()]);
}

/// Breaks: order the runs by their number alone, or by the runs of their member first; or let one that nobody waits for, or one
/// without a reason to go in front, go before those that have it.
#[test]
fn on_another_machine_a_few_named_tests_go_before_whole_suites() {
    let machine = Machine::new();
    let add = |what: What| {
        machine
            .runs
            .add(what, SystemClock.now().into())
            .expect("a place")
    };
    let going = add(machine.suite("Ada", false));
    let long = add(machine.suite("Ben", false));
    let short = add(machine.suite("Ada", true));
    let check = add(What {
        command: ["cargo", "check", "-p", "engine"].map(str::to_owned).into(),
        ..machine.suite("Ada", false)
    });
    let front = add(What {
        front: Some("logs".to_owned()),
        ..machine.suite("Ada", false)
    });
    let waiting = [&long, &short, &check, &front].map(Place::entry);
    let turns = Parts::of(&[]).fair([going.entry()], waiting);
    let turns: Vec<u64> = turns.into_iter().map(|entry| entry.id).collect();
    assert_eq!(turns, [&front, &short, &check, &long].map(Place::id));
}

/// Breaks: order the check of a push by its length or by the runs of its member, let it go before a run with a reason to go in
/// front, or behind one that was added before it; or count it for its member, whose own run then waits behind another member's,
/// while it waits or once it goes.
#[test]
fn on_another_machine_the_checks_of_a_push_go_before_every_run_by_hand() {
    let machine = Machine::new();
    let add = |owner: &str, is_short, push| {
        let what = What {
            push,
            ..machine.suite(owner, is_short)
        };
        let place = machine.runs.add(what, SystemClock.now().into());
        place.expect("a place")
    };
    let check = || Some(OfPush::Checks(1));
    let turns = |going: &[&Place], waiting: &[&Place]| {
        let entries = |places: &[&Place]| -> Vec<Entry> {
            places.iter().map(|place| place.entry().clone()).collect()
        };
        let (going, waiting) = (entries(going), entries(waiting));
        let turns = Parts::of(&[]).fair(&going, &waiting);
        turns.into_iter().map(|entry| entry.id).collect::<Vec<_>>()
    };
    let by_hand = add("Ada", true, None);
    let short = add("Ben", true, None);
    let long = add("Ada", false, check());
    let named = add("Ben", true, check());
    let front = What {
        front: Some("logs".to_owned()),
        ..machine.suite("Ben", false)
    };
    let front = machine.runs.add(front, SystemClock.now().into());
    let front = front.expect("a place");
    let waiting = [&by_hand, &short, &named, &long, &front];
    let order = [&front, &long, &named, &by_hand, &short].map(Place::id);
    assert_eq!(turns(&[], &waiting), order);
    // Ada has a run there and Ben none, and hers was added first.
    let order = [&long, &named, &short].map(Place::id);
    assert_eq!(turns(&[&by_hand], &[&short, &named, &long]), order);
    // Neither one that goes nor one that waits is a run of Ada's.
    let own = [&by_hand, &short].map(Place::id);
    assert_eq!(turns(&[&long], &[&by_hand, &short]), own);
    assert_eq!(turns(&[], &[&long, &by_hand, &short])[1..], own);
}

/// Break: count the check of a push among the long runs, which let three short ones go before them. The fourth one here would
/// then let a long run go first.
#[test]
fn no_short_run_waits_for_the_check_of_a_push_as_for_a_long_one() {
    let machine = Machine::new();
    let add = |is_short, push| {
        let what = What {
            push,
            ..machine.suite("Ada", is_short)
        };
        let place = machine.runs.add(what, SystemClock.now().into());
        place.expect("a place")
    };
    let check = add(false, Some(OfPush::Checks(1)));
    let short = [(); 4].map(|()| add(true, None));
    assert_eq!(
        short.each_ref().map(|place| place.entry().passes),
        [Some(0); 4]
    );
    let long = add(false, None);
    let waiting = short.iter().chain([&check, &long]).map(Place::entry);
    let turns = Parts::of(&[]).fair([], waiting);
    let turns: Vec<u64> = turns.into_iter().map(|entry| entry.id).collect();
    assert_eq!(turns, [1, 2, 3, 4, 5, 6]);
}

/// Break: put the check of a push first that waits by a program which orders it as any other run. It waits for the run by hand
/// here, which would wait for it.
#[test]
fn the_check_of_a_push_that_orders_the_runs_as_before_keeps_that_order() {
    let machine = Machine::new();
    let add = |push| {
        let what = What {
            push,
            ..machine.suite("Ada", true)
        };
        let place = machine.runs.add(what, SystemClock.now().into());
        place.expect("a place")
    };
    let (by_hand, check) = (add(None), add(Some(OfPush::Checks(1))));
    let standing = || {
        let looks = &mut Over::default();
        let standing = machine
            .runs
            .standing(by_hand.entry(), NonZeroUsize::MIN, looks);
        standing.expect("a look")
    };
    let behind = Standing::Behind(vec![(check.id(), Lane::Away)]);
    assert_eq!(standing(), behind);
    machine.writes(&Entry {
        v: 2,
        ..check.entry().clone()
    });
    assert_eq!(standing(), Standing::First(1));
}

/// Breaks: let short runs pass a long one without end; let each long one that waits go before the next short one; or count a
/// short one that was added before the long one.
#[test]
fn after_three_short_runs_one_long_one_goes() {
    let machine = Machine::new();
    let lengths = [true, false, false, true, true, true, true, true, true, true];
    let places = lengths.map(|is_short| {
        let what = machine.suite("Ada", is_short);
        machine
            .runs
            .add(what, SystemClock.now().into())
            .expect("a place")
    });
    let turns = Parts::of(&[]).fair([], places.iter().map(Place::entry));
    let turns: Vec<u64> = turns.into_iter().map(|entry| entry.id).collect();
    assert_eq!(turns, [1, 4, 5, 6, 2, 7, 8, 9, 3, 10]);
}

/// Breaks: count no short run that had its turn, count one still once a long one has gone, or one that was taken out before
/// its turn; or let a short run that waits for a long one not hear that another long one is taken out.
#[test]
fn a_long_run_that_three_short_ones_passed_goes_next() {
    let machine = Machine::new();
    let add = |is_short| {
        let what = machine.suite("Ada", is_short);
        let place = machine.runs.add(what, SystemClock.now().into());
        place.expect("a place")
    };
    let standing = |place: &Place| {
        let looks = &mut Over::default();
        let standing = machine
            .runs
            .standing(place.entry(), NonZeroUsize::MIN, looks);
        standing.expect("a look")
    };
    let behind = |places: &[&Place]| {
        let ids = places.iter().map(|place| (place.id(), Lane::Away));
        Standing::Behind(ids.collect())
    };
    let (first, second) = (add(false), add(false));
    machine.leaves(add(true));
    for _ in 0..2 {
        machine.went(add(true));
    }
    let third = add(true);
    assert_eq!(standing(&first), behind(&[&third]));
    machine.went(third);
    let next = add(true);
    assert_eq!(standing(&first), Standing::First(1));
    assert_eq!(standing(&next), behind(&[&first, &second]));
    machine.went(first);
    let last = [add(true), add(true), add(true)];
    assert_eq!(standing(&next), Standing::First(1));
    let [one, two, late] = &last;
    let turns = [&second, &next, one, two, late].map(Place::entry);
    let turns = Parts::of(&[]).fair([], turns);
    let turns: Vec<u64> = turns.into_iter().map(|entry| entry.id).collect();
    assert_eq!(turns, [&next, one, two, &second, late].map(Place::id));
}

/// Break: let the order of two runs that wait hang on which others had their turn. The long one here sleeps until the short
/// one is gone. The short one then finds the long one ahead, and both sleep for good.
#[test]
fn a_short_run_that_is_next_goes_before_the_long_one_whatever_went_meanwhile() {
    let machine = Machine::new();
    let add = |what| machine.runs.add(what, SystemClock.now().into());
    let long = add(machine.suite("Ada", false)).expect("a place");
    let lift = machine.pipe("lift");
    fs::write(machine.path("stop"), "").expect("a stop");
    let script = machine.path("short.sh");
    let says = machine.talking("short").command.remove(2);
    script
        .script(&format!("#!/bin/sh\n{says}\n"))
        .expect("a script");
    let short = machine.add_with(machine.suite("Ada", true), &[(AWAY, &script)]);
    let word = File::options().write(true).open(&lift).expect("it is held");
    for _ in 0..3 {
        let what = What {
            front: Some("logs".to_owned()),
            ..machine.suite("Ben", true)
        };
        machine.went(add(what).expect("a place"));
    }
    fs::remove_file(machine.path("stop")).expect("a lift");
    drop(word);
    machine.started("short");
    machine.go("short");
    assert_eq!(machine.ended(short), State::Ended(End::Passed));
    machine.leaves(long);
}

/// Break: let a suite that GitHub's machines give back wait as a long one. The short one then lets it go first, it waits for
/// the long one before it, and that one sleeps until the short one is gone.
#[test]
fn a_suite_that_github_gives_back_goes_before_the_long_one_that_sleeps_on_a_short_one() {
    let machine = Machine::new();
    let add = |what| {
        let place = machine.runs.add(what, SystemClock.now().into());
        place.expect("a place")
    };
    let standing = |place: &Place| {
        let looks = &mut Over::default();
        let standing = machine
            .runs
            .standing(place.entry(), NonZeroUsize::MIN, looks);
        standing.expect("a look")
    };
    let long = add(machine.suite("Ada", false));
    let full = machine.path("full");
    fs::write(&full, "").expect("a file");
    let asked = machine.talking("asked").command.remove(2);
    let again = machine.talking("again").command.remove(2);
    let script = machine.path("github.sh");
    let text = format!(
        "#!/bin/sh\nif [ -e '{}' ]; then {asked}; exit 75; fi\n{again}\n",
        full.display()
    );
    script.script(&text).expect("a script");
    let github = What {
        github: Some(Host::Linux),
        ..machine.suite("Ben", false)
    };
    let back = machine.add_with(github, &[(AWAY, &script)]);
    machine.started("asked");
    let short = add(machine.suite("Cy", true));
    let on_short = Standing::Behind(vec![(short.id(), Lane::Away)]);
    assert_eq!(
        (standing(&long), standing(&short)),
        (on_short, Standing::First(1))
    );
    fs::remove_file(&full).expect("they have room");
    machine.go("asked");
    machine.started("again");
    machine.go("again");
    assert_eq!(machine.ended(back), State::Ended(End::Passed));
    assert_eq!(standing(&short), Standing::First(1));
    machine.leaves(short);
    machine.leaves(long);
}

/// Break: read `linux` alone, and each older run that GitHub's Mac had is left out.
#[test]
fn a_run_that_a_mac_of_github_had_still_reads() {
    let machine = Machine::new();
    let what = What {
        github: Some(Host::Linux),
        ..machine.suite("Ada", false)
    };
    let id = machine
        .runs
        .add(what, SystemClock.now().into())
        .expect("a place")
        .id();
    let github = || machine.runs.one(id).expect("it reads").entry.what.github;
    assert_eq!(github(), Some(Host::Linux));
    let file = machine.path("runs").join(format!("{id}.json"));
    let text = fs::read_to_string(&file).expect("its file");
    let older = text.replace(r#""linux""#, r#""mac""#);
    assert_ne!(older, text);
    fs::write(&file, older).expect("its file");
    assert_eq!(github(), None);
}

/// Break: let a short run wait for a long one while a run waits whose process orders by number alone: that one may wait
/// for the short one.
#[test]
fn beside_a_run_of_an_earlier_version_no_short_run_lets_a_long_one_go_first() {
    let machine = Machine::new();
    let add = |is_short| {
        let what = machine.suite("Ada", is_short);
        let place = machine.runs.add(what, SystemClock.now().into());
        place.expect("a place")
    };
    let earlier = add(false);
    machine.writes(&Entry {
        v: 1,
        ..earlier.entry().clone()
    });
    let short = [add(true), add(true), add(true), add(true)];
    assert_eq!(short.map(|place| place.entry().passes), [Some(1); 4]);
    machine.leaves(earlier);
    let long = add(false);
    let short = [add(true), add(true), add(true), add(true)];
    let passes = short.map(|place| place.entry().passes);
    drop(long);
    assert_eq!(passes, [Some(1), Some(1), Some(1), Some(0)]);
}

/// Breaks: count a run that GitHub's machines have among those that take a place there; or have it wait for one.
#[test]
fn a_run_that_github_has_takes_no_place_on_another_machine() {
    let machine = Machine::new();
    let add = |github| {
        let what = What {
            lane: Lane::Away,
            github,
            ..machine.what(&["true"])
        };
        let place = machine.runs.add(what, SystemClock.now().into());
        place.expect("a place")
    };
    let standing = |place: &Place| {
        let looks = &mut Over::default();
        let standing = machine
            .runs
            .standing(place.entry(), NonZeroUsize::MIN, looks);
        standing.expect("a look")
    };
    let [shared, other] = [add(Some(Host::Linux)), add(None)];
    assert_eq!(standing(&other), Standing::First(1));
    assert_eq!(standing(&shared), Standing::Aside);
}

/// Breaks: end a run that the other machine did not take; or keep its lock, so that those behind it wait for its end.
#[test]
fn a_run_that_another_machine_does_not_take_waits_for_its_turn_here() {
    let machine = Machine::new();
    let first = machine.add(machine.talking("first"));
    machine.started("first");
    let (up, go) = (machine.pipe("asked.up"), machine.pipe("asked.go"));
    let full = machine.path("full");
    full.script(&format!(
        "#!/bin/sh\necho up > '{}'; read word < '{}'; exit 75\n",
        up.display(),
        go.display()
    ))
    .expect("a script");
    let back = What {
        lane: Lane::Away,
        ..machine.apart("back")
    };
    let back = machine.add_with(back, &[(AWAY, &full)]);
    machine.started("asked");
    let takes = machine.path("takes");
    takes
        .script("#!/bin/sh\nshift 4\nexec \"$@\"\n")
        .expect("a script");
    let behind = What {
        lane: Lane::Away,
        ..machine.apart("behind")
    };
    let behind = machine.add_with(behind, &[(AWAY, &takes)]);
    let lock = File::open(machine.path(&format!("runs/{back}.lock"))).expect("a lock");
    machine.go("asked");
    lock.lock_shared().expect("those behind it look again");
    machine.started("behind");
    let seen = machine.runs.one(back).expect("the run");
    assert_eq!(
        (seen.entry.what.lane, seen.state),
        (Lane::Main, State::Waiting)
    );
    machine.go("behind");
    assert_eq!(machine.ended(behind), State::Ended(End::Passed));
    machine.go("first");
    machine.started("back");
    machine.go("back");
    assert_eq!(machine.ended(back), State::Ended(End::Passed));
    machine.ended(first);
}

/// Breaks: count anew once a refused run asks again, as each newer run lets it; count on after the machine took one, whether
/// that ended or was lost with it; take an end on this machine for one there; or count while a run goes there.
#[test]
fn a_silence_lasts_from_the_last_run_that_the_machine_took() {
    let machine = Machine::new();
    let what = What {
        lane: Lane::Away,
        server: Some("an outsider's code".to_owned()),
        ..machine.what(&["true"])
    };
    let began = Timestamp::now();
    let moment = |minutes| At::from(began + SignedDuration::from_mins(minutes));
    let added = [what.clone(), what].map(|what| machine.runs.add(what, moment(0)));
    let shut = added.each_ref().map(|place| {
        let id = place.as_ref().expect("a place").entry().id;
        let mut seen = machine.runs.one(id).expect("the run");
        seen.entry.shut = Some(Shut {
            at: moment(0),
            newest: id,
            others: Vec::new(),
        });
        seen
    });
    let start = Instant::now();
    let at = |minutes: u64| start + Duration::from_secs(60 * minutes);
    let minutes = |minutes: u64| Duration::from_secs(60 * minutes);
    let with = |state: State, change: &dyn Fn(&mut Entry)| {
        let [mut first, second] = shut.clone();
        first.state = state;
        change(&mut first.entry);
        [first, second]
    };
    // A newer run has each of them ask again.
    let asks = |state| {
        with(state, &|entry| entry.shut = None).map(|mut seen| {
            seen.entry.shut = None;
            seen
        })
    };
    let ends = |lane| {
        with(State::Ended(End::Failed(Some(1))), &|entry| {
            entry.what.lane = lane;
            entry.shut = None;
            entry.ended = Some(moment(12));
        })
    };

    let mut silence = Silence::default();
    assert_eq!(silence.lasts(&shut, at(0)), Duration::ZERO);
    for (minute, state) in [(4, State::Waiting), (9, State::Running)] {
        silence.lasts(&asks(state), at(minute));
        let next = minute + 1;
        assert_eq!(silence.lasts(&shut, at(next)), minutes(next));
    }
    let goes = with(State::Running, &|entry| entry.shut = None);
    assert_eq!(silence.lasts(&goes, at(11)), Duration::ZERO);
    assert_eq!(silence.lasts(&ends(Lane::Clippy), at(12)), minutes(12));

    let ended = ends(Lane::Away);
    assert_eq!(silence.lasts(&ended, at(13)), Duration::ZERO);
    assert_eq!(silence.lasts(&ended, at(15)), minutes(2));

    let lost = with(State::Waiting, &|entry| {
        entry.losses = 1;
        let at = moment(19);
        entry.shut = entry.shut.take().map(|shut| Shut { at, ..shut });
    });
    assert_eq!(silence.lasts(&lost, at(20)), Duration::ZERO);
    assert_eq!(silence.lasts(&lost, at(23)), minutes(3));
}

/// Breaks: give the run a turn here; let it hold its clone or its place while it waits; or start it again before a run
/// was added; or let it come back as a long one, which the short ones that wait never counted.
#[test]
fn a_run_for_another_machine_alone_waits_until_that_one_may_answer() {
    let machine = Machine::new();
    for pipe in ["news.up", "news.go"] {
        machine.pipe(pipe);
    }
    let closed = machine.path("closed");
    fs::write(&closed, "").expect("a file");
    let script = machine.path("away");
    let text = format!(
        "#!/bin/sh\n[ -e '{}' ] && exit 75\nshift 4\nexec \"$@\"\n",
        closed.display()
    );
    script.script(&text).expect("a script");
    let only = |name: &str| What {
        lane: Lane::Away,
        server: Some("an outsider's code".to_owned()),
        ..machine.talking(name)
    };
    let waits = machine.add_with(only("waits"), &[(AWAY, &script)]);
    machine.started("news");
    let seen = machine.runs.one(waits).expect("the run").entry;
    assert_eq!(
        (seen.what.lane, seen.started, seen.place),
        (Lane::Away, None, None)
    );
    assert!(seen.shut.is_some());
    // Its silence counts from the first look at it, and stands still while a run goes there.
    let (mut silence, now) = (Silence::default(), Instant::now());
    let minute = Duration::from_secs(60);
    let one = |id: u64| machine.runs.one(id).expect("the run");
    let lasts = [now, now + minute].map(|at| silence.lasts(&[one(waits)], at));
    assert_eq!(lasts, [Duration::ZERO, minute]);

    // A word about nothing new asks nobody.
    machine.go("news");
    machine.started("news");
    fs::remove_file(&closed).expect("it opens");
    let new = machine.add_with(only("new"), &[(AWAY, &script)]);
    machine.started("new");
    let both = [one(waits), one(new)];
    assert_eq!(silence.lasts(&both, now + minute), Duration::ZERO);
    machine.go("news");
    machine.go("new");
    machine.started("waits");
    let seen = machine.runs.one(waits).expect("the run").entry;
    assert_eq!(seen.passes, Some(usize::MAX));
    machine.go("waits");
    assert_eq!(machine.ended(new), State::Ended(End::Passed));
    assert_eq!(machine.ended(waits), State::Ended(End::Passed));
}

/// Breaks: read the folder from its first run on, and a member's end reads every run the machine ever had; look through the
/// folder where each number has its file; or end at a number that has none, or whose file does not read.
#[test]
fn the_runs_since_a_moment_are_read_from_the_newest_back() {
    let machine = Machine::new();
    let moment =
        |hours| At::from(Timestamp::UNIX_EPOCH + SignedDuration::from_hours(hours));
    let ids = [1, 2, 3].map(|hours| {
        let place = machine.runs.add(machine.what(&["true"]), moment(hours));
        place.expect("a place").id()
    });
    let since = |hours| {
        let found = machine.runs.added_since(moment(hours)).expect("the runs");
        found.iter().map(|entry| entry.id).collect::<Vec<_>>()
    };
    assert_eq!(since(3), [ids[2]]);
    assert_eq!(since(2), [ids[2], ids[1]]);
    let folder = machine.path("runs");
    let may = |mode| {
        fs::set_permissions(&folder, Permissions::from_mode(mode)).expect("a mode")
    };
    may(0o300);
    let unlisted = since(2);
    may(0o700);
    assert_eq!(unlisted, [ids[2], ids[1]]);
    let record = |id: u64| folder.join(format!("{id}.json"));
    fs::write(record(ids[2]), "{").expect("a record");
    assert_eq!(since(1), [ids[1], ids[0]]);
    fs::remove_file(record(ids[1])).expect("a record");
    assert_eq!(since(1), [ids[0]]);
}

/// Breaks: take the oldest; one over other files; one of a longer command; one in a folder below;
/// one of some tests alone; one that nobody let end; or one from before. Or pass over another command for every test.
#[test]
fn the_last_run_of_some_words_is_the_newest_that_ended_over_the_same_files() {
    let machine = Machine::new();
    let since = |tree: &What, words, since| {
        let tree = tree.tree.as_ref().expect("a tree").as_str();
        let last = machine.runs.last_of(tree, Path::new(""), words, since);
        last.expect("the runs")
    };
    let begun = SystemClock.now().into();
    let words = |tree: &What, words| since(tree, words, begun);
    let ends = |command: &[&str]| {
        let id = machine.add(machine.what(command));
        machine.ended(id);
        id
    };
    let what = machine.what(&["true", "--all"]);
    assert_eq!(words(&what, "true --all"), None);
    ends(&["true", "--all"]);
    let passed = ends(&["true", "--all"]);
    // Each holds the words, and the last runs one test alone.
    ends(&["false", "true", "--all"]);
    ends(&["true", "--all", "--test", "one"]);
    assert_eq!(words(&what, "true --all"), Some(LastTest::Passed(passed)));
    let mut within = what.clone();
    within.folder = "sub".into();
    fs::create_dir_all(machine.clone().join("sub")).expect("a folder");
    let id = machine.add(within);
    machine.ended(id);
    assert_eq!(
        words(&what, "true --all"),
        Some(LastTest::Passed(passed)),
        "in a folder below"
    );
    let tree = what.tree.as_ref().expect("a tree").as_str();
    let last = machine
        .runs
        .last_of(tree, Path::new("sub/"), "true --all", begun);
    assert_eq!(last.expect("the runs"), Some(LastTest::Passed(id)));
    let mut some = what.clone();
    some.picked = PickedTests::of(["one".to_owned()].into(), 2);
    let id = machine.add(some);
    machine.ended(id);
    assert_eq!(
        words(&what, "true --all"),
        Some(LastTest::Passed(passed)),
        "some tests alone"
    );
    let failed = ends(&["false"]);
    assert_eq!(words(&what, "false"), Some(LastTest::Failed(failed)));
    let waits = machine.runs.add(what.clone(), SystemClock.now().into());
    let waits = waits.expect("a place");
    assert_eq!(words(&what, "true --all"), Some(LastTest::Passed(passed)));
    machine.leaves(waits);
    let later = At::from(SystemClock.now() + SignedDuration::from_hours(1));
    assert_eq!(since(&what, "true --all", later), None);

    // Nothing here is a workspace of cargo, so it fails.
    let every = ends(&["cargo", "test", "--workspace", "--no-fail-fast"]);
    assert_eq!(
        words(&what, "cargo test --workspace"),
        Some(LastTest::Failed(every))
    );
    assert_eq!(words(&what, "forge test"), None, "of another kind");
    ends(&["cargo", "test", "--workspace", "--test", "one"]);
    assert_eq!(
        words(&what, "cargo test --workspace"),
        Some(LastTest::Failed(every))
    );

    fs::write(machine.clone().join("new.txt"), "new\n").expect("a file");
    let changed = machine.what(&["true"]);
    assert_ne!(changed.tree, what.tree);
    assert_eq!(words(&changed, "true --all"), None);
}

/// Breaks: take an older run for the newest where a newer record does not read or is gone; hold a run for unknown that is
/// only being added, or for a record older than it; or stay unknown once a newer run ended.
#[test]
fn how_the_last_run_ended_is_unknown_past_a_record_that_nobody_can_read() {
    let machine = Machine::new();
    let begun = SystemClock.now().into();
    let what = machine.what(&["true"]);
    let tree = what.tree.as_ref().expect("a tree").as_str();
    let last = || {
        let last = machine.runs.last_of(tree, Path::new(""), "true", begun);
        last.expect("the runs")
    };
    let ends = || {
        let id = machine.add(what.clone());
        machine.ended(id);
        id
    };
    let record = |id: u64| machine.path(&format!("runs/{id}.json"));
    fs::write(record(ends()), "{").expect("a record");
    let passed = ends();
    assert_eq!(last(), Some(LastTest::Passed(passed)), "an older record");

    let broken = ends();
    fs::write(record(broken), "{").expect("a record");
    assert_eq!(last(), Some(LastTest::Unknown(broken)));
    let passed = ends();
    assert_eq!(last(), Some(LastTest::Passed(passed)), "a newer run");

    let gone = ends();
    fs::remove_file(record(gone)).expect("a record");
    assert_eq!(last(), Some(LastTest::Unknown(gone)), "the last number");
    machine.leaves(machine.runs.add(what.clone(), begun).expect("a place"));
    assert_eq!(last(), Some(LastTest::Unknown(gone)), "below another run");
    let passed = ends();
    assert_eq!(last(), Some(LastTest::Passed(passed)));

    let place = machine.runs.add(what.clone(), begun).expect("a place");
    fs::remove_file(record(place.id())).expect("a record");
    assert_eq!(last(), Some(LastTest::Passed(passed)), "one being added");
}

/// Breaks, each in turn: look at each number up to the one that the file gives, for the last run or for the next one's turn; or
/// count past the largest one.
#[test]
fn a_last_number_that_is_garbled_holds_nothing_up() {
    let machine = Machine::new();
    let begun = SystemClock.now().into();
    let what = machine.what(&["true"]);
    let tree = what.tree.as_ref().expect("a tree").as_str();
    let passed = machine.add(what.clone());
    machine.ended(passed);
    fs::write(machine.path("runs/order"), format!("{}\n", u64::MAX)).expect("a number");
    let last = machine.runs.last_of(tree, Path::new(""), "true", begun);
    let last = last.expect("the runs");
    assert_eq!(last, Some(LastTest::Unknown(u64::MAX - 1)));

    assert_eq!(machine.add(what.clone()), passed + 1, "the next number");
}

/// Break: begin at the first run the folder has; or begin past a run that waits, or past one added since the moment.
#[test]
fn the_runs_begin_at_the_oldest_that_is_open_or_added_since() {
    let machine = Machine::new();
    let moment =
        |hours| At::from(Timestamp::UNIX_EPOCH + SignedDuration::from_hours(hours));
    let add = |hours| machine.runs.add(machine.what(&["true"]), moment(hours));
    let ids = [1, 2, 3].map(|hours| {
        let place = add(hours).expect("a place");
        let id = place.id();
        machine.leaves(place);
        id
    });
    let open = add(4).expect("a place");
    let begins = |hours| machine.runs.begins(moment(hours)).expect("a number");
    assert_eq!(begins(5), open.id(), "the one that waits");
    assert_eq!(begins(2), ids[1]);
    assert_eq!(begins(0), ids[0]);
    machine.leaves(open);
}

/// Break: hear of runs that are added alone.
#[test]
fn a_run_for_another_machine_alone_asks_again_once_another_ended_there() {
    let machine = Machine::new();
    for pipe in ["news.up", "news.go"] {
        machine.pipe(pipe);
    }
    let closed = machine.path("closed");
    fs::write(&closed, "").expect("a file");
    let (takes, asks) = (machine.path("takes"), machine.path("asks"));
    takes
        .script("#!/bin/sh\nshift 4\nexec \"$@\"\n")
        .expect("a script");
    let text = format!(
        "#!/bin/sh\n[ -e '{}' ] && exit 75\nexit 0\n",
        closed.display()
    );
    asks.script(&text).expect("a script");
    let there = What {
        lane: Lane::Away,
        ..machine.apart("there")
    };
    let two = (AWAY_PLACES, Path::new("2"));
    let there = machine.add_with(there, &[(AWAY, &takes), two]);
    machine.started("there");
    let only = What {
        lane: Lane::Away,
        server: Some("an outsider's code".to_owned()),
        ..machine.what(&["true"])
    };
    let only = machine.add_with(only, &[(AWAY, &asks), two]);
    machine.started("news");
    fs::remove_file(&closed).expect("it opens");
    machine.go("there");
    assert_eq!(machine.ended(there), State::Ended(End::Passed));
    machine.go("news");
    assert_eq!(machine.ended(only), State::Ended(End::Passed));
}

/// Break: look for the runs there once the script has refused this one.
#[test]
fn a_run_for_another_machine_alone_hears_of_one_that_ended_there_while_it_was_refused() {
    let machine = Machine::new();
    let (up, go) = (machine.pipe("asked.up"), machine.pipe("asked.go"));
    let closed = machine.path("closed");
    fs::write(&closed, "").expect("a file");
    let (takes, asks) = (machine.path("takes"), machine.path("asks"));
    takes
        .script("#!/bin/sh\nshift 4\nexec \"$@\"\n")
        .expect("a script");
    let text = format!(
        "#!/bin/sh\n[ -e '{}' ] || exit 0\necho up > '{}'; read word < '{}'; exit 75\n",
        closed.display(),
        up.display(),
        go.display()
    );
    asks.script(&text).expect("a script");
    let there = What {
        lane: Lane::Away,
        ..machine.apart("there")
    };
    let two = (AWAY_PLACES, Path::new("2"));
    let there = machine.add_with(there, &[(AWAY, &takes), two]);
    machine.started("there");
    let only = What {
        lane: Lane::Away,
        server: Some("an outsider's code".to_owned()),
        ..machine.what(&["true"])
    };
    let only = machine.add_with(only, &[(AWAY, &asks), two]);
    machine.started("asked");
    machine.go("there");
    assert_eq!(machine.ended(there), State::Ended(End::Passed));
    fs::remove_file(&closed).expect("it opens");
    machine.go("asked");
    assert_eq!(machine.ended(only), State::Ended(End::Passed));
}

/// Break: take the other machine's no for its silence, or for a turn here.
#[test]
fn a_run_for_another_machine_alone_that_may_not_go_there_ends() {
    let machine = Machine::new();
    let never = machine.path("never");
    never.script("#!/bin/sh\nexit 77\n").expect("a script");
    let only = What {
        lane: Lane::Away,
        server: Some("an outsider's code".to_owned()),
        ..machine.what(&["true"])
    };
    for env in [&[(AWAY, never.as_path())][..], &[]] {
        let id = machine.add_with(only.clone(), env);
        let end = machine.ended(id);
        assert!(matches!(end, State::Ended(End::Unstarted(_))), "{end:?}");
        assert_eq!(
            machine.runs.one(id).expect("the run").entry.what.lane,
            Lane::Away
        );
    }
}

/// Break: keep the place the run took for the other machine.
#[test]
fn a_run_for_another_machine_starts_here_once_no_script_is_left_for_it() {
    let machine = Machine::new();
    let away = What {
        lane: Lane::Away,
        ..machine.talking("away")
    };
    let away = machine.add(away);
    let (told, heard) = mpsc::channel();
    let up = machine.path("away.up");
    thread::spawn(move || told.send(fs::read(up)));
    if heard.recv_timeout(Duration::from_secs(60)).is_err() {
        // It would keep the queue's order, which the end of this test needs too.
        machine.kill(away);
        panic!("the run never started here");
    }
    let next = machine.add(machine.talking("next"));
    machine.go("away");
    assert_eq!(machine.ended(away), State::Ended(End::Passed));
    machine.started("next");
    machine.go("next");
    assert_eq!(machine.ended(next), State::Ended(End::Passed));
}

#[test]
fn a_run_in_front_goes_before_one_that_waited_longer() {
    let machine = Machine::new();
    machine.add(machine.talking("running"));
    machine.started("running");
    let waiting = machine.add(machine.talking("waiting"));
    let front = What {
        front: Some("pin".to_owned()),
        ..machine.talking("front")
    };
    machine.add(front);
    machine.go("running");
    machine.started("front");
    assert_eq!(machine.state(waiting), State::Waiting);
    machine.go("front");
    machine.started("waiting");
    machine.go("waiting");
    machine.ended(waiting);
}

/// Breaks: put each part ahead of those that wait, and the measurement keeps the queue to its end; or put none ahead, and
/// the first part waits behind them all.
#[test]
fn the_parts_of_a_measurement_let_those_that_wait_between_them() {
    let machine = Machine::new();
    let part = |name: &str| What {
        front: Some("measurement".to_owned()),
        alone: true,
        ..machine.apart(name)
    };
    machine.add(machine.apart("running"));
    machine.started("running");
    let waits = machine.add(machine.apart("waits"));
    machine.add(part("one"));
    machine.go("running");
    machine.started("one");
    assert_eq!(machine.state(waits), State::Waiting);
    let two = machine.add(part("two"));
    machine.go("one");
    machine.started("waits");
    assert_eq!(machine.state(two), State::Waiting);
    machine.go("waits");
    machine.started("two");
    machine.go("two");
    assert_eq!(machine.ended(two), State::Ended(End::Passed));
}

/// Break: end the command alone, and what it left behind goes on beside the next run.
#[test]
fn a_run_past_its_part_ends_with_all_it_started() {
    let machine = Machine::new();
    let part = SignedDuration::from_millis(1);
    let never = machine.pipe("never");
    let script = format!("read word < '{0}' & read word < '{0}'", never.display());
    let long = machine.add(What {
        alone: true,
        part: Some(part),
        ..machine.what(&["sh", "-c", &script])
    });
    assert_eq!(machine.ended(long), State::Ended(End::Over(part)));
    let build =
        File::open(machine.path(&format!("runs/{long}.build"))).expect("its lock");
    assert!(build.try_lock().is_ok(), "something it started lives on");
}

/// Breaks: count from its start, or go on counting past a word, and one that goes on talking ends too; or end the command alone, and what it left behind
/// goes on beside the next run.
#[test]
fn a_run_that_says_nothing_for_long_ends_with_all_it_started() {
    let machine = Machine::new();
    let silence = Path::new("3s");
    let talks = machine.what(&[
        "sh",
        "-c",
        "for word in 1 2 3 4 5 6 7 8; do echo $word; sleep 0.5; done",
    ]);
    let talks = machine.add_with(talks, &[(SILENCE, silence)]);
    assert_eq!(machine.ended(talks), State::Ended(End::Passed));
    let never = machine.pipe("never");
    let script = format!(
        "echo begun; read word < '{0}' & read word < '{0}'",
        never.display()
    );
    let hangs =
        machine.add_with(machine.what(&["sh", "-c", &script]), &[(SILENCE, silence)]);
    let after = SignedDuration::from_secs(3);
    assert_eq!(machine.ended(hangs), State::Ended(End::Silent(after)));
    let build =
        File::open(machine.path(&format!("runs/{hangs}.build"))).expect("its lock");
    assert!(build.try_lock().is_ok(), "something it started lives on");
}

/// Break: end the run at its part's time whatever its script does, and one that waited for its lock ends without having
/// run.
#[test]
fn a_part_counts_no_whole_wait_at_the_lock_of_its_script() {
    let machine = Machine::new();
    let script = machine.path("script");
    let (up, go) = (machine.pipe("locked.up"), machine.pipe("locked.go"));
    let never = machine.pipe("never");
    script
        .script(&format!(
            "#!/bin/sh\n: > \"$CO_RUN_WAITS\"\necho up > '{}'; read word < '{}'\nrm \"$CO_RUN_WAITS\"\nread word < '{}'\n",
            up.display(),
            go.display(),
            never.display()
        ))
        .expect("a script");
    let part = SignedDuration::from_secs(1);
    let what = What {
        alone: true,
        part: Some(part),
        ..machine.what(&["cargo", "test"])
    };
    let run = machine.add_with(what, &[(SCRIPT, &script)]);
    machine.started("locked");
    let longer = Command::new("sleep")
        .arg("1.5")
        .status()
        .expect("a wait longer than the part");
    assert!(longer.success());
    assert_eq!(machine.state(run), State::AtLock);
    machine.go("locked");
    assert_eq!(machine.ended(run), State::Ended(End::Over(part)));
}

#[test]
fn a_killed_waiter_does_not_stop_the_one_behind_it() {
    let machine = Machine::new();
    machine.add(machine.talking("first"));
    machine.started("first");
    // It waits for the word that lifts a stop, so its process is known to have taken its place.
    let lift = machine.pipe("lift");
    fs::write(machine.path("stop"), "").expect("a stop");
    let killed = What {
        lane: Lane::Short,
        ..machine.talking("killed")
    };
    let killed = machine.add(killed);
    let word = File::options().write(true).open(&lift).expect("it waits");
    fs::remove_file(machine.path("stop")).expect("a lift");
    let behind = What {
        lane: Lane::Short,
        ..machine.talking("behind")
    };
    let behind = machine.add(behind);
    machine.kill(killed);
    assert_eq!(machine.ended(killed), State::Died { building: false });
    drop(word);
    machine.started("behind");
    machine.go("behind");
    assert_eq!(machine.ended(behind), State::Ended(End::Passed));
    machine.go("first");
}

#[test]
fn what_a_killed_run_started_still_holds_its_turn() {
    let machine = Machine::new();
    let killed = machine.add(machine.talking("killed"));
    machine.started("killed");
    machine.kill(killed);
    assert_eq!(machine.ended(killed), State::Died { building: true });
    let next = machine.add(machine.talking("next"));
    machine.go("killed");
    machine.started("next");
    machine.go("next");
    machine.ended(next);
    assert_eq!(machine.state(killed), State::Died { building: false });
    assert_eq!(
        machine.journal(),
        ["killed starts", "killed ends", "next starts", "next ends"]
    );
}

#[test]
fn a_stop_holds_a_run_until_it_is_lifted() {
    let machine = Machine::new();
    let lift = machine.pipe("lift");
    machine.add(machine.talking("first"));
    machine.started("first");
    fs::write(machine.path("stop"), "").expect("a stop");
    // A pipe in place of its log: it ends with the run, so a run that no stop holds turns this red.
    let log = machine.pipe("runs/2.log");
    let held = machine.add(machine.what(&["true"]));
    let mut said = BufReader::new(File::open(log).expect("its log")).lines();
    machine.go("first");
    assert!(said.any(|line| line.expect("a line") == HELD), "it ran");
    assert_eq!(machine.state(held), State::Waiting);
    fs::remove_file(machine.path("stop")).expect("a lift");
    fs::write(&lift, "go\n").expect("a word");
    said.for_each(drop);
    assert_eq!(machine.ended(held), State::Ended(End::Passed));
}

#[test]
fn a_script_gets_the_files_as_they_were_when_the_run_was_added() {
    let machine = Machine::new();
    let script = machine.path("script");
    script
        .script(
            "#!/bin/sh\ngit show \"$2:tested\"\nshift 4\necho \"$@\" at $CO_RUN_PLACE\n",
        )
        .expect("a script");
    machine.add(machine.talking("first"));
    machine.started("first");
    let run = machine.add_with(
        machine.what(&["cargo", "test", "two words"]),
        &[(SCRIPT, &script)],
    );
    fs::write(machine.clone().join("tested"), "edited since\n").expect("an edit");
    machine.go("first");
    assert_eq!(machine.ended(run), State::Ended(End::Passed));
    let output = machine.output(run);
    assert!(
        output.contains("as added\ncargo test two words at 1\n"),
        "{output}"
    );
}

/// Break: give the run's place before the environment it starts with.
#[test]
fn a_script_started_from_within_another_run_gets_its_own_place() {
    let machine = Machine::new();
    let script = machine.path("script");
    script
        .script("#!/bin/sh\necho at $CO_RUN_PLACE\n")
        .expect("a script");
    let outer = Path::new("9");
    let run = machine.add_with(
        machine.what(&["cargo", "test"]),
        &[(SCRIPT, &script), ("CO_RUN_PLACE", outer)],
    );
    assert_eq!(machine.ended(run), State::Ended(End::Passed));
    let output = machine.output(run);
    assert!(output.contains("at 1\n"), "{output}");
}

/// Breaks: name cargo's own path; leave out where cargo put it; keep a test's program; keep those of a build that failed; let the clone's earlier ones
/// stay; let those of a day ago stay.
#[test]
fn a_build_keeps_each_program_it_made_until_its_clone_builds_it_again_or_a_day_is_over() {
    let machine = Machine::new();
    let (clone, target) = (machine.clone(), machine.path("target"));
    fs::create_dir(clone.join("src")).expect("a folder");
    let package = "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n";
    fs::write(clone.join("Cargo.toml"), package).expect("a package");
    let build = |says: &str, how: State| {
        fs::write(clone.join("src/main.rs"), says).expect("its source");
        let what = machine.what(&["cargo", "build", "--all-targets"]);
        let run = machine.add_with(what, &[("CARGO_TARGET_DIR", &target)]);
        assert_eq!(machine.ended(run), how, "{}", machine.output(run));
        run
    };
    let says = |word: &str| format!("fn main() {{ print!(\"{word}\") }}");
    let passed = State::Ended(End::Passed);
    let programs = |run| machine.runs.programs(run).expect("a folder");

    let first = build(&says("first"), passed.clone());
    let [program] = programs(first).try_into().expect("the tool alone");
    let output = machine.output(first);
    let named = format!("\nbuilt: {}\n", program.display());
    assert!(output.contains(&named), "{output}");
    let note =
        fs::read_to_string(Settings::made_note(&program)).expect("the note of its place");
    assert_eq!(Path::new(&note), target.join("debug/tool"));
    fs::write(target.join("debug/tool"), "another run's").expect("cargo's own copy");
    let started = Command::new(&program).output().expect("it starts");
    assert_eq!(started.stdout, b"first");

    let second = build(&says("second"), passed.clone());
    assert!(programs(first).is_empty());
    let failed = build("fn main() {", State::Ended(End::Failed(Some(101))));
    assert!(programs(failed).is_empty());
    assert_eq!(programs(second).len(), 1);

    let mut entry = machine.runs.one(second).expect("the run").entry;
    entry.what.clone = PathBuf::from("/elsewhere");
    let file = machine.path(&format!("runs/{second}.json"));
    let write = |entry: &Entry| {
        fs::write(&file, serde_json::to_string(entry).expect("a document"))
            .expect("its file")
    };
    write(&entry);
    build(&says("third"), passed.clone());
    assert_eq!(programs(second).len(), 1, "another clone's");
    let ended = Timestamp::from(entry.ended.expect("its end"));
    entry.ended = Some((ended - SignedDuration::from_hours(25)).into());
    write(&entry);
    build(&says("fourth"), passed);
    assert!(programs(second).is_empty());
}

/// The oldest programs go first, one run's after another until the disk has room again, and those that a member had no time
/// to start yet stay. Breaks: let the programs stay on a full disk; remove them on one with room; remove all at once, or
/// the newest first; remove those of a run that has just ended.
#[test]
fn the_oldest_programs_go_until_the_disk_has_room() {
    let machine = Machine::new();
    let runs = [0; 4].map(|_| {
        let run = machine.add(machine.what(&["true"]));
        assert_eq!(machine.ended(run), State::Ended(End::Passed));
        let folder = machine.path(&format!("runs/{run}.programs"));
        fs::create_dir(&folder).expect("a folder");
        fs::write(folder.join("tool"), "built").expect("a program");
        run
    });
    let now = SystemClock.now();
    for (run, hours) in runs.into_iter().zip([3, 9, 6, 1]) {
        let mut entry = machine.runs.one(run).expect("the run").entry;
        entry.ended = Some((now - SignedDuration::from_hours(hours)).into());
        let file = machine.path(&format!("runs/{run}.json"));
        fs::write(file, serde_json::to_string(&entry).expect("a document"))
            .expect("its file");
    }
    let stay = || runs.map(|run| machine.runs.programs(run).expect("a folder").len());

    machine
        .runs
        .spare_programs(now.into(), || Ok(false))
        .expect("the disk");
    assert_eq!(stay(), [1, 1, 1, 1]);
    let looks = Cell::new(0);
    let short_twice = || Ok(looks.replace(looks.get() + 1) < 2);
    machine
        .runs
        .spare_programs(now.into(), short_twice)
        .expect("the disk");
    assert_eq!(stay(), [1, 0, 0, 1]);
    machine
        .runs
        .spare_programs(now.into(), || machine.runs.short_of(u64::MAX))
        .expect("the disk");
    assert_eq!(stay(), [0, 0, 0, 1]);
    assert!(!machine.runs.short_of(0).expect("the disk"));
}

/// One that died has no end, so it is over since its start. Breaks: ask for the end alone, and its programs stay on a full
/// disk; ask for no state, and those of a run that still goes on are removed under it.
#[test]
fn the_programs_of_a_run_that_died_go_and_those_of_one_that_goes_on_stay() {
    let machine = Machine::new();
    let died = machine.add(machine.talking("died"));
    machine.started("died");
    machine.kill(died);
    machine.go("died");
    machine.ended(died);
    let goes_on = machine.add(machine.talking("goes on"));
    machine.started("goes on");
    let now = SystemClock.now();
    for run in [died, goes_on] {
        let folder = machine.path(&format!("runs/{run}.programs"));
        fs::create_dir(&folder).expect("a folder");
        fs::write(folder.join("tool"), "built").expect("a program");
        let mut entry = machine.runs.one(run).expect("the run").entry;
        entry.started = Some((now - SignedDuration::from_hours(3)).into());
        let file = machine.path(&format!("runs/{run}.json"));
        fs::write(file, serde_json::to_string(&entry).expect("a document"))
            .expect("its file");
    }
    let stay = |run| machine.runs.programs(run).expect("a folder").len();

    machine
        .runs
        .spare_programs(now.into(), || Ok(true))
        .expect("the disk");
    assert_eq!([died, goes_on].map(stay), [0, 1]);
    let a_day_later = now + SignedDuration::from_hours(25);
    let next = machine
        .runs
        .add(machine.what(&["true"]), a_day_later.into())
        .expect("a place");
    drop(next);
    assert_eq!(stay(goes_on), 1);
    machine.go("goes on");
    machine.ended(goes_on);
}

/// One that wrote its end still holds its lock until its process is gone. Break: ask for the state alone, and its files go
/// under the process.
#[test]
fn the_programs_of_a_run_that_ended_stay_while_its_process_lives() {
    let machine = Machine::new();
    let now = SystemClock.now();
    let place = machine
        .runs
        .add(machine.what(&["true"]), now.into())
        .expect("a place");
    let run = place.id();
    let folder = machine.path(&format!("runs/{run}.programs"));
    fs::create_dir(&folder).expect("a folder");
    fs::write(folder.join("tool"), "built").expect("a program");
    let mut entry = machine.runs.one(run).expect("the run").entry;
    entry.ended = Some((now - SignedDuration::from_hours(3)).into());
    entry.end = Some(End::Passed);
    let file = machine.path(&format!("runs/{run}.json"));
    fs::write(file, serde_json::to_string(&entry).expect("a document"))
        .expect("its file");
    let spared = || {
        machine
            .runs
            .spare_programs(now.into(), || Ok(true))
            .expect("the disk");
        machine.runs.programs(run).expect("a folder").len()
    };

    assert_eq!(spared(), 1);
    machine.leaves(place);
    assert_eq!(spared(), 0);
}

/// A little less than what is free, in the GB of 10^9 bytes in which macOS and Docker count. Break: count 2^30 bytes for one,
/// and the disk is short of what it has.
#[test]
fn a_disk_is_short_by_the_gb_that_a_person_is_told() {
    let machine = Machine::new();
    let folder = machine.runs.folder();
    let free = folder.free_space().expect("the disk") / Bytes::GB;
    assert!(!machine.runs.short_of(free * 97 / 100).expect("the disk"));
    assert!(machine.runs.short_of(free * 2 + 1).expect("the disk"));
}

/// Breaks: take any clone without a repository for a small package; look past a path, a git or a workspace dependency.
#[test]
fn the_build_of_one_package_with_no_code_but_the_registry_s_is_short() {
    let machine = Machine::new();
    let clone = machine.clone();
    let package = "[package]\nname = \"tool\"\nversion = \"0.1.0\"\n";
    let build = ["cargo", "build"].map(str::to_owned);
    let lane = |manifest: &str| {
        fs::write(clone.join("Cargo.toml"), manifest).expect("a manifest");
        Files::of(&clone, &Home::at("/nowhere"))
            .expect("its files")
            .lane(&build)
    };
    for more in [
        "",
        "[workspace]\n",
        "[dependencies]\nserde = \"1\"\njiff = { version = \"0.2\", features = [\"serde\"] }\n",
    ] {
        assert_eq!(lane(&format!("{package}{more}")), Lane::Short, "{more}");
    }
    for more in [
        "[dependencies]\nengine = { path = \"../engine\" }\n",
        "[build-dependencies]\nengine = { git = \"https://github.com/ada/engine\" }\n",
        "[target.'cfg(unix)'.dev-dependencies]\nengine = { path = \"../engine\" }\n",
        "[dependencies]\nengine.workspace = true\n[workspace.dependencies]\nengine.path = \"../engine\"\n",
        "[workspace]\nmembers = [\"engine\"]\n",
        "[patch.crates-io]\nserde = { path = \"../serde\" }\n",
    ] {
        assert_eq!(lane(&format!("{package}{more}")), Lane::Main, "{more}");
    }
    assert_eq!(lane("[workspace]\n"), Lane::Main);

    fs::write(clone.join("Cargo.toml"), package).expect("a manifest");
    let files = Files::of(&clone, &Home::at("/nowhere")).expect("its files");
    let main = [
        "cargo build --manifest-path=../engine/Cargo.toml",
        "cargo run --example turns",
        "forge build",
    ];
    for line in main {
        let command: Vec<String> = line.split(' ').map(str::to_owned).collect();
        assert_eq!(files.lane(&command), Lane::Main, "{line}");
    }
    let ours = Files {
        repo: "ada/engine".parse().ok(),
        ..files
    };
    assert_eq!(ours.lane(&build), Lane::Main);
}

/// Break: give the copy of the index a time of its own.
#[test]
fn an_edit_as_long_as_the_old_text_counts_in_the_second_of_the_commit() {
    let machine = Machine::new();
    let clone = machine.clone();
    let engine = clone.join("engine.txt");
    // The commit and the edit fall into one second, and the look into a later one.
    let second = SystemTime::now() - Duration::from_secs(60);
    let at_that = |path: &Path| {
        let file = File::options().write(true).open(path).expect("a file");
        file.set_modified(second).expect("its time");
    };
    fs::write(&engine, "one\n").expect("a file");
    at_that(&engine);
    clone.commit_all("an engine");
    let was = Files::of(&clone, &Home::at("/nowhere"))
        .expect("its files")
        .tree;
    fs::write(&engine, "two\n").expect("the file");
    at_that(&engine);
    at_that(&clone.join(".git/index"));
    assert_ne!(
        Files::of(&clone, &Home::at("/nowhere"))
            .expect("its files")
            .tree,
        was
    );
}

/// Break: keep an example where a program of its name stands.
#[test]
fn an_example_and_a_program_of_one_name_are_both_kept() {
    let machine = Machine::new();
    let (clone, target) = (machine.clone(), machine.path("target"));
    let package = "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n";
    fs::write(clone.join("Cargo.toml"), package).expect("a package");
    for (folder, file) in [("src", "main.rs"), ("examples", "tool.rs")] {
        fs::create_dir(clone.join(folder)).expect("a folder");
        let says = format!("fn main() {{ print!(\"{folder}\") }}");
        fs::write(clone.join(folder).join(file), says).expect("its source");
    }
    let what = machine.what(&["cargo", "build", "--bins", "--examples"]);

    let run = machine.add_with(what, &[("CARGO_TARGET_DIR", &target)]);

    assert_eq!(
        machine.ended(run),
        State::Ended(End::Passed),
        "{}",
        machine.output(run)
    );
    let programs = machine.runs.programs(run).expect("a folder");
    let said = programs
        .iter()
        .map(|program| Command::new(program).output().expect("it starts").stdout);
    assert_eq!(
        said.collect::<Vec<_>>(),
        [b"examples".to_vec(), b"src".to_vec()],
        "{programs:?}"
    );
}

/// Break: name every run whose turn has come running.
#[test]
fn a_run_whose_script_waits_for_its_own_lock_is_not_called_running() {
    let machine = Machine::new();
    let script = machine.path("script");
    let talk = |name: &str| {
        let (up, go) = (
            machine.pipe(&format!("{name}.up")),
            machine.pipe(&format!("{name}.go")),
        );
        format!(
            "echo up > '{}'; read word < '{}'",
            up.display(),
            go.display()
        )
    };
    let (locked, free) = (talk("locked"), talk("free"));
    script
        .script(&format!(
            "#!/bin/sh\n: > \"$CO_RUN_WAITS\"\n{locked}\nrm \"$CO_RUN_WAITS\"\n{free}\n"
        ))
        .expect("a script");
    let run = machine.add_with(machine.what(&["cargo", "test"]), &[(SCRIPT, &script)]);
    machine.started("locked");
    let waits = machine.state(run);
    assert_eq!(waits.to_string(), "waiting at its lane's lock");
    assert!(waits.open());
    machine.go("locked");
    machine.started("free");
    assert_eq!(machine.state(run), State::Running);
    machine.go("free");
    assert_eq!(machine.ended(run), State::Ended(End::Passed));
}

#[test]
fn a_run_in_its_clone_does_not_start_on_other_files_than_were_added() {
    let machine = Machine::new();
    machine.add(machine.talking("first"));
    machine.started("first");
    let run = machine.add(machine.what(&["true"]));
    fs::write(machine.clone().join("tested"), "edited since\n").expect("an edit");
    machine.go("first");
    assert_eq!(machine.ended(run), State::Ended(End::Moved));
}

#[test]
fn an_edit_of_its_file_does_not_change_what_a_run_runs() {
    let machine = Machine::new();
    machine.add(machine.talking("first"));
    machine.started("first");
    let run = machine.add(machine.what(&["echo", "as asked"]));
    let mut entry = machine.runs.one(run).expect("the run").entry;
    entry.what.command = vec!["echo".to_owned(), "as edited".to_owned()];
    let path = machine.path(&format!("runs/{run}.json"));
    fs::write(path, serde_json::to_vec(&entry).expect("a document")).expect("an edit");
    machine.go("first");
    assert_eq!(machine.ended(run), State::Ended(End::Passed));
    let output = machine.output(run);
    assert!(
        output.contains("as asked") && !output.contains("as edited"),
        "{output}"
    );
}

#[test]
fn a_run_taken_out_ends_with_all_it_started() {
    let machine = Machine::new();
    let run = machine.add(machine.talking("run"));
    machine.started("run");
    let out = Out {
        by: "Grace".to_owned(),
        why: "answered".to_owned(),
        at: At::from(SystemClock.now()),
    };
    machine.runs.take_out(run, &out, GRACE).expect("it goes");
    let gone = State::Out {
        out: out.clone(),
        building: false,
    };
    assert_eq!(machine.ended(run), gone);
    let entry = machine.runs.one(run).expect("the run").entry;
    assert_eq!(entry.ended, Some(out.at), "its file tells when");
    let next = machine.add(machine.talking("next"));
    machine.started("next");
    machine.go("next");
    machine.ended(next);
    assert_eq!(
        machine.journal(),
        ["run starts", "next starts", "next ends"]
    );
    assert!(
        machine.runs.take_out(run, &out, GRACE).is_err(),
        "it is over"
    );
}

/// Breaks: kill the group of a run once, and on macOS a program that its command starts at that moment lives on.
#[test]
fn a_run_taken_out_leaves_no_program_it_was_starting() {
    for nth in 0..KILLS {
        let machine = Machine::new();
        let held = machine.pipe("held");
        let script = format!("exec 3> '{}'; echo up >&3; {FORKS}", held.display());
        let run = machine.add(machine.what(&["sh", "-c", &script]));
        let mut held = File::open(held).expect("the pipe");
        held.read_exact(&mut [0; 3]).expect("it starts");
        let out = Out {
            by: "Grace".to_owned(),
            why: "answered".to_owned(),
            at: At::from(SystemClock.now()),
        };
        let began = Instant::now();
        machine
            .runs
            .take_out(run, &out, Duration::from_millis(20))
            .expect("an answer");
        // The pipe ends once nobody of the group holds it.
        held.read_to_end(&mut Vec::new()).expect("its end");
        assert!(
            began.elapsed() < Duration::from_secs(40),
            "the group of kill {nth} lives on"
        );
    }
}

/// Breaks: write no end where a run finds itself taken out at its turn, or where a stop takes it out there.
#[test]
fn a_run_out_at_its_turn_writes_its_end() {
    let machine = Machine::new();
    machine.add(machine.talking("first"));
    machine.started("first");
    let [found, stopped] = [(); 2].map(|()| machine.add(machine.what(&["true"])));
    let out = Out {
        by: "Grace".to_owned(),
        why: "answered".to_owned(),
        at: At::from(SystemClock.now()),
    };
    let word = machine.path("takes_out");
    fs::write(&word, serde_json::to_string(&out).expect("a document")).expect("a word");
    // Whole at once: the run may look for it while it starts.
    let whole = machine.path("word");
    fs::copy(&word, &whole).expect("a copy");
    fs::rename(whole, machine.path(&format!("runs/{found}.out"))).expect("its word");
    machine.go("first");
    for run in [found, stopped] {
        let gone = State::Out {
            out: out.clone(),
            building: false,
        };
        assert_eq!(machine.ended(run), gone);
        let entry = machine.runs.one(run).expect("the run").entry;
        assert_eq!(entry.ended, Some(out.at), "its file tells when");
    }
}

#[test]
fn a_command_that_fails_tells_its_exit_code() {
    let machine = Machine::new();
    let run = machine.add(machine.what(&["sh", "-c", "exit 3"]));
    assert_eq!(machine.ended(run), State::Ended(End::Failed(Some(3))));
}

#[test]
fn a_script_that_may_run_nothing_now_is_no_failed_run() {
    let machine = Machine::new();
    let script = machine.path("script");
    script.script("#!/bin/sh\nexit 75\n").expect("a script");
    let refused =
        machine.add_with(machine.what(&["cargo", "test"]), &[(SCRIPT, &script)]);
    assert_eq!(machine.ended(refused), State::Ended(End::Refused));
    let failed = machine.add(machine.what(&["sh", "-c", "exit 75"]));
    assert_eq!(machine.ended(failed), State::Ended(End::Failed(Some(75))));
}

#[test]
fn a_server_that_a_killed_run_left_behind_holds_no_turn() {
    let machine = Machine::new();
    let (up, stop) = (machine.pipe("server.up"), machine.pipe("server.go"));
    let mut killed = machine.talking("killed");
    let server = format!(
        "(echo up > '{}'; read word < '{}') < /dev/null & ",
        up.display(),
        stop.display()
    );
    killed.command[2].insert_str(0, &server);
    let killed = machine.add(killed);
    machine.started("server");
    machine.started("killed");
    machine.kill(killed);
    machine.go("killed");
    let next = machine.add(machine.talking("next"));
    machine.started("next");
    machine.go("next");
    assert_eq!(machine.ended(next), State::Ended(End::Passed));
    machine.go("server");
}

#[test]
fn a_process_gone_right_after_its_turn_came_leaves_the_turn_free() {
    let machine = Machine::new();
    let gone = machine.add_with(machine.what(&["true"]), &[(ENDS, Path::new("yes"))]);
    assert_eq!(machine.ended(gone), State::Died { building: false });
    assert!(
        machine
            .runs
            .one(gone)
            .expect("the run")
            .entry
            .started
            .is_some()
    );
    let next = machine.add(machine.what(&["true"]));
    assert_eq!(machine.ended(next), State::Ended(End::Passed));
}

#[test]
fn a_hold_keeps_every_run_waiting_until_it_is_out() {
    let machine = Machine::new();
    let hold = What {
        front: Some("quiet".to_owned()),
        alone: true,
        tree: None,
        ..machine.what(&[])
    };
    let short = What {
        part: Some(SignedDuration::from_millis(1)),
        ..hold.clone()
    };
    let short = machine.add(short);
    assert_eq!(machine.ended(short), State::Ended(End::Released));
    machine.add(machine.talking("first"));
    machine.started("first");
    let hold = machine.add(hold);
    let held = machine.add(machine.talking("held"));
    machine.go("first");
    let out = Out {
        by: "Grace".to_owned(),
        why: "over".to_owned(),
        at: At::from(SystemClock.now()),
    };
    assert_eq!(machine.state(held), State::Waiting);
    machine.runs.take_out(hold, &out, GRACE).expect("it goes");
    machine.started("held");
    machine.go("held");
    machine.ended(held);
}

#[test]
fn a_run_asked_below_the_clone_s_top_starts_there() {
    let machine = Machine::new();
    let below = machine.clone().join("wheel");
    fs::create_dir(&below).expect("a folder");
    fs::write(below.join("round"), "").expect("a file");
    let folder = Files::of(&below, &Home::at("/nowhere"))
        .expect("the files")
        .folder;
    assert_eq!(folder, Path::new("wheel"));
    let run = machine.add(What {
        folder,
        ..machine.what(&["test", "-e", "round"])
    });
    assert_eq!(machine.ended(run), State::Ended(End::Passed));
}

#[test]
fn no_signal_goes_to_a_group_whose_number_another_process_has_by_now() {
    let machine = Machine::new();
    let killed = machine.add(machine.talking("killed"));
    machine.started("killed");
    machine.kill(killed);
    machine.ended(killed);
    let mut bystander = Command::new("cat");
    bystander.stdin(Stdio::piped()).process_group(0);
    let mut bystander = bystander.spawn().expect("cat starts");
    let mut entry = machine.runs.one(killed).expect("the run").entry;
    let process = entry.process.as_mut().expect("its process");
    process.pid = co_core::Pid(bystander.id() as i32);
    process.started = "Thu Jan  1 00:00:00 2026".to_owned();
    let path = machine.path(&format!("runs/{killed}.json"));
    fs::write(path, serde_json::to_vec(&entry).expect("a document")).expect("an edit");
    let out = Out {
        by: "Grace".to_owned(),
        why: "answered".to_owned(),
        at: At::from(SystemClock.now()),
    };
    assert!(
        !machine
            .runs
            .take_out(killed, &out, GRACE)
            .expect("an answer"),
        "it goes on"
    );
    drop(bystander.stdin.take());
    assert!(
        bystander.wait().expect("it ends").success(),
        "a signal ended it"
    );
    machine.go("killed");
}

/// What left the group lives on, so the group is empty and the build's lock held.
#[test]
fn a_run_taken_out_is_listed_and_can_be_taken_out_again_while_it_blocks() {
    let machine = Machine::new();
    let left = machine.leaving("left");
    let out = Out {
        by: "Grace".to_owned(),
        why: "over".to_owned(),
        at: At::from(SystemClock.now()),
    };
    for _ in 0..2 {
        assert!(
            !machine
                .runs
                .take_out(left, &out, Duration::from_millis(200))
                .expect("an answer"),
            "it goes on"
        );
        assert!(machine.state(left).open(), "it takes a place");
    }
    let next = machine.add(machine.talking("next"));
    assert_eq!(machine.state(next), State::Waiting);
    machine.go("server");
    machine.started("next");
    assert!(!machine.state(left).open(), "its place is free");
    machine.go("next");
    machine.ended(next);
}

/// Break: write how the command ended though somebody took the run out, and its place is free under what it left behind.
#[test]
fn a_run_taken_out_says_no_end_of_its_own() {
    let machine = Machine::new();
    let left = machine.leaving("left");
    let out = Out {
        by: "Grace".to_owned(),
        why: "over".to_owned(),
        at: At::from(SystemClock.now()),
    };
    // As it stands once the word is written and the command alone has heard it.
    let word = serde_json::to_string(&out).expect("a document");
    fs::write(machine.path(&format!("runs/{left}.out")), word).expect("its word");
    machine.go("left");
    assert_eq!(
        machine.ended(left),
        State::Out {
            out,
            building: true
        }
    );
    machine.go("server");
}

#[test]
fn a_run_whose_file_does_not_read_keeps_its_turn() {
    let machine = Machine::new();
    machine.add(machine.talking("first"));
    machine.started("first");
    fs::write(machine.path("runs/1.json"), "{").expect("a damage");
    let second = machine.add(machine.talking("second"));
    machine.go("first");
    machine.started("second");
    machine.go("second");
    machine.ended(second);
    assert_eq!(
        machine.journal(),
        ["first starts", "first ends", "second starts", "second ends"]
    );
}

#[test]
fn a_run_s_files_go_a_week_after_its_end_and_its_number_stays_taken() {
    let machine = Machine::new();
    let first = machine.add(What {
        picked: PickedTests::of(["one".to_owned()].into(), 2),
        ..machine.what(&["true"])
    });
    assert_eq!(machine.ended(first), State::Ended(End::Passed));
    let ended = machine
        .runs
        .one(first)
        .expect("the run")
        .entry
        .ended
        .expect("an end");
    let later =
        |hours| At::from(Timestamp::from(ended) + SignedDuration::from_hours(hours));
    let waiting = machine
        .runs
        .add(machine.what(&["true"]), later(7 * 24 - 1))
        .expect("a place");
    assert!(machine.runs.log(first).exists());
    let next = machine
        .runs
        .add(machine.what(&["true"]), later(30 * 24))
        .expect("a place");
    let mut files: Vec<String> = fs::read_dir(machine.path("runs"))
        .expect("the folder")
        .map(|file| {
            file.expect("a file")
                .file_name()
                .into_string()
                .expect("a name")
        })
        .collect();
    files.sort();
    // The one that waits keeps its files, however long.
    assert_eq!(
        files,
        [
            "2.json", "2.lock", "2.log", "3.json", "3.lock", "3.log", "order", "settled"
        ]
    );
    assert_eq!((waiting.id(), next.id()), (2, 3));
}

#[test]
fn a_lost_last_number_gives_no_number_twice() {
    let machine = Machine::new();
    let first = machine.add(machine.what(&["true"]));
    machine.ended(first);
    for damage in [&b""[..], b"\xff\xfe"] {
        fs::write(machine.path("runs/order"), damage).expect("a damage");
        let next = machine.add(machine.what(&["true"]));
        assert!(next > first, "{next}");
        assert_eq!(machine.ended(next), State::Ended(End::Passed));
    }
}

/// Break: end with the system's words alone, which name no program and no PATH.
#[test]
fn a_program_that_is_not_on_the_path_is_named_where_its_run_ends() {
    let machine = Machine::new();
    let id = machine.add(machine.what(&["a-program-nobody-has", "test"]));
    let State::Ended(End::Unstarted(why)) = machine.ended(id) else {
        panic!("not run");
    };
    assert!(
        why.starts_with("`a-program-nobody-has` is not on the daemon's PATH, "),
        "{why}"
    );
    assert!(why.contains("/usr/bin"), "{why}");
}

/// Break: tell every start that finds nothing as a program missing from the PATH.
#[test]
fn a_program_given_by_its_path_and_a_folder_that_is_gone_are_named_as_such() {
    let machine = Machine::new();
    let why = |what| {
        let id = machine.add(what);
        match machine.ended(id) {
            State::Ended(End::Unstarted(why)) => why,
            other => panic!("{other:?}"),
        }
    };
    let by_path = why(machine.what(&["/nowhere/oven", "test"]));
    assert_eq!(by_path, "`/nowhere/oven` is not there");
    let mut gone = machine.what(&["true"]);
    gone.folder = "gone".into();
    let gone = why(gone);
    assert!(gone.starts_with("the folder it runs in, "), "{gone}");
    assert!(gone.ends_with("/gone, is not there"), "{gone}");
}
