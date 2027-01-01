//! The rehearsal in its sandbox, which macOS alone has, as it alone names a daemon's callers.

use std::{
    fs,
    net::TcpListener,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
    time::Duration,
};

use co_cli::cmd::update::duties::{
    Company,
    CopyInto as _,
    Fault,
    Handover,
    PACE,
    PROFILE,
    Pace,
    Rehearsed,
    Seats,
};
use co_core::{
    Home,
    Refusal,
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
    renamed::Renamed,
    tasks::TaskFolder,
};
use tempfile::TempDir;

use crate::ran::short_home;

/// Whether `program` with `args` passes in the sandbox of a rehearsal whose home is `home`.
fn passes(home: &Path, program: &str, args: &[&str]) -> bool {
    let owner = home.parent().expect("whose home it lies in");
    let set = [
        format!("HOME={}", home.display()),
        format!("OWNER={}", owner.display()),
        format!("CHECKOUT={}", home.display()),
        format!("PROGRAM={program}"),
        format!("MEMBER={program}"),
        "GIT=/usr/bin/git".to_owned(),
        "CORE=/usr/libexec/git-core".to_owned(),
    ];
    let mut call = Command::new("/usr/bin/sandbox-exec");
    call.args(["-p", PROFILE]);
    for one in set {
        call.args(["-D", &one]);
    }
    call.arg(program)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    call.status().expect("a sandbox").success()
}

/// Breaks: leave out one of the profile's five `deny` lines.
#[test]
fn a_program_in_the_sandbox_reaches_nothing_outside_its_home() {
    let owner = TempDir::new().expect("a home");
    let below = || TempDir::new_in(owner.path()).expect("a folder");
    let (home, outside) = (below(), below());
    let real = |folder: &TempDir| folder.path().canonicalize().expect("its path");
    let (home, outside) = (real(&home), real(&outside));
    let file = |folder: &Path| folder.join("file").display().to_string();
    let server = TcpListener::bind("127.0.0.1:0").expect("a server");
    let port = server.local_addr().expect("its address").port().to_string();
    let mut other = Command::new("/bin/sleep")
        .arg("60")
        .spawn()
        .expect("a process");
    let pid = other.id().to_string();

    let wrote = [home.as_path(), &outside]
        .map(|folder| passes(&home, "/usr/bin/touch", &[&file(folder)]));
    for folder in [home.as_path(), &outside] {
        fs::write(file(folder), "x").expect("a file");
    }
    let read = [home.as_path(), &outside]
        .map(|folder| passes(&home, "/bin/cat", &[&file(folder)]));
    let listed = passes(&home, "/bin/ls", &[&outside.display().to_string()]);
    let connected = passes(&home, "/usr/bin/nc", &["-z", "127.0.0.1", &port]);
    let signalled = passes(&home, "/bin/kill", &["-0", &pid]);
    let started = passes(&home, "/usr/bin/env", &["/bin/echo"]);
    other.kill().expect("its end");
    other.wait().expect("its end");

    assert_eq!((wrote, read, listed), ([true, false], [true, false], false));
    assert_eq!((connected, signalled, started), (false, false, false));
}

/// A store with a team lead and a developer, and what no copy may hold.
fn store() -> TempDir {
    let store = TempDir::new().expect("a store");
    for folder in ["staff", "private", "tokens"] {
        fs::create_dir(store.path().join(folder)).expect("a folder");
        fs::write(store.path().join(folder).join("file"), "x").expect("a file");
    }
    let staff = include_str!("staff.jsonl");
    fs::write(store.path().join("staff/events.jsonl"), staff).expect("the staff");
    std::os::unix::fs::symlink("/etc", store.path().join("staff/link")).expect("a link");
    store
}

/// A rehearsal under `home` by `program` over a copy of `store`.
fn rehearsed(home: &Path, store: &Path, program: &Path) -> Result<Rehearsed, Refusal> {
    let second = Duration::from_secs(1);
    let company = Company {
        home: &Home::at(home),
        store,
        pace: Pace {
            begins: second,
            rests: second * 5,
            tells: second,
            again: second,
        },
    };
    company.rehearse(program)
}

/// Breaks: take what the rehearsal lacks for the daemon's end; take the daemon's end for that.
#[test]
fn a_rehearsal_that_does_not_run_through_blames_the_daemon_alone_where_it_ended() {
    let company = Renamed::open().expect("a company");
    let program = company.at("bin/co");
    program
        .copy_of(env!("CARGO_BIN_EXE_co").as_ref())
        .expect("the program");
    let (home, store) = (short_home(), store());
    let staff = store.path().join("staff/events.jsonl");
    let whole = fs::read_to_string(&staff).expect("the staff");
    let alone: Vec<&str> = whole
        .lines()
        .filter(|line| !line.contains("\"developer\""))
        .collect();

    fs::write(&staff, alone.join("\n") + "\n").expect("the staff");
    let nobody = rehearsed(home.path(), store.path(), &program);
    fs::write(&staff, whole).expect("the staff");
    fs::write(&program, "no program").expect("a file");
    let ended = rehearsed(home.path(), store.path(), &program).expect("it ran");

    nobody.expect_err("no developer to ask");
    assert_eq!(ended.faults, [Fault::Stopped]);
}

/// The daemon of this build serves the copy in the sandbox and takes the ask. Ten minutes are not over, so nobody was
/// told of it, which it says; the owner's hold stands in the store, and ends in the copy. Breaks: copy the
/// whole folder; copy links; leave the hold; name the store's author for the copy's first commit alone; or let git's upkeep
/// of a large copy run on behind the commit.
#[test]
fn a_rehearsal_serves_a_copy_and_says_what_it_found() {
    let company = Renamed::open().expect("a company");
    let program = company.at("bin/co");
    program
        .copy_of(env!("CARGO_BIN_EXE_co").as_ref())
        .expect("the program");
    let (home, store) = (short_home(), store());

    let found = rehearsed(home.path(), store.path(), &program).expect("it ran");
    assert_eq!(found.faults, [Fault::Untold]);
    assert!(found.to_string().contains("nobody was told"), "{found}");
    let left: Vec<PathBuf> = fs::read_dir(home.path().join(".cache/duties"))
        .expect("the rehearsals")
        .map(|entry| entry.expect("one").path().join("h/store"))
        .collect();
    let [copy] = left.as_slice() else {
        panic!("one folder stays: {left:?}");
    };
    let there = ["staff/file", "staff/link", "private", "tokens"]
        .map(|name| copy.join(name).exists());
    assert_eq!(there, [true, false, false, false]);
    let staff =
        fs::read_to_string(copy.join("staff/events.jsonl")).expect("the copy's staff");
    assert!(staff.contains("\"lifted\""), "{staff}");
    assert_eq!(copy.run(&["config", "--local", "user.name"]), "rehearsal");
    assert_eq!(
        copy.run(&["config", "--local", "maintenance.auto"]),
        "false"
    );
}

/// The daemon of this build goes through the request of the store's task, and GitHub's silence is the reason why no seat is
/// open. Breaks: end before the duty's second turn, the first that knows the seats; take a daemon whose seats are never
/// known for one that found nothing; leave the copy lying; or stop at one that stayed with a closed folder in it.
#[test]
fn a_version_goes_through_the_open_requests_of_the_store() {
    let company = Renamed::open().expect("a company");
    // The sample calls no reviewers, which would be a reason of its own.
    let routing = company.at("build/routing.toml");
    let rules = fs::read_to_string(&routing).expect("the routing");
    let calls = "reviewers_called = \"2026-12-01T00:00:00+00:00\"\n";
    fs::write(&routing, format!("{calls}{rules}")).expect("the calls go out");
    let program = company.at("bin/co");
    program
        .copy_of(env!("CARGO_BIN_EXE_co").as_ref())
        .expect("the program");
    let (home, store) = (short_home(), store());
    let tasks = TaskFolder::open();
    let task = tasks.staffed().id;
    let folder = home.path().join("s");
    let (from, to) = (tasks.root().join(&task), store.path().join(&task));
    from.copy_into(&to).expect("the task");
    let held = folder.join("held");
    fs::create_dir_all(held.join("in")).expect("a folder");
    fs::set_permissions(&held, fs::Permissions::from_mode(0o500)).expect("it closes");
    let over = Company {
        home: &Home::at(home.path()),
        store: store.path(),
        pace: PACE,
    };

    let seats = over.seats(&program, &folder, Duration::from_secs(90));

    let found = Seats {
        looked: 1,
        unread: 1,
        unseated: Vec::new(),
    };
    assert_eq!(seats.expect("it ran"), Some(found));
    assert!(!folder.exists());
}

/// A record that this build's daemon left, as an older one may have written it, stops the next one's trial by its
/// duty's name; those left as they were read all. Breaks: take a duty whose turn failed for
/// one that read; or count nothing.
#[test]
fn a_version_reads_the_records_that_the_one_before_left_or_says_whose_it_can_not() {
    let company = Renamed::open().expect("a company");
    let program = company.at("bin/co");
    program
        .copy_of(env!("CARGO_BIN_EXE_co").as_ref())
        .expect("the program");
    let (home, store) = (short_home(), store());
    let folder = home.path().join("r");
    let handover = Handover {
        home: &Home::at(home.path()),
        store: store.path(),
        turns: Duration::from_secs(5),
    };

    let left = handover
        .left_by(&program, &program, &folder)
        .expect("its records");
    assert!(left.read().expect("they read") > 3);
    assert!(!folder.exists());

    let left = handover
        .left_by(&program, &program, &folder)
        .expect("its records");
    let record = left.records().join("reminders.json");
    assert!(record.exists());
    fs::write(record, r#"{"told":7,"posted":[]}"#).expect("a record of another shape");
    let why = left.read().expect_err("it does not read").to_string();
    assert!(
        why.contains("the turn of reminders failed") && why.contains("invalid type"),
        "{why}"
    );
    assert!(folder.exists());
}

/// The version before runs by its own settings: a key that only the next one's settings hold stops no trial there.
/// Here both are this build, so the second daemon refuses the key. Break: give both the next one's settings.
#[test]
fn the_version_before_reads_no_setting_of_the_next_one() {
    let (serves, next) = (
        Renamed::open().expect("a company"),
        Renamed::open().expect("a company"),
    );
    let [before, program] = [&serves, &next].map(|company| company.at("bin/co"));
    for program in [&before, &program] {
        program
            .copy_of(env!("CARGO_BIN_EXE_co").as_ref())
            .expect("the program");
    }
    let routing = next.at("build/routing.toml");
    let known = fs::read_to_string(&routing).expect("the settings");
    fs::write(routing, format!("unheard = true\n{known}")).expect("a key more");
    let (home, store) = (short_home(), store());
    let handover = Handover {
        home: &Home::at(home.path()),
        store: store.path(),
        turns: Duration::from_secs(5),
    };

    let left = handover
        .left_by(&before, &program, &home.path().join("r"))
        .expect("its records");
    let why = left
        .read()
        .expect_err("a key that it does not know")
        .to_string();
    assert!(why.contains("unheard"), "{why}");
}
