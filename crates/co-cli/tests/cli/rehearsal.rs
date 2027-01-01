//! `co daemon --tasks <copy> --rehearse`: the watcher's duties over a copy of a store, which reach nothing outside it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    fs,
    io::{
        BufRead as _,
        BufReader,
    },
    os::unix::{
        fs::{
            MetadataExt as _,
            PermissionsExt as _,
            symlink,
        },
        process::CommandExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        Child,
        Command,
        Stdio,
    },
    sync::Arc,
    thread,
    time::Duration,
};

use co_cli::{
    cmd::daemon::{
        Daemon,
        copies::CopyUse,
        serves::Serves,
    },
    happened::{
        Happened,
        What,
    },
    unwound::Unwound,
};
use co_command::ghapp::{
    Scope,
    handed::{
        Handed,
        TokenRoute,
        Wanted,
    },
};
use co_core::{
    Build,
    Home,
    Refusal,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Restart,
        Route as _,
        StoreId,
    },
};
use co_fixtures::{
    cost::{
        Cost,
        FEW,
        HoldsCosts as _,
        MANY,
        line,
    },
    store::GitStore,
    tasks::{
        TaskFolder,
        session,
        step,
    },
};
use co_github::GitHub as _;
use co_messages::answer::{
    Asking,
    Identify,
};
use co_store::task::Step;
use co_sys::{
    Process,
    Used,
};
use co_watch::duty::Records;
use jiff::{
    SignedDuration,
    Timestamp,
};
use rustix::process::{
    Pid as RawPid,
    Signal,
    kill_process_group,
};
use serde_json::value::to_raw_value;
use tempfile::TempDir;

use crate::{
    context::copy,
    ran::short_home,
    ring::Said,
};

#[cfg(target_os = "macos")]
mod sandbox;

/// Names no member.
struct Nobody;

impl Identify for Nobody {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Err(Refusal::new("no session"))
    }
}

/// Names the settings folder, the home and the copy of a daemon child.
const BUILD: &str = "CO_REHEARSAL_TEST_BUILD";
const HOME: &str = "CO_REHEARSAL_TEST_HOME";
const TASKS: &str = "CO_REHEARSAL_TEST_TASKS";
/// The test that is its own daemon child.
const RUNS: &str = "rehearsal::the_duties_run_over_the_copy_and_start_no_gh";
/// How long a child has for its first passes.
const DEADLINE: Duration = Duration::from_secs(60);

/// A company with a watched workflow, a copy of a store beside it, and an empty home.
struct Lab {
    company: TempDir,
    copy: GitStore,
    home: TempDir,
}

impl Lab {
    fn open() -> Lab {
        let company = TempDir::new().expect("a folder");
        let lab = Lab {
            company,
            copy: GitStore::open(),
            home: short_home(),
        };
        copy(Build::compiled().path(), lab.build().path());
        for made in [".git", ".tasks"] {
            fs::create_dir(lab.main().join(made)).expect("a folder of the checkout");
        }
        fs::write(
            lab.main().join(".git").join("HEAD"),
            "ref: refs/heads/main\n",
        )
        .expect("the checkout's head");
        let runs = "[[watch]]\nrepo = \"acme/app\"\nworkflows = [\"night.yml\"]\nevent = \"schedule\"\nto = \"team-lead\"\n";
        fs::write(lab.build().path().join("runs.toml"), runs).expect("the watched runs");
        lab
    }

    fn main(&self) -> PathBuf {
        self.company.path().join("main")
    }

    fn build(&self) -> Build {
        Build::at(self.main().join("build"))
    }

    /// The program in the checkout, with the company's settings beside it.
    fn program(&self) -> PathBuf {
        let bin = self.main().join("bin");
        fs::create_dir(&bin).expect("a folder of programs");
        let program = bin.join(format!("co-{}", "0123456789".repeat(4)));
        let built = env!("CARGO_BIN_EXE_co");
        // The build may lie on another disk, where no link reaches.
        fs::hard_link(built, &program)
            .or_else(|_| fs::copy(built, &program).map(drop))
            .expect("the program");
        // Beside a program the sample's settings are refused.
        let sample = fs::read_to_string(self.build().path().join("company.toml"));
        let settings = sample
            .expect("the settings")
            .replace("\nsample = true\n", "\n");
        fs::write(program.with_added_extension("toml"), settings).expect("its settings");
        program
    }

    /// The rehearsal of `copy` under `home` by `program`.
    fn rehearses(&self, program: &Path, home: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .args(["daemon", "--rehearse", "--tasks"])
            .arg(self.copy.root())
            .current_dir(self.main())
            .env("HOME", home)
            .env("RUST_LOG", "error");
        command
    }

    /// The rehearsal of `copy` under `home`, or why there is none.
    fn rehearsing(&self, copy: &Path, home: &Path) -> Result<Daemon, String> {
        let daemon = Daemon::rehearsing(&self.build(), Home::at(home), copy.to_owned());
        daemon.map_err(|refused| refused.reason().to_owned())
    }
}

/// A daemon made as `co daemon --rehearse` makes it.
trait Rehearsing: Sized {
    fn rehearsing(build: &Build, home: Home, tasks: PathBuf) -> Result<Self, Refusal>;
}

impl Rehearsing for Daemon {
    fn rehearsing(build: &Build, home: Home, tasks: PathBuf) -> Result<Daemon, Refusal> {
        let rehearsal = Serves::rehearsal(build, &home, tasks)?;
        Daemon::serving(build, home, rehearsal)
    }
}

/// Breaks: leave out one of the four checks.
#[test]
fn a_rehearsal_needs_a_copy_of_its_own_and_a_home_without_the_company() {
    let lab = Lab::open();
    let (copy, home) = (lab.copy.root(), lab.home.path());
    let refused = |copy: &Path, home: &Path| lab.rehearsing(copy, home).err();
    assert_eq!(refused(copy, home), None);

    let own = refused(&lab.main().join(".tasks"), home).expect("the company's own store");
    assert!(own.contains("the company's own store"), "{own}");
    let linked = lab.home.path().join("linked");
    symlink(lab.main().join(".tasks"), &linked).expect("a link to the store");
    let own = refused(&linked, home).expect("a link to the company's own store");
    assert!(own.contains("the company's own store"), "{own}");

    let lived = refused(copy, lab.company.path()).expect("the company's home");
    assert!(
        lived.contains("the home that the company's checkout stands in"),
        "{lived}"
    );

    let inside = copy.join("T-0001");
    fs::create_dir(&inside).expect("a task");
    symlink("../.gitignore", inside.join("within")).expect("a link within the copy");
    assert_eq!(refused(copy, home), None);
    for (name, to) in [("out", lab.main()), ("nowhere", copy.join("none"))] {
        let link = inside.join(name);
        symlink(to, &link).expect("a link");
        let out = refused(copy, home).expect("a link out of the copy");
        assert!(
            out.contains(&format!("{name} is a link that leads out of the copy")),
            "{out}"
        );
        fs::remove_file(link).expect("the link goes");
    }

    let git = copy.join(".git");
    let moved = lab.copy.outside().join("elsewhere");
    fs::rename(&git, &moved).expect("the repository elsewhere");
    fs::write(&git, format!("gitdir: {}\n", moved.display()))
        .expect("a work tree's file");
    let tree = refused(copy, home).expect("a work tree of another repository");
    assert!(tree.contains("has no repository of its own"), "{tree}");
}

/// The daemon's no stands, so no caller mints with the key itself. Break: mint as the company's daemon does.
#[test]
fn a_rehearsal_hands_out_no_token() {
    let lab = Lab::open();
    let daemon = lab
        .rehearsing(lab.copy.root(), lab.home.path())
        .expect("a rehearsal");
    let tokens = daemon.tokens(Arc::new(Nobody));
    let pid = process::id().cast_signed();
    let caller = Caller {
        pid,
        pid_version: Process(pid).version().unwrap_or(0),
    };
    let wanted = Wanted::Repo {
        repo: "ada/company".to_owned(),
        scope: Scope::Talk,
        call: None,
    };
    let ask = to_raw_value(&wanted).expect("an ask");
    let Reply::Answer(answer) = tokens.handle(&caller, TokenRoute::NAME, &ask) else {
        panic!("a refusal, after which the caller would mint");
    };
    let handed: Handed = serde_json::from_str(answer.get()).expect("an answer");
    assert_eq!(handed, Handed::None("a rehearsal has no App".to_owned()));
}

/// Breaks: read GitHub as the company's daemon does; fetch from there.
#[test]
fn a_rehearsal_asks_no_gh_and_fetches_from_nowhere() {
    let lab = Lab::open();
    let daemon = lab
        .rehearsing(lab.copy.root(), lab.home.path())
        .expect("a rehearsal");
    let repo = "acme/app".parse().expect("a repository");
    let read = daemon
        .github()
        .pull_request(Some("1"), Some(&repo), lab.home.path());
    let read = read.expect_err("no gh").to_string();
    let mirrors = daemon.mirrors(CopyUse::Conflicts);
    let mirror = mirrors.of(&repo);
    let fetched = mirror.fetch(&BTreeSet::from(["main".to_owned()]), &BTreeSet::new());

    assert!(
        read.contains("/dev/null/gh ") && read.contains("did not start"),
        "{read}"
    );
    let fetched = fetched.expect_err("no repository").to_string();
    assert!(fetched.contains("/dev/null/acme/app.git"), "{fetched}");
}

/// The run watch asks `gh` in its first pass. Breaks: run no duty over the copy; read GitHub through the `gh` of the PATH.
#[test]
fn the_duties_run_over_the_copy_and_start_no_gh() {
    if let (Some(build), Some(home), Some(tasks)) =
        (env::var_os(BUILD), env::var_os(HOME), env::var_os(TASKS))
    {
        let daemon = Daemon::rehearsing(&Build::at(build), Home::at(home), tasks.into());
        let started = daemon
            .and_then(|daemon| daemon.start())
            .expect("a rehearsal that serves");
        let unwound = Unwound::hold().expect("the signals");
        return started
            .serve(&unwound)
            .expect("it serves until it is stopped");
    }
    let lab = Lab::open();
    let daemon = lab
        .rehearsing(lab.copy.root(), lab.home.path())
        .expect("a rehearsal");
    let (programs, called) = (
        lab.company.path().join("programs"),
        lab.company.path().join("called"),
    );
    fs::create_dir(&programs).expect("a folder of programs");
    for program in ["gh", "claude", "curl"] {
        let file = programs.join(program);
        fs::write(
            &file,
            format!(
                "#!/bin/sh\necho {program} \"$@\" >> '{}'\n",
                called.display()
            ),
        )
        .expect("a program");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755))
            .expect("one that runs");
    }
    let path = env::var_os("PATH").expect("a PATH");
    let path = env::join_paths([programs].into_iter().chain(env::split_paths(&path)))
        .expect("a longer PATH");

    let record = daemon
        .folder()
        .with_file_name("watch-told")
        .join("runs.json");
    let records = record.parent().expect("the records' folder");
    fs::create_dir_all(records).expect("the records' folder");
    let mut kept = Restart::of(records, DEADLINE).expect("a watch on it");
    let mut serving = Command::new(env::current_exe().expect("this program"))
        .args(["--exact", RUNS, "--nocapture"])
        .env("PATH", path)
        .env(BUILD, lab.build().path())
        .env(HOME, lab.home.path())
        .env(TASKS, lab.copy.root())
        .spawn()
        .expect("a daemon");
    while !record.exists() && kept.wait() {}
    let ran = record.exists();
    serving.kill().expect("the daemon stops");
    serving.wait().expect("its end");

    assert!(ran, "the run watch kept no record within {DEADLINE:?}");
    assert_eq!(fs::read_to_string(&called).unwrap_or_default(), "");
}

/// Breaks: make the state's folder one that other users can read; begin to write only once the settings are read; or lay
/// anything there for a rehearsal that is refused.
#[test]
fn a_first_daemon_makes_a_state_folder_of_its_user_s_alone_and_writes_before_its_settings()
 {
    let lab = Lab::open();
    let program = lab.program();
    let id = StoreId::of(lab.copy.root()).expect("the copy's id");
    let refused = |home: &Path| {
        let refused = lab.rehearses(&program, home).output().expect("a start");
        assert!(!refused.status.success());
        String::from_utf8_lossy(&refused.stderr).into_owned()
    };
    // The home of the company's checkout, which a rehearsal is refused.
    let home = lab.company.path();
    let why = refused(home);
    assert!(why.contains("the home that"), "{why}");
    assert!(!Home::at(home).state_dir(&id).exists());

    let limits = lab.build().path().join("limits.toml");
    fs::write(limits, "no settings").expect("settings that do not read");
    refused(lab.home.path());
    let state = Home::at(lab.home.path()).state_dir(&id);
    let mode = fs::metadata(&state)
        .expect("its state")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    let happened = Happened::all(&state).expect("what happened");
    let whats: Vec<&What> = happened.iter().map(|one| &one.what).collect();
    assert_eq!(whats, [&What::Begins]);
}

/// Break: end the daemon over a `memory.toml` that does not read, and nobody is served for the sake of the looks.
#[test]
fn a_daemon_serves_without_the_settings_of_the_looks() {
    let lab = Lab::open();
    fs::write(lab.build().path().join("memory.toml"), "no = [toml").expect("the file");
    let daemon = lab
        .rehearsing(lab.copy.root(), lab.home.path())
        .expect("a rehearsal");
    let started = daemon.start().map(drop);
    assert!(started.is_ok(), "{started:?}");
}

/// The program itself writes down what happens to it, from before its duties begin. Breaks: write down only what the log lets
/// through; forget what stood in the file, or keep what is older than two days; leave out whose turn a warning or a state that
/// did not read is of; leave out the state; let a second start, which is refused, lay another file in its place.
#[test]
fn a_daemon_writes_down_what_happens_whatever_its_log_lets_through() {
    let lab = Lab::open();
    let program = lab.program();
    let daemon = lab
        .rehearsing(lab.copy.root(), lab.home.path())
        .expect("a rehearsal");
    let folder = daemon.folder();
    let state = folder.parent().expect("the daemon's state");
    let records = Records::in_state(state);
    fs::create_dir_all(&records.folder).expect("the records' folder");
    let record = records.folder.join("runs.json");
    fs::write(&record, "{").expect("a record that does not read");
    let hour = SignedDuration::from_hours(1);
    let [old, late] = [50, 40].map(|hours| Happened {
        at: Timestamp::now() - hour * hours,
        what: What::Begins,
    });
    let lines = [&old, &late].map(|one| serde_json::to_string(one).expect("a line"));
    fs::write(state.join("happened.jsonl"), lines.join("\n") + "\n")
        .expect("what happened before");
    let mut kept = Restart::of(&records.folder, DEADLINE).expect("a watch on it");
    let log = lab.company.path().join("log");
    let mut serving = lab
        .rehearses(&program, lab.home.path())
        .stderr(fs::File::create(&log).expect("a log"))
        .spawn()
        .expect("a daemon");
    let failing = |records: &Records| {
        let fails = records.fails().unwrap_or_default();
        fails.iter().any(|fails| fails.duty == "runs")
    };
    while !failing(&records) && kept.wait() {}
    let fails = failing(&records);
    let written = || fs::metadata(state.join("happened.jsonl")).map(|file| file.ino());
    let own = written().expect("its file");
    let second = lab.rehearses(&program, lab.home.path()).output();
    let second = second.expect("a second start");
    let after = written().expect("its file");
    serving.kill().expect("the daemon stops");
    serving.wait().expect("its end");

    let log = fs::read_to_string(log).expect("the log");
    assert!(
        fails,
        "the run watch did not fail within {DEADLINE:?}: {log}"
    );
    assert!(!log.contains("WARN"), "{log}");
    let refused = String::from_utf8_lossy(&second.stderr);
    assert!(
        refused.contains("another co daemon writes this mailroom"),
        "{refused}"
    );
    assert_eq!(after, own, "the first one writes on in this file");
    let happened = Happened::all(state).expect("what happened");
    let begun = happened.iter().filter(|one| one.what == What::Begins);
    assert_eq!(begun.count(), 2, "{happened:?}");
    assert_eq!(happened[0], late);
    assert_eq!(happened[1].what, What::Begins, "{happened:?}");
    let unread = What::Unread {
        path: record,
        duty: Some("runs".to_owned()),
    };
    assert!(
        happened.iter().any(|one| one.what == unread),
        "{happened:?}"
    );
    let warned = happened.iter().any(|one| match &one.what {
        What::Warning(words) => {
            words.module == "co_watch::duty"
                && words.duty.as_deref() == Some("runs")
                && words.cause.is_some()
        }
        _ => false,
    });
    assert!(warned, "{happened:?}");
}

/// Names the test's daemon child that logs what each turn asked for.
const COSTS: &str = "rehearsal::a_start_reads_no_plan_more_often_than_its_line_says";

/// What the first turn of each duty of a daemon over `size` tasks asks for, by the duty's name.
fn first_turns(size: usize) -> BTreeMap<String, Used> {
    let lab = Lab::open();
    let tasks = TaskFolder::open();
    let manager = session("local_manager");
    for _ in 0..size {
        let task = tasks.create("A page", &manager);
        let step = step(Step::Execution, "");
        tasks
            .append(&task.id, &manager, step, None)
            .expect("a write");
    }
    copy(tasks.root(), lab.copy.root());
    lab.copy.git(&["add", "."]);
    lab.copy.git(&["commit", "-q", "-m", "The tasks"]);
    let mut serving = Command::new(env::current_exe().expect("this program"))
        .args(["--exact", COSTS, "--nocapture"])
        .env(BUILD, lab.build().path())
        .env(HOME, lab.home.path())
        .env(TASKS, lab.copy.root())
        .stdout(Stdio::piped())
        .spawn()
        .expect("a daemon");
    let out = BufReader::new(serving.stdout.take().expect("its output"));
    let (mut started, mut turned) = (BTreeSet::new(), BTreeMap::new());
    for line in out.lines().map_while(Result::ok) {
        if let Some((_, text)) = line.split_once(" duties: one starts duty=") {
            started.insert(text.to_owned());
        } else if let Some((_, text)) =
            line.split_once(" duties: what a turn asked of the system duty=")
        {
            let (duty, counts) = text.split_once(" programs=").expect("the counts");
            turned
                .entry(duty.to_owned())
                .or_insert_with(|| used(counts));
        }
        // The duty that tells of those that did not start is the last to start.
        if started.contains("\"starts\"") && started.len() == turned.len() {
            break;
        }
    }
    serving.kill().expect("the daemon stops");
    serving.wait().expect("its end");
    assert_eq!(
        started.len(),
        turned.len(),
        "the daemon ended before each duty had its turn"
    );
    let named = turned
        .into_iter()
        .map(|(duty, used)| (duty.trim_matches('"').to_owned(), used));
    named.collect()
}

/// What `turns` ask for together, of the system alone: a rehearsal asks GitHub for nothing.
fn together(turns: &BTreeMap<String, Used>) -> Cost {
    Cost {
        calls: BTreeMap::new(),
        used: turns.values().fold(Used::default(), |all, one| all + *one),
    }
}

/// The duties that work on no task: what else they look at is the machine, the settings or a list of their own.
const APART: [&str; 8] = [
    "closed places",
    "disk-space",
    "github-calls",
    "lost-page-entries",
    "own-login",
    "passed-keys",
    "runs",
    "starts",
];

/// The counts of a turn as its line in the log gives them, from the programs' number on.
fn used(counts: &str) -> Used {
    let counts: Vec<u64> = counts
        .split(' ')
        .map(|count| {
            count
                .rsplit('=')
                .next()
                .unwrap_or(count)
                .parse()
                .expect("a count")
        })
        .collect();
    let [programs, files, bytes, looks, tallies] = counts[..] else {
        panic!("five counts: {counts:?}")
    };
    Used {
        programs,
        files,
        bytes,
        looks,
        tallies,
        ..Used::default()
    }
}

/// Breaks: have a duty read each task's plan once more in its first turn; or one of [`APART`] read the tasks; or
/// have a rehearsal free the disk, which is that of the daemon beside it.
#[test]
fn a_start_reads_no_plan_more_often_than_its_line_says() {
    if let (Some(build), Some(home), Some(tasks)) =
        (env::var_os(BUILD), env::var_os(HOME), env::var_os(TASKS))
    {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .init();
        let daemon = Daemon::rehearsing(&Build::at(build), Home::at(home), tasks.into());
        let started = daemon
            .and_then(|daemon| daemon.start())
            .expect("a rehearsal that serves");
        let unwound = Unwound::hold().expect("the signals");
        return started
            .serve(&unwound)
            .expect("it serves until it is stopped");
    }
    let [few, many] = thread::scope(|scope| {
        let runs = [FEW, MANY].map(|size| scope.spawn(move || first_turns(size)));
        runs.map(|run| run.join().expect("a daemon's first turns"))
    });
    line("start").holds_first_costs(&together(&few), &together(&many));
    // The first to ask reads what the duties share, a few files at each size.
    for duty in APART {
        let Used {
            programs,
            files,
            looks,
            ..
        } = many[duty];
        let most = programs.max(files).max(looks);
        assert!(
            most < MANY as u64,
            "{duty} asks {most} times over {MANY} tasks"
        );
    }
    assert!(!many.contains_key("disk-clean"), "it frees no disk");
    assert!(!many.contains_key("finished-folders"), "it ends no folder");
    assert!(!many.contains_key("guard-runs"), "it adds no run");
}

/// A child in a process group of its own, all of which ends with this. Nothing waits for the child before, so its number stays
/// that of the group.
struct Group(Child);

impl Drop for Group {
    fn drop(&mut self) {
        // Where the test passed, all of it is gone already.
        let _ = kill_process_group(RawPid::from_child(&self.0), Signal::KILL);
        let _ = self.0.wait();
    }
}

/// A test that is killed drops nothing that it started. Breaks: follow nothing; or hear the end and go on.
#[test]
fn a_rehearsal_ends_once_what_started_it_was_killed() {
    let lab = Lab::open();
    let program = lab.program();
    let rehearses = lab.rehearses(&program, lab.home.path());
    // The daemon alone holds the pipe of its errors, so the end of that is its own. The shell reads until this test ends.
    let starter = Command::new("/bin/sh")
        .args(["-c", "\"$@\" & exec 2>&-; read -r _", "sh"])
        .arg(rehearses.get_program())
        .args(rehearses.get_args())
        .current_dir(lab.main())
        .env("HOME", lab.home.path())
        .env("RUST_LOG", "info")
        .process_group(0)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("what starts it");
    let mut starter = Group(starter);
    let said = Said::of(starter.0.stderr.take().expect("its errors"));
    said.until("co daemon: serving on ", DEADLINE)
        .expect("it serves");

    starter.0.kill().expect("a kill");

    assert!(said.rest(DEADLINE).is_some(), "the daemon runs on");
}
