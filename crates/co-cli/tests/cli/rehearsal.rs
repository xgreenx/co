//! `co daemon --tasks <copy> --rehearse`: the watcher's duties over a copy of a store, which reach nothing outside it.

#[cfg(target_os = "macos")]
use std::iter;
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
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        Command,
        Stdio,
    },
    sync::Arc,
    thread,
    time::Duration,
};

#[cfg(target_os = "macos")]
use co_callers::Compiler;
use co_cli::{
    cmd::daemon::{
        Daemon,
        copies::CopyUse,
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
    },
};
#[cfg(target_os = "macos")]
use co_fixtures::github::Repo as _;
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
use serde_json::value::to_raw_value;
use tempfile::TempDir;

#[cfg(target_os = "macos")]
use crate::{
    compiler::TESTED,
    done::Done,
};
use crate::{
    context::copy,
    ran::short_home,
};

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

    /// The rehearsal of `copy` under `home`, or why there is none.
    fn rehearsing(&self, copy: &Path, home: &Path) -> Result<Daemon, String> {
        let daemon = Daemon::rehearsing(&self.build(), Home::at(home), copy.to_owned());
        daemon.map_err(|refused| refused.reason().to_owned())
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

/// A daemon, which ends with the test.
#[cfg(target_os = "macos")]
struct Serving(process::Child);

#[cfg(target_os = "macos")]
impl Drop for Serving {
    fn drop(&mut self) {
        self.0.kill().expect("the daemon stops");
        self.0.wait().expect("its end");
    }
}

/// The build runs in `sandbox-exec`, which macOS starts in no other sandbox.
///
/// Breaks: have the daemon need more of the clone than the files of the two commits; or run its duty past what a command handed
/// over.
#[cfg(target_os = "macos")]
#[test]
fn a_clone_that_nobody_named_is_compiled_in_the_fence_and_answered() {
    let lab = Lab::open();
    let home = Home::at(lab.home.path());
    let version = Compiler::SERVES.version();
    let sysroot = Command::new("rustc")
        .args([&format!("+{version}"), "--print", "sysroot"])
        .output()
        .expect("a compiler");
    let sysroot = String::from_utf8(sysroot.stdout).expect("its folder");
    let toolchains = home.work().join("co-update/toolchains");
    fs::create_dir_all(&toolchains).expect("a folder");
    symlink(sysroot.trim(), toolchains.join(version)).expect("the compiler that serves");

    let clone = lab.company.path().join("station");
    fs::create_dir_all(clone.join("src")).expect("a folder");
    clone.init("main");
    let package = "name = \"station\"\nversion = \"0.1.0\"\n";
    let manifest = format!("[package]\n{package}edition = \"2024\"\n");
    fs::write(clone.join("Cargo.toml"), manifest).expect("the package");
    let lock = format!("version = 4\n\n[[package]]\n{package}");
    fs::write(clone.join("Cargo.lock"), lock).expect("its lock");
    let code = |speed| {
        format!(
            "fn depart() -> u8 {{\n    {speed}\n}}\n\nfn main() {{\n    depart();\n}}\n"
        )
    };
    clone.commit_all("what neither end holds");
    fs::write(clone.join("src/main.rs"), code(1)).expect("the code");
    let base = clone.commit_all("a train");
    fs::write(clone.join("src/main.rs"), code(2)).expect("the code");
    let head = clone.commit_all("a faster train");
    let url = "https://github.com/nobody/station.git";
    clone.run(&["remote", "add", "origin", url]);
    clone.holds_origins("main", &base);

    let co = || {
        let mut co = Command::new(env!("CARGO_BIN_EXE_co"));
        co.env("HOME", lab.home.path())
            .env("CO_STORE", lab.copy.root())
            .env("CO_CLIPPY", TESTED)
            .current_dir(&clone);
        co
    };
    let daemon = lab.rehearsing(lab.copy.root(), lab.home.path());
    let records = daemon
        .expect("a rehearsal")
        .folder()
        .with_file_name("watch-told");
    fs::create_dir_all(&records).expect("the records' folder");
    let mut kept = Restart::of(&records, DEADLINE).expect("a watch on it");
    let serving = co()
        .args(["daemon", "--rehearse", "--tasks"])
        .arg(lab.copy.root())
        .spawn();
    let _serving = Serving(serving.expect("a daemon"));
    let record = records.join("callers-index.json");
    while !record.exists() && kept.wait() {}
    assert!(record.exists(), "the duty had no pass within {DEADLINE:?}");

    let told = iter::repeat_with(|| {
        let asked = co().args(["callers", "of"]).output();
        Done::of(asked.expect("co runs")).expect("texts")
    })
    .take(5)
    .find(|told| !told.stderr.contains("the daemon builds it now"))
    .expect("a build within eight minutes");
    let index = format!("By the index of {}.", &head[..7]);
    assert!(told.stdout.contains(&index), "{told}");
    assert!(told.stdout.contains("depart"), "{told}");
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
    assert!(!many.contains_key("guard-runs"), "it adds no run");
}
