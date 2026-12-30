//! The keeper of Docker's machine, against a stand-in for `colima` and `docker` that writes down each call. Its clock
//! stands far ahead of the wall clock, so that nothing but the test moves it; an ask makes the keeper look at it.

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Command,
    CommandRunner,
    Done,
    Home,
    MANAGER,
    Refusal,
    RunError,
};
use co_docker::{
    AskExtend,
    AskHold,
    DockerRules,
    DoneRoute,
    ExtendRoute,
    Holder,
    OwnersMachine as _,
    Power,
    Wish,
};
use co_messages::{
    answer::Answer,
    doubles::Planted,
    envelope::Asking,
    messages::room::Part,
};
use co_store::roster::Change;
use co_watch::dockerkeep::{
    Coming,
    DockerDesk,
    DockerKeep,
    Keeping,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::duties::Desk;

const TASK: &str = "T-0001";
const FIRST: &str = "2100-01-01T10:00:00Z";
/// Long enough for a loaded Mac.
const SOON: Duration = Duration::from_secs(30);

/// What goes wrong, or on, in the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fault {
    /// `colima start` fails, the machine half on.
    Start,
    /// `colima stop` ends nothing.
    Stop,
    /// Nor does a forced one.
    Force,
    /// Docker answers nothing.
    Silent,
    /// `colima list` fails.
    List,
    /// `docker container inspect` fails: a container ended since it was listed.
    Inspect,
}

type OnStop = Box<dyn FnOnce() + Send>;

/// The machine, as `colima` and `docker` speak of it.
struct Mac {
    on: Mutex<bool>,
    faults: Mutex<BTreeSet<Fault>>,
    calls: Mutex<Vec<String>>,
    heard: Mutex<Sender<String>>,
    /// Runs as the containers are asked to end.
    amid: Mutex<Option<OnStop>>,
    /// The file of the holds, and what it held as the machine was started.
    file: PathBuf,
    written: Mutex<Option<Vec<u8>>>,
    /// The release of its kernel.
    kernel: Mutex<&'static str>,
}

impl Mac {
    /// The machine's folder.
    fn folder(&self) -> PathBuf {
        self.file.with_file_name(".colima").join("default")
    }

    /// What `argv` is, in a word or two; none for a question to Docker.
    fn verb(argv: &[String]) -> Option<&'static str> {
        let has = |word: &str| argv.iter().any(|arg| arg == word);
        match argv[0].as_str() {
            "colima" if has("start") => Some("start"),
            "colima" if has("--force") => Some("force"),
            "colima" if has("stop") => Some("stop"),
            "colima" => Some("list"),
            "docker" if has("run") => Some("trim"),
            "docker" if has("stop") => Some("end containers"),
            _ => None,
        }
    }

    fn on(&self) -> MutexGuard<'_, bool> {
        self.on.lock().expect("the machine")
    }

    fn fault(&self, fault: Fault) -> bool {
        self.faults.lock().expect("the faults").contains(&fault)
    }

    fn break_at(&self, faults: &[Fault]) {
        *self.faults.lock().expect("the faults") = faults.iter().copied().collect();
    }

    /// What it was told since the last look at this.
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().expect("the calls"))
    }
}

impl CommandRunner for Mac {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let argv = command.argv();
        let verb = Mac::verb(argv);
        let docker = argv[0] == "docker";
        if let Some(verb) = verb.filter(|verb| *verb != "list") {
            self.calls.lock().expect("the calls").push(verb.to_owned());
        }
        let mut said = String::new();
        let mut told = "";
        let mut code = 0;
        match verb {
            _ if docker && (!*self.on() || self.fault(Fault::Silent)) => code = 1,
            Some("start") => {
                *self.written.lock().expect("the file") = fs::read(&self.file).ok();
                *self.on() = true;
                fs::create_dir_all(self.folder()).expect("the machine's folder");
                if self.fault(Fault::Start) {
                    code = 1;
                    told = "level=info msg=\"starting colima\"\nlevel=fatal msg=\"no memory for it\"\n\n";
                }
            }
            Some("stop") => *self.on() = self.fault(Fault::Stop),
            Some("force") => *self.on() = self.fault(Fault::Force),
            Some("trim") => "/disk: 1 KiB (1024 bytes) trimmed".clone_into(&mut said),
            Some("end containers") => {
                let amid = self.amid.lock().expect("what comes meanwhile").take();
                if let Some(amid) = amid {
                    amid();
                }
            }
            _ if docker && argv.iter().any(|arg| arg == "inspect") => {
                code = i32::from(self.fault(Fault::Inspect));
                said = "[{\"Id\":\"c1\",\"Name\":\"/early\",\"State\":{\"StartedAt\":\"2100-01-01T09:00:00Z\"}},\
                         {\"Id\":\"c2\",\"Name\":\"/mine\",\"State\":{\"StartedAt\":\"2100-01-01T10:05:00Z\"}}]"
                    .to_owned();
            }
            _ if docker && argv.iter().any(|arg| arg == "info") => {
                said = format!("{}\n", self.kernel.lock().expect("the kernel"));
            }
            _ if docker => "c1\nc2\n".clone_into(&mut said),
            Some("list") if self.fault(Fault::List) => code = 1,
            _ => {
                let status = if *self.on() { "Running" } else { "Stopped" };
                said = format!("{{\"name\":\"default\",\"status\":\"{status}\"}}\n");
            }
        }
        if let Some(verb) = verb {
            // Nobody listens in a test that reads the calls alone.
            self.heard
                .lock()
                .expect("the ear")
                .send(verb.to_owned())
                .ok();
        }
        Ok(Done {
            program: argv[0].clone(),
            code: Some(code),
            signal: None,
            stdout: said.into_bytes(),
            stderr: told.into(),
        })
    }
}

/// The member that holds the machine, whose chat may work on anything by the time a hold ends.
const HOLDER: &str = "local_developer";

/// A staffed task, the machine, and a keeper over both.
struct Bench {
    desk: Desk,
    mac: Arc<Mac>,
    heard: Receiver<String>,
    home: tempfile::TempDir,
    /// None once it ended.
    keep: Option<DockerKeep>,
}

impl Bench {
    /// A keeper whose machine is off.
    fn new() -> Bench {
        Bench::with(false)
    }

    /// A keeper that finds the machine on, or off.
    fn with(on: bool) -> Bench {
        let desk = Desk::new();
        desk.at(FIRST);
        let home = tempfile::tempdir().expect("a home");
        fs::create_dir_all(home.path().join(".colima/default"))
            .expect("the machine's folder");
        let (ear, heard) = mpsc::channel();
        let mac = Arc::new(Mac {
            on: Mutex::new(on),
            faults: Mutex::default(),
            calls: Mutex::default(),
            heard: Mutex::new(ear),
            amid: Mutex::default(),
            file: home.path().join("holds.json"),
            written: Mutex::default(),
            kernel: Mutex::new("6.8.0-1"),
        });
        let keep = Some(Bench::keeper(&desk, &mac, &home));
        let bench = Bench {
            desk,
            mac,
            heard,
            home,
            keep,
        };
        bench.settle();
        bench
    }

    fn keeper(desk: &Desk, mac: &Arc<Mac>, home: &tempfile::TempDir) -> DockerKeep {
        let rules: DockerRules =
            toml::from_str("cores = 4\nmemory_gib = 8\nlongest = \"30m\"\nremind = \"5m\"\ngrace = \"5m\"")
                .expect("the rules");
        DockerKeep::start(Keeping {
            rules: rules.into(),
            runner: Arc::<Mac>::clone(mac),
            home: Home::at(home.path()),
            file: mac.file.clone(),
            store: Arc::clone(desk.store.reading()),
            sends: desk.exchanging(&[HOLDER]).sends,
            secrets: Arc::new(Planted),
            clock: Arc::clone(&desk.duties.clock),
        })
        .expect("a keeper")
    }

    /// The daemon ends: from here on its keeper saves no hold, and the file is the test's.
    fn end(&mut self) {
        let desk = self.asks();
        drop(self.keep.take());
        // Its answers end only once it has, and each ask waits for one.
        let told = Instant::now();
        while Bench::done_at(&desk, "nobody").is_ok() {
            assert!(told.elapsed() < SOON, "the keeper goes on after its stop");
        }
    }

    /// The daemon ends and starts again.
    fn restart(&mut self) {
        if self.keep.is_some() {
            self.end();
        }
        self.keep = Some(Bench::keeper(&self.desk, &self.mac, &self.home));
        self.settle();
    }

    fn keep(&self) -> &DockerKeep {
        self.keep.as_ref().expect("a daemon that runs")
    }

    fn asks(&self) -> DockerDesk {
        self.keep().desk()
    }

    /// Waits until the keeper did all that the moment asks for. It answers asks in batches: the second one is answered
    /// after it looked at the clock, at the latest amid a way off, and the third after that way.
    fn settle(&self) {
        for _ in 0..3 {
            assert_eq!(self.done("nobody"), Ok(false));
        }
    }

    /// The clock says `now`, and the keeper has looked at it.
    fn at(&self, now: &str) {
        self.desk.at(&format!("2100-01-01T{now}:00Z"));
        self.settle();
    }

    fn done(&self, name: &str) -> Result<bool, String> {
        Bench::done_at(&self.asks(), name)
    }

    fn done_at(desk: &DockerDesk, name: &str) -> Result<bool, String> {
        let task = TASK.parse().expect("a task");
        let done = Answer::<DoneRoute>::answer(desk, &asking(name), task);
        done.map_err(|refused| refused.to_string())
    }

    fn extend(&self, name: &str) -> Result<Timestamp, String> {
        let ask = AskExtend {
            task: TASK.parse().expect("a task"),
            span: None,
        };
        let longer = Answer::<ExtendRoute>::answer(&self.asks(), &asking(name), ask);
        longer.map_err(|refused| refused.to_string())
    }

    /// `name` holds the machine for the longest time; the moment its hold ends.
    fn hold(&self, name: &str) -> Result<Timestamp, String> {
        let held = self
            .asks()
            .hold(name.parse().expect("a name"), ask("the test"))
            .and_then(Coming::wait);
        self.settle();
        held.map(|held| held.until)
            .map_err(|refused| refused.to_string())
    }

    fn power(&self) -> Power {
        self.asks().stands().power
    }

    /// Somebody starts the machine by hand at `now`, and the keeper has seen it.
    fn started_by_hand(&self, now: &str) {
        *self.mac.on() = true;
        self.desk.at(&format!("2100-01-01T{now}:00Z"));
        while self.heard.try_recv().is_ok() {}
        fs::create_dir_all(self.mac.folder()).expect("the machine's folder");
        fs::write(self.mac.folder().join("docker.sock"), "").expect("the socket");
        self.hears("list");
        self.settle();
    }

    /// Waits for the call `verb`.
    fn hears(&self, verb: &str) {
        while self.heard.recv_timeout(SOON).expect("the call") != verb {}
    }

    /// The texts `member` has not read.
    fn told(&self, member: &str) -> Vec<String> {
        let room = &self.desk.duties.sends.room;
        room.read(|mailroom| {
            mailroom
                .inbox(member)
                .unread()
                .map(|sent| sent.text.clone())
                .collect()
        })
    }
}

fn asking(name: &str) -> Asking {
    Asking {
        name: name.parse().expect("a name"),
        member: format!("local_{name}").parse().expect("a session"),
        session: format!("local_{name}").parse().expect("a session"),
    }
}

fn ask(because: &str) -> AskHold {
    AskHold {
        task: TASK.parse().expect("a task"),
        because: because.to_owned().try_into().expect("a reason"),
        span: None,
    }
}

fn moment(time: &str) -> Timestamp {
    format!("2100-01-01T{time}:00Z").parse().expect("a moment")
}

/// The calls of a whole way off.
const OFF: [&str; 3] = ["end containers", "trim", "stop"];

/// Breaks: end a hold only on `done`; keep the first end after it was moved; or stop the machine before its
/// containers.
#[test]
fn a_machine_whose_holder_never_comes_back_goes_off() {
    let bench = Bench::new();
    assert_eq!(bench.hold("dry-developer"), Ok(moment("10:30")));
    assert_eq!(
        (bench.power(), bench.mac.calls()),
        (Power::On, vec!["start".to_owned()])
    );
    bench.at("10:20");
    assert_eq!(bench.extend("dry-developer"), Ok(moment("10:50")));
    for still in ["10:36", "10:54"] {
        bench.at(still);
        assert_eq!(
            (bench.power(), bench.mac.calls()),
            (Power::On, vec![]),
            "{still}"
        );
    }
    bench.at("10:55");
    assert_eq!(
        (bench.power(), bench.mac.calls()),
        (Power::Off, OFF.map(str::to_owned).to_vec())
    );
}

/// Break: ask only the containers to end that `inspect` described, and a database is cut off as it writes.
#[test]
fn the_others_are_asked_to_end_though_one_container_is_gone() {
    let bench = Bench::new();
    bench.mac.break_at(&[Fault::Inspect]);
    assert_eq!(bench.hold("dry-developer"), Ok(moment("10:30")));
    assert_eq!(bench.mac.calls(), ["start"]);
    bench.at("10:35");
    assert_eq!(bench.mac.calls(), OFF);
}

/// Breaks: tell of Docker as its machine starts; go on telling of it while its containers end; or once somebody else
/// has stopped the machine.
#[test]
fn docker_is_told_of_from_its_answer_to_a_hold_until_the_machine_goes_off() {
    let bench = Bench::new();
    let heard = bench.keep().heard();
    bench.mac.break_at(&[Fault::Silent]);
    bench
        .hold("dry-developer")
        .expect_err("a Docker that says nothing");
    assert!(!heard.answers(), "on, and silent");

    bench.mac.break_at(&[]);
    bench.hold("dry-developer").expect("a hold");
    assert!(heard.answers());
    heard.news().expect("a bell").wait().expect("its ring");

    let (tell, told) = mpsc::channel();
    let amid = heard.clone();
    *bench.mac.amid.lock().expect("what comes meanwhile") = Some(Box::new(move || {
        tell.send(amid.answers()).expect("the test listens")
    }));
    bench.at("10:35");
    assert_eq!(told.recv_timeout(SOON), Ok(false), "its containers end");
    assert_eq!((bench.power(), heard.answers()), (Power::Off, false));

    bench.hold("dry-developer").expect("a hold");
    assert!(heard.answers());
    while bench.heard.try_recv().is_ok() {}
    *bench.mac.on() = false;
    fs::write(bench.mac.folder().join("stopped"), "").expect("the folder changes");
    bench.hears("list");
    bench.settle();
    assert_eq!(
        (bench.power(), heard.answers()),
        (Power::Off, false),
        "stopped by hand"
    );
}

/// Breaks: tell of Docker at a hold alone; or, as the daemon starts, of one that says nothing or that nobody holds.
#[test]
fn a_daemon_that_starts_amid_a_hold_tells_of_docker() {
    let mut bench = Bench::with(true);
    assert!(!bench.keep().heard().answers(), "nobody holds it");
    bench.hold("dry-developer").expect("a hold");
    bench.restart();
    let heard = bench.keep().heard();
    assert!(heard.answers());
    heard.news().expect("a bell").wait().expect("its ring");

    bench.mac.break_at(&[Fault::Silent]);
    bench.restart();
    assert!(!bench.keep().heard().answers(), "it says nothing");
}

/// Break: go by the first hold that ends.
#[test]
fn it_stays_on_for_the_last_of_two_holders() {
    let bench = Bench::new();
    bench.hold("dry-developer").expect("a hold");
    bench.at("10:20");
    bench.hold("dry-peer").expect("a hold");
    bench.at("10:54");
    assert_eq!(bench.power(), Power::On);
    assert_eq!(bench.done("dry-peer"), Ok(false), "its hold has ended");
    bench.at("10:55");
    assert_eq!(bench.power(), Power::Off);
}

/// Breaks: keep the holds, or the time since which nobody holds it, in memory alone; or write the hold only once the
/// machine is on.
#[test]
fn a_daemon_that_starts_again_goes_on_with_the_holds() {
    let mut bench = Bench::new();
    bench.hold("dry-developer").expect("a hold");
    bench.restart();
    assert_eq!(bench.asks().stands().holds.len(), 1);
    bench.at("10:32");
    bench.restart();
    bench.at("10:35");
    assert_eq!(bench.power(), Power::Off);

    // The file as it stood when the daemon ended amid the start.
    bench.end();
    let amid = bench.mac.written.lock().expect("the file").take();
    fs::write(&bench.mac.file, amid.expect("a file before the start")).expect("the file");
    *bench.mac.on() = true;
    bench.desk.at("2100-01-01T10:10:00Z");
    bench.restart();
    let stands = bench.asks().stands();
    assert_eq!((stands.power, stands.holds.len()), (Power::On, 1));
}

/// Breaks: look at what co started alone; or once, as the daemon starts.
#[test]
fn a_machine_that_somebody_else_started_goes_off_after_the_grace() {
    let bench = Bench::with(true);
    assert_eq!(bench.asks().stands().off_at, Some(moment("10:05")));
    bench.at("10:05");
    assert_eq!(bench.power(), Power::Off);

    bench.started_by_hand("11:00");
    assert_eq!(bench.asks().stands().off_at, Some(moment("11:05")));
    bench.at("11:05");
    assert_eq!(bench.power(), Power::Off);
}

/// Breaks: follow the machine's folder once, as the keeper starts; or that folder alone.
#[test]
fn a_machine_whose_folder_came_later_is_seen_too() {
    let mut bench = Bench::new();
    fs::remove_dir_all(bench.home.path().join(".colima")).expect("no folder yet");
    bench.restart();
    bench.hold("dry-developer").expect("a hold");
    bench.at("10:35");
    assert_eq!(bench.power(), Power::Off);
    bench.started_by_hand("11:00");
    assert_eq!(bench.asks().stands().off_at, Some(moment("11:05")));
    bench.at("11:05");
    assert_eq!(bench.power(), Power::Off);

    // `colima delete` takes the folder away.
    while bench.heard.try_recv().is_ok() {}
    fs::remove_dir_all(bench.mac.folder()).expect("the folder goes");
    bench.hears("list");
    bench.settle();
    bench.started_by_hand("12:00");
    assert_eq!(bench.asks().stands().off_at, Some(moment("12:05")));
}

/// Breaks: make the keeper stand still under the owner's stop of all work; or start the machine under it.
#[test]
fn under_the_owner_s_stop_it_starts_for_nobody_and_still_goes_off() {
    let bench = Bench::new();
    bench.hold("dry-developer").expect("a hold");
    let at: At = moment("10:01").into();
    let (entry, words) = ("u-1".into(), "stop all".into());
    bench.desk.roster(
        Change::Held {
            at,
            entry,
            words,
            except: Default::default(),
        },
        "staff hold",
    );
    assert!(
        bench
            .hold("dry-peer")
            .expect_err("a refusal")
            .contains("all work is stopped")
    );
    assert!(
        bench
            .extend("dry-developer")
            .expect_err("a refusal")
            .contains("all work is stopped")
    );
    bench.at("10:35");
    assert_eq!(bench.power(), Power::Off);
}

/// Break: leave what it is given out until the first look.
#[test]
fn what_it_is_given_is_known_before_the_first_look() {
    let bench = Bench::new();
    let unseen = bench.mac.on();
    let next = Bench::keeper(&bench.desk, &bench.mac, &bench.home);
    let given = next.desk().stands().given;
    drop(unseen);
    assert_eq!((given.cores, given.memory_gib), (4, 8));
    assert_eq!(given.longest, SignedDuration::from_mins(30));
}

/// Breaks: refuse the owner under the owner's own stop; keep a start that failed from the page, or tell all that
/// `colima` wrote of it; or tell the page nothing of a change.
#[test]
fn the_owner_holds_it_and_reads_what_became_of_it() {
    let bench = Bench::new();
    let room = &bench.desk.duties.sends.room;
    let wish = |wish: Wish| {
        bench.asks().wish(wish).expect("the keeper hears it");
        bench.settle();
        bench.asks().stands()
    };
    let at: At = moment("10:00").into();
    let (entry, words) = ("u-1".into(), "stop all".into());
    bench.desk.roster(
        Change::Held {
            at,
            entry,
            words,
            except: Default::default(),
        },
        "staff hold",
    );

    bench.mac.break_at(&[Fault::Start]);
    let failed = wish(Wish::Hold);
    assert_eq!((failed.power, failed.holds), (Power::Off, vec![]));
    let why = failed.refused.expect("a reason");
    assert!(
        why.contains("Docker didn't start") && why.contains("no memory for it"),
        "{why}"
    );
    assert!(!why.contains("starting colima"), "{why}");

    bench.mac.break_at(&[]);
    let moves = room.moves(Part::Disk);
    let held = wish(Wish::Hold);
    assert!(room.moves(Part::Disk) > moves);
    assert_eq!((held.power, held.refused), (Power::On, None));
    let holds: Vec<(Holder, Timestamp)> = held
        .holds
        .into_iter()
        .map(|hold| (hold.holder, hold.until))
        .collect();
    assert_eq!(holds, [(Holder::Owner, moment("10:30"))]);
    let moves = room.moves(Part::Disk);
    bench.settle();
    assert_eq!(room.moves(Part::Disk), moves, "nothing changed");

    bench.at("10:20");
    assert_eq!(wish(Wish::Hold).holds[0].until, moment("10:50"));
    let done = wish(Wish::Done);
    assert_eq!((done.holds, done.off_at), (vec![], Some(moment("10:25"))));
    bench.at("10:25");
    assert_eq!(bench.power(), Power::Off);
}

/// Break: keep a wish's failure once the machine runs for somebody else.
#[test]
fn a_wish_that_failed_is_told_until_the_machine_runs() {
    let bench = Bench::new();
    bench.mac.break_at(&[Fault::Start]);
    bench.asks().wish(Wish::Hold).expect("the keeper hears it");
    bench.settle();
    assert!(bench.asks().stands().refused.is_some());

    bench.mac.break_at(&[]);
    bench.hold("dry-developer").expect("a hold");
    let stands = bench.asks().stands();
    assert_eq!((stands.power, stands.refused), (Power::On, None));
}

/// Break: give up after the first stop; or tell the manager at each try.
#[test]
fn a_stop_that_ends_nothing_is_forced_and_then_told_once() {
    let bench = Bench::new();
    bench.hold("dry-developer").expect("a hold");
    bench.mac.calls();
    bench.mac.break_at(&[Fault::Stop]);
    bench.at("10:35");
    let forced = ["end containers", "trim", "stop", "force"].map(str::to_owned);
    assert_eq!(
        (bench.power(), bench.mac.calls()),
        (Power::Off, forced.to_vec())
    );

    bench.hold("dry-developer").expect("a hold");
    bench.mac.break_at(&[Fault::Stop, Fault::Force]);
    for now in ["11:10", "11:12", "11:15"] {
        bench.at(now);
        assert_eq!(bench.power(), Power::On);
    }
    let forced = bench
        .mac
        .calls()
        .iter()
        .filter(|call| *call == "force")
        .count();
    assert_eq!(forced, 2, "at 11:10 and five minutes later");
    let failed = bench.told("local_manager");
    let failed = failed
        .iter()
        .filter(|text| text.contains("did not go off"))
        .count();
    assert_eq!(failed, 1, "{MANAGER} hears of it once");
}

/// Break: drop the hold alone, and the half-started machine runs on.
#[test]
fn a_start_that_fails_leaves_no_hold_and_no_machine() {
    let bench = Bench::new();
    bench.mac.break_at(&[Fault::Start]);
    assert!(bench.hold("dry-developer").is_err());
    bench.settle();
    let stands = bench.asks().stands();
    assert_eq!((stands.power, stands.holds), (Power::Off, vec![]));
    assert_eq!(bench.mac.calls(), ["start", "stop"]);
}

/// Break: go by the last look, and who asks is refused until the grace has passed.
#[test]
fn a_hold_starts_a_machine_that_is_off_whatever_the_last_look_said() {
    let mut bench = Bench::new();
    bench.mac.break_at(&[Fault::List]);
    bench.restart();
    assert_eq!(bench.power(), Power::Unknown);
    bench.mac.break_at(&[]);
    assert_eq!(bench.hold("dry-developer"), Ok(moment("10:30")));
    assert_eq!(bench.mac.calls(), ["start"]);

    // It goes off while it is held, and nothing tells the keeper.
    *bench.mac.on() = false;
    assert_eq!(bench.power(), Power::On);
    assert_eq!(bench.hold("dry-peer"), Ok(moment("10:30")));
    assert_eq!(bench.mac.calls(), ["start"]);
}

/// Breaks: take Docker's silence for a machine that is off; or let a second `hold` that it does not answer end the
/// first, or be told that it did.
#[test]
fn a_machine_whose_docker_is_silent_is_held_and_stopped_all_the_same() {
    let bench = Bench::new();
    bench.hold("dry-developer").expect("a hold");
    bench.mac.break_at(&[Fault::Silent]);
    let refused = |name| bench.hold(name).expect_err("Docker is silent");
    assert!(refused("dry-developer").contains("your hold stands until 10:30 UTC"));
    assert!(refused("dry-peer").contains("your hold is gone"));
    assert_eq!(bench.asks().stands().holds.len(), 1);
    bench.at("10:35");
    assert_eq!(bench.power(), Power::Off);
}

/// Breaks: read the holds only as the way off begins; or not say that the containers were stopped; or make a look wait
/// for the stop.
#[test]
fn a_hold_taken_while_it_goes_off_keeps_it_on() {
    let bench = Bench::new();
    bench.hold("dry-developer").expect("a hold");
    bench.mac.calls();
    let (coming, came) = mpsc::channel();
    let asks = bench.asks();
    *bench.mac.amid.lock().expect("what comes meanwhile") = Some(Box::new(move || {
        let looked = asks.stands().power;
        let held = asks.hold("dry-peer".parse().expect("a name"), ask("a late test"));
        coming.send((looked, held)).expect("the test listens");
    }));
    bench.at("10:35");
    let (looked, held) = came.recv_timeout(SOON).expect("the ask");
    let held = held.and_then(Coming::wait).expect("a hold");
    bench.settle();
    assert_eq!((looked, held.stopped), (Power::Stopping, true));
    assert_eq!(
        (bench.power(), bench.mac.calls()),
        (
            Power::On,
            vec!["end containers".to_owned(), "trim".to_owned()]
        )
    );
}

/// Breaks: remind at every look; remind a lead, who can't extend it, or nobody while it is not known who works on what; leave out
/// a line to type; or name a container that ran before the hold.
#[test]
fn the_holder_is_reminded_once_with_what_it_can_do() {
    let bench = Bench::new();
    bench.hold("dry-developer").expect("a hold");
    bench.at("10:24");
    assert_eq!(bench.told("local_developer"), Vec::<String>::new());
    bench.at("10:25");
    bench.at("10:26");
    let told = bench.told("local_developer");
    assert_eq!(
        told,
        [format!(
            "The hold of dry-developer of Docker's machine for {TASK} ends at 10:30 UTC.\n\
             - Still working: `co docker extend {TASK}`.\n\
             - Finished: stop your containers, copy out their results and remove the ones you made, each by its name, \
             never a volume; then `co docker done {TASK}`.\n\
             - Started since your hold began, and still running: mine."
        )]
    );
}

/// Break: drop a check, and the store's every reader sees the credential, or a closed or unknown task holds the
/// machine.
#[test]
fn a_hold_names_a_task_and_no_credential() {
    let bench = Bench::new();
    let refused = |ask: AskHold| -> Refusal {
        let held = bench
            .asks()
            .hold("dry-developer".parse().expect("a name"), ask);
        held.err().expect("a refusal")
    };
    assert!(
        refused(ask("with ghp_planted"))
            .to_string()
            .contains("credential")
    );
    refused(AskHold {
        task: "T-0999".parse().expect("a task"),
        ..ask("the test")
    });
    assert_eq!(bench.mac.calls(), Vec::<String>::new());
}

/// Break: take a file that does not read for the end of the keeper, or hold on to it in silence.
#[test]
fn holds_that_do_not_read_count_as_none_and_the_manager_hears() {
    let mut bench = Bench::new();
    bench.hold("dry-developer").expect("a hold");
    bench.end();
    fs::write(&bench.mac.file, "{\"holds\": 7").expect("the file");
    bench.restart();
    let stands = bench.asks().stands();
    assert_eq!((stands.power, stands.holds.len()), (Power::On, 0));
    assert_eq!(bench.told("local_manager").len(), 1);
    bench.at("10:05");
    assert_eq!(bench.power(), Power::Off);
}

/// Breaks: count a kernel's days anew with each hold or each daemon; tell of it at every hold; or go on counting the
/// days of the one before it.
#[test]
fn a_kernel_that_stays_the_same_for_45_days_is_told_of_once() {
    let mut bench = Bench::new();
    let hold_on = |bench: &Bench, day: &str| {
        bench.desk.at(&format!("{day}T10:00:00Z"));
        bench.settle();
        bench.hold("dry-developer").expect("the machine");
        let kernel = bench.asks().stands().kernel.expect("a kernel");
        let now = format!("{day}T10:00:00Z").parse().expect("a moment");
        (
            kernel.old(now).is_some(),
            bench.told("local_team-lead").len(),
        )
    };
    assert_eq!(hold_on(&bench, "2100-01-01"), (false, 0));
    assert_eq!(hold_on(&bench, "2100-02-15"), (false, 0));
    bench.restart();
    assert_eq!(hold_on(&bench, "2100-02-16"), (true, 1));
    let told = bench.told("local_team-lead");
    assert_eq!(
        told,
        [
            "The kernel of Docker's machine is old: 6.8.0-1 for 46 days, since 2100-01-01. Nothing renews it by itself."
        ]
    );
    bench.restart();
    assert_eq!(hold_on(&bench, "2100-02-17"), (true, 1));

    *bench.mac.kernel.lock().expect("the kernel") = "6.8.0-2";
    assert_eq!(hold_on(&bench, "2100-02-18"), (false, 1));
    assert_eq!(hold_on(&bench, "2100-04-05"), (true, 2));
}
