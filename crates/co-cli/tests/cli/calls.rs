//! The daemon's door to the other machine: for whom it starts a call, and which.

use std::{
    env,
    error::Error,
    io::{
        self,
        Read as _,
        Write as _,
    },
    os::unix::net::{
        UnixListener,
        UnixStream,
    },
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::AtomicBool,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_cli::cmd::daemon::{
    calls::{
        Calls,
        REFUSED,
        Refusals,
    },
    installed::Installed,
};
use co_core::{
    Clock as _,
    Refusal,
    Sha,
    StaffLimits,
    daemon::Caller,
};
use co_fixtures::{
    Program as _,
    clock::Hands,
    settings::settings,
    tasks::TaskFolder,
};
use co_messages::{
    answer::{
        Asking,
        Identify,
    },
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        room::Room,
    },
    msg::notices::WatcherSends,
};
use co_run::{
    Relayed,
    Stays,
};
use co_store::store::Store;
use tempfile::TempDir;

/// The longest a test waits for a message.
const BOUND: Duration = Duration::from_secs(20);

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A run's own process: no session stands above it.
struct Nobody;

impl Identify for Nobody {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Err(Refusal::new("no session"))
    }
}

/// Who tells a lead of a refused sign-in, the messages below `folder` it writes to, and its staff.
fn refusals(folder: &Path) -> Outcome<(Refusals, Arc<Room>, TaskFolder)> {
    let tasks = TaskFolder::open();
    tasks.staffed();
    let store = Arc::new(Store::folder(tasks.root().to_owned()));
    let clock = Hands::at("2026-05-04T12:00:00Z".parse()?);
    let history = History {
        tasks: "9a8b7c".into(),
        log: Vec::new(),
    };
    let mailroom =
        Mailroom::start(&folder.join("messages"), &history, clock.now().into())?;
    let room = Arc::new(Room::of(mailroom));
    let refusals = Refusals {
        sends: WatcherSends {
            room: Arc::clone(&room),
            staff: Arc::clone(store.reading()) as Arc<_>,
            clock: Arc::new(clock),
            settings: settings(StaffLimits::default()),
        },
        told: AtomicBool::new(false),
    };
    Ok((refusals, room, tasks))
}

/// The door of a daemon whose `co` says its words and what it hears.
fn door() -> Outcome<TempDir> {
    // Its input is the caller's connection, both ways.
    let (folder, _) = door_of("read heard\necho \"$* $heard\" >&0\n")?;
    Ok(folder)
}

/// The door of a daemon whose `co` is `script`, and the messages it writes to.
fn door_of(script: &str) -> Outcome<(TempDir, Arc<Room>)> {
    let folder = tempfile::tempdir()?;
    let program = folder.path().join("co");
    program.script(&format!("#!/bin/sh\n{script}"))?;
    let listener = UnixListener::bind(folder.path().join("door"))?;
    let (refusals, room, tasks) = refusals(folder.path())?;
    let calls = Calls {
        refusals,
        installed: Installed {
            identify: Arc::new(Nobody),
        },
        program,
        brings: Arc::new(|co: &Sha| match co.as_str().starts_with('5') {
            true => Ok(()),
            false => Err(Stays::Shut("it is of another version".to_owned())),
        }),
    };
    thread::spawn(move || {
        // The staff's folder stands as long as the door.
        let _tasks = tasks;
        calls.serve(&listener)
    });
    Ok((folder, room))
}

/// A folder with a door in it.
trait Heard {
    /// What comes back to one that says `word` at the door.
    fn heard(&self, word: &[u8]) -> io::Result<String>;
}

impl Heard for TempDir {
    fn heard(&self, word: &[u8]) -> io::Result<String> {
        let mut stream = UnixStream::connect(self.path().join("door"))?;
        // The door may have closed before it read all.
        let _ = stream.write_all(&[word, b"the job\n"].concat());
        let mut back = String::new();
        match stream.read_to_string(&mut back) {
            Err(error) if error.kind() != io::ErrorKind::ConnectionReset => Err(error),
            _ => Ok(back),
        }
    }
}

/// Breaks: start another command; read past the word; start one for any word, or for one that names no commit.
#[test]
fn a_run_s_own_process_gets_its_call_and_no_other() -> Outcome {
    let door = door()?;
    for word in ["any\n", "job\n"] {
        assert_eq!(door.heard(word.as_bytes())?, "");
    }
    let commit = "5e".repeat(20);
    let called = format!("run call --program {commit} the job\n");
    assert_eq!(door.heard(format!("run\n{commit}").as_bytes())?, called);
    let no_commit = format!("run\n{}", "--help; true".repeat(4));
    assert_eq!(door.heard(no_commit.as_bytes())?, "");
    Ok(())
}

/// Break: say of a program that it came where it did not, or leave its caller without the reason.
#[test]
fn a_run_s_own_process_hears_whether_the_program_came() -> Outcome {
    let door = door()?;
    let asks = |commit: &str| format!("has\n{}", commit.repeat(20));
    let ends = |code: i32| [[0; 4], code.to_be_bytes()].concat();
    let came = door.heard(asks("5e").as_bytes())?;
    assert_eq!(came.as_bytes(), ends(0));
    let why = "it is of another version";
    let stays = door.heard(asks("6e").as_bytes())?;
    let length = u32::try_from(why.len())?.to_be_bytes();
    assert_eq!(
        stays.as_bytes(),
        [&length, why.as_bytes(), &ends(1)].concat()
    );
    Ok(())
}

/// Break: start a call without a look at the caller's program.
#[test]
fn another_program_gets_no_call() -> Outcome {
    let door = door()?;
    // The door knows its callers by the folder of their program, and that of these tests is its own.
    let elsewhere = tempfile::tempdir()?;
    let program = elsewhere.path().join("another");
    program.copy_of(&env::current_exe()?)?;
    let asks = Command::new(program)
        .args(["--exact", "calls::another_program", "--ignored"])
        .env(DOOR, door.path().join("door"))
        .output()?;
    let said = String::from_utf8(asks.stdout)?;
    assert!(said.contains("1 passed"), "{said}");
    Ok(())
}

/// The door that [`another_program`] asks at.
const DOOR: &str = "CO_CALLS_DOOR";

#[test]
#[ignore = "a program that is no co, which the test of the door starts"]
fn another_program() -> Outcome {
    let mut door = UnixStream::connect(env::var(DOOR)?)?;
    let mut heard = Vec::new();
    // The door may close before it read a word. A `co` that starts nonetheless reads a line, and then answers.
    let _ = door
        .write_all(format!("run\n{}\n", "5e".repeat(20)).as_bytes())
        .and_then(|()| door.read_to_end(&mut heard));
    assert_eq!(String::from_utf8_lossy(&heard), "");
    Ok(())
}

/// Breaks: tell of each refused call; keep silent about the next refusal once a call went over; tell of a machine that is
/// closed, or take its silence for a sign-in that works.
#[test]
fn a_lead_hears_once_of_a_refused_sign_in_until_a_call_goes_over() -> Outcome {
    let folder = tempfile::tempdir()?;
    let (refusals, room, _tasks) = refusals(folder.path())?;
    let next = || room.read(|mailroom| mailroom.next_id());
    for (relayed, tells) in [
        (Relayed::Closed, false),
        (Relayed::Refused, true),
        (Relayed::Refused, false),
        (Relayed::Closed, false),
        (Relayed::Refused, false),
        (Relayed::Answered, false),
        (Relayed::Refused, true),
    ] {
        let id = next();
        refusals.ended(Some(i32::from(relayed.code())));
        assert_eq!(next() != id, tells, "{relayed:?}");
        if tells {
            assert_eq!(room.logged(id).text, REFUSED);
        }
    }
    Ok(())
}

/// Break: leave the end of a call unread.
#[test]
fn the_door_tells_of_a_call_that_ends_refused() -> Outcome {
    let (door, room) =
        door_of(&format!("read heard\nexit {}\n", Relayed::Refused.code()))?;
    let first = room.read(|mailroom| mailroom.next_id());
    door.heard(format!("run\n{}", "5e".repeat(20)).as_bytes())?;
    let logged = |mailroom: &Mailroom| (mailroom.next_id() != first).then_some(());
    assert_eq!(
        room.wait(Instant::now() + BOUND, logged),
        Some(()),
        "no lead heard"
    );
    Ok(())
}

/// What `co server run --memory 40` does where `systemd-run` runs `script`: its exit code and what it prints.
fn serves_within(script: &str) -> Outcome<(Option<i32>, String)> {
    let programs = tempfile::tempdir()?;
    programs.path().join("systemd-run").script(script)?;
    let path = format!("{}:/usr/bin:/bin", programs.path().display());
    let ran = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["server", "run", "--memory", "40"])
        .env("PATH", path)
        .output()?;
    Ok((ran.status.code(), String::from_utf8(ran.stdout)?))
}

/// Breaks: run a job without a limit where the machine sets none, and one job takes the memory of all; or let the kernel's end of
/// one process end the whole run.
#[test]
fn a_run_gets_a_memory_limit_of_its_own_or_is_refused() -> Outcome {
    let none = "#!/bin/sh\necho 'Failed to connect to bus' >&2\necho 'No medium found' >&2\nexit 1\n";
    let why = "refused: a run gets no memory limit of its own: Failed to connect to bus No medium found\n";
    assert_eq!(serves_within(none)?, (Some(2), why.to_owned()));
    let sets = "#!/bin/sh\n[ \"$*\" != \"${*%true}\" ] || echo \"$*\"\n";
    let (code, within) = serves_within(sets)?;
    let limits = "-p MemoryMax=40% -p MemorySwapMax=0 -p OOMPolicy=continue ";
    assert_eq!(code, Some(0));
    assert!(
        within.contains(limits) && within.ends_with(" server run\n"),
        "{within}"
    );
    Ok(())
}
