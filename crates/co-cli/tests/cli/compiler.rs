//! The index that the daemon has this program compile, in a sandbox that `sandbox-exec` starts, which macOS alone has.

#[cfg(target_os = "macos")]
use std::collections::BTreeMap;
use std::{
    env,
    error::Error,
    fs::{
        self,
        File,
        Permissions,
    },
    io::{
        self,
        Write as _,
    },
    num::ParseIntError,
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
        Command,
        Stdio,
    },
    sync::Mutex,
    thread,
    time::{
        Duration,
        SystemTime,
    },
};

#[cfg(target_os = "macos")]
use std::ffi::OsStr;

use co_callers::{
    Bounds,
    MAKER,
    Started,
};
#[cfg(target_os = "macos")]
use co_callers::{
    Compiler,
    LeftIn,
};
#[cfg(target_os = "macos")]
use co_cli::cmd::toolchain::OwnToolchains;
use co_cli::cmd::{
    compiles::{
        Given,
        Machine,
    },
    daemon::compiler::{
        Carried,
        LONGEST,
        OwnCompiler,
    },
};
#[cfg(target_os = "macos")]
use co_core::company::Settings;
use co_core::{
    At,
    Build,
    Env,
    Home,
    Replace as _,
    Sha,
};
use co_fixtures::github::Repo as _;
use co_run::{
    Adder,
    Lane,
    Runs,
    What,
};
use co_sys::Bytes;
use co_watch::callersindex::{
    Compiles as _,
    Pace,
    Place,
    Unmade,
};

use flate2::{
    Compression,
    write::GzEncoder,
};
use jiff::Timestamp;
use nix::{
    sys::{
        signal::{
            Signal,
            kill,
            killpg,
        },
        stat::Mode,
    },
    unistd::{
        Pid,
        mkfifo,
    },
};
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// The clippy that compiles in these tests: the one that they are built with, else what `cargo build --release` makes in its
/// folder.
#[cfg(target_os = "macos")]
pub(crate) const TESTED: &str = match option_env!("TESTED_CLIPPY") {
    Some(named) => named,
    None => concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../clippy/1.100.1/target/release/co-clippy"
    ),
};

/// A script in the place of the program that compiles, which `never` has tell why the commit gives no index.
fn script(does: &str) -> String {
    let never = r#"came=$5
never() { printf '{"never":"%s"}' "$*" > "$came"; exit; }"#;
    format!("#!/bin/sh\n{never}\n{does}\n")
}

/// What a [`script`] does that tells the words after its fifth, a line's end written as JSON has it.
const SAYS: &str = r#"shift 5
never "$(echo "$*" | awk '{ printf "%s%s", end, $0; end = "\\n" }')""#;

/// A compiler whose builds left something for each of `repos` in `world`.
fn compiler(world: &Path, repos: &[&str]) -> Result<OwnCompiler, Box<dyn Error>> {
    let folder = world.join("compiled");
    for repo in repos {
        fs::create_dir_all(folder.join(repo).join("target"))?;
    }
    Ok(OwnCompiler {
        folder,
        program: env!("CARGO_BIN_EXE_co").into(),
        clippy: NO_CLIPPY,
        toolchains: None,
        home: Home::at(world),
        build: Build::at(world.join("build")),
        env: Env::current(),
        laying: Mutex::default(),
        longest: LONGEST,
        most: Bounds::default().folder,
    })
}

/// The project that the repository of these tests is of.
const PROJECT: &str = "station = [\"acme/station\"]\n";

/// Has the queue need more room than any disk has.
fn fill(world: &Path) -> Outcome {
    fs::create_dir_all(world.join("build"))?;
    let lanes = "programs = [\"cargo\"]\nprograms_need_gb = 1000000000\n";
    Ok(fs::write(world.join("build/lanes.toml"), lanes)?)
}

/// Break: let a build start on any disk where nobody set a limit.
#[test]
fn a_build_needs_room_without_a_setting_too() -> Outcome {
    let world = tempfile::tempdir()?;
    assert_eq!(compiler(world.path(), &[])?.least()?, 2);
    Ok(())
}

/// A run whose process died goes on by what it started, which holds the lock of its build. Breaks: go by the living process
/// alone; or wait for a run on another machine.
#[test]
fn a_run_that_goes_on_without_its_process_keeps_the_queue_busy() -> Outcome {
    let world = tempfile::tempdir()?;
    let compiler = compiler(world.path(), &[])?;
    let runs = Runs::home(&Home::at(world.path()))?;
    let what = |lane| What {
        owner: "ada".to_owned(),
        task: None,
        row: None,
        repo: None,
        clone: world.path().to_owned(),
        folder: PathBuf::new(),
        commit: None,
        tree: None,
        command: ["cargo", "test"].map(str::to_owned).into(),
        lane,
        front: None,
        alone: false,
        mac: None,
        server: None,
        public: false,
        github: None,
        part: None,
        in_turn: None,
        picked: None,
        trial: false,
        adder: Adder::default(),
    };
    let now = At::from(Timestamp::now());
    let away = runs.add(what(Lane::Away), now)?;
    assert!(!compiler.is_busy());
    let here = runs.add(what(Lane::Main), now)?;
    assert!(compiler.is_busy());

    let build = runs.folder().join(format!("{}.build", here.id()));
    drop((away, here));
    assert!(!compiler.is_busy());
    let goes_on = File::create(build)?;
    goes_on.lock()?;
    assert!(compiler.is_busy());
    Ok(())
}

/// Breaks: build on a full disk; or take back there what the builds of this one repository left alone.
#[test]
fn a_full_disk_gets_back_what_every_build_left() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = ["acme/station/main", "other/yard/7"];
    let compiler = compiler(world.path(), &left)?;
    fill(world.path())?;
    let commit = "a".repeat(40).parse()?;
    let why = compiler
        .index(
            &"acme/station".parse()?,
            (Place::Main, Pace::AtLeisure),
            world.path(),
            &commit,
        )
        .expect_err("the disk is full");
    assert!(
        matches!(&why, Unmade::ForNow(why) if why.ends_with("no build starts with fewer than 1000000002")),
        "{why}"
    );
    for folder in left {
        assert!(!compiler.folder.join(folder).exists(), "{folder}");
    }
    Ok(())
}

/// How a script in the compiler's place ends without an answer.
const FAILS: &str = "{ echo 'it wrote too much'; exit 1; }";

/// The most that a folder holds in these tests.
const MOST: u64 = 5_000_000;

/// A compiler in whose place a script adds `first` bytes to an empty folder and 1.5 MB to any other, which may hold [`MOST`].
/// Then it does what `ends` says, and answers how many builds the folder held before.
fn adding(world: &Path, first: u64, ends: &str) -> Result<OwnCompiler, Box<dyn Error>> {
    let program = world.join("co");
    let does = format!(
        r#"echo >> "$0.tries"
had=$(ls "$3" | grep -c '^made')
adds=1500000
[ "$had" -gt 0 ] || adds={first}
head -c "$adds" /dev/zero > "$3/made$had"
holds=$(cat "$3"/made* | wc -c)
{ends}
never "$had""#
    );
    fs::write(&program, script(&does))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    Ok(OwnCompiler {
        program,
        most: Bytes(MOST),
        ..compiler(world, &[])?
    })
}

/// Breaks: keep a folder in which the next build finds too little room; or take one away after its first build, which adds
/// more than any later one.
#[test]
fn a_folder_goes_before_a_build_would_fill_it() -> Outcome {
    let world = tempfile::tempdir()?;
    // Twice the first build passes the bound, and the first with two later ones too.
    let ends = format!("[ \"$holds\" -le {MOST} ] || {FAILS}");
    let compiler = adding(world.path(), 2_600_000, &ends)?;
    for (digit, had) in [("a", "0"), ("b", "1"), ("c", "0")] {
        let at = (Place::Main, Pace::AtLeisure);
        let commit = digit.repeat(40).parse()?;
        let made = compiler.index(&"acme/station".parse()?, at, world.path(), &commit);
        assert_eq!(
            made.expect_err("no index"),
            Unmade::ByCommit(had.to_owned()),
            "{digit}"
        );
    }
    let tries = fs::read_to_string(world.path().join("co.tries"))?;
    assert_eq!(tries.lines().count(), 3);
    Ok(())
}

/// Breaks: leave a build that found a full folder for an hour; begin it again with main's, which is as full; keep an answer
/// that a full folder cut short; build again where the folder had room; or build again what fills an empty folder alone.
#[test]
fn a_build_that_finds_a_full_folder_is_made_once_more_from_an_empty_one() -> Outcome {
    let where_full = format!("[ \"$holds\" -le {MOST} ] || {FAILS}");
    let (some, all) = (2_600_000, MOST + 1_000_000);
    for (place, stood, first, ends, tried, came) in [
        // The folder of the request begins as a copy of main's.
        (
            Place::Request(7),
            2_000_000,
            some,
            where_full.as_str(),
            2,
            Some("0"),
        ),
        (Place::Main, 2_000_000, some, &where_full, 2, Some("0")),
        (Place::Main, 2_000_000, some, "", 2, Some("0")),
        (Place::Request(8), 1, some, FAILS, 1, None),
        (Place::Main, 0, all, &where_full, 1, None),
    ] {
        let case = format!("{place:?}, {stood} bytes twice, {ends:?}");
        let world = tempfile::tempdir()?;
        let compiler = adding(world.path(), first, ends)?;
        let main = compiler.folder.join("acme/station/main");
        fs::create_dir_all(&main)?;
        for number in (0..2).filter(|_| stood > 0) {
            fs::write(main.join(format!("made{number}")), vec![1; stood])?;
        }
        let commit = "a".repeat(40).parse()?;
        let at = (place, Pace::AtLeisure);
        let made = compiler
            .index(&"acme/station".parse()?, at, world.path(), &commit)
            .expect_err("no index");
        let expected = match came {
            Some(had) => Unmade::ByCommit(had.to_owned()),
            None => Unmade::ForNow("it wrote too much".to_owned()),
        };
        assert_eq!(made, expected, "{case}");
        let tries = fs::read_to_string(world.path().join("co.tries"))?;
        assert_eq!(tries.lines().count(), tried, "{case}");
    }
    Ok(())
}

/// Breaks: remove more than is lacking; main's folder before a request's; one used lately before one unused for longer; the
/// one that builds next before others; or one that builds now.
#[test]
fn a_short_disk_takes_no_more_than_it_lacks() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = [
        "acme/station/7",
        "acme/yard/8",
        "acme/station/9",
        "acme/station/main",
        "acme/yard/main",
        "acme/yard/building",
    ];
    let compiler = compiler(world.path(), &left)?;
    // The first of the list was used last.
    for (ago, folder) in left.iter().enumerate() {
        let folder = File::open(compiler.folder.join(folder))?;
        let ago = Duration::from_secs(60 * u64::try_from(ago)?);
        folder.set_modified(SystemTime::now() - ago)?;
    }
    let next = compiler.folder.join("acme/station/9");
    let stands = || left.map(|folder| compiler.folder.join(folder).exists());
    let mut gone = Vec::new();
    for _ in 1..=5 {
        let before = stands();
        let mut asked = 0;
        compiler.give_until(&next, || {
            asked += 1;
            Ok(asked > 1)
        })?;
        let after = stands();
        let went = (0..left.len()).filter(|&one| before[one] && !after[one]);
        gone.push(went.map(|one| left[one]).collect::<Vec<_>>());
    }
    assert_eq!(
        gone,
        [
            ["acme/yard/8"],
            ["acme/station/7"],
            ["acme/yard/main"],
            ["acme/station/main"],
            ["acme/station/9"]
        ]
    );
    assert_eq!(stands(), [false, false, false, false, false, true]);
    Ok(())
}

/// Breaks: keep what the builds of a repository out of work or of a closed request left; or drop that of one in work.
#[test]
fn what_builds_left_goes_with_the_work_on_a_repository_and_a_request() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = [
        "acme/station/main",
        "acme/station/7",
        "acme/station/8",
        "acme/yard",
    ];
    let compiler = compiler(world.path(), &left)?;
    compiler.keep_only(&[("acme/station".parse()?, Some([7].into()))].into());
    let stands = left.map(|folder| compiler.folder.join(folder).exists());
    assert_eq!(stands, [true, true, false, false]);
    Ok(())
}

/// Breaks: take a repository whose open requests are not known for out of work; or remove what a request of it left.
#[test]
fn what_builds_left_stays_while_the_requests_of_their_repository_are_not_known() -> Outcome
{
    let world = tempfile::tempdir()?;
    let left = ["acme/station/main", "acme/station/7", "acme/yard/8"];
    let compiler = compiler(world.path(), &left)?;
    let open = [
        ("acme/station".parse()?, None),
        ("acme/yard".parse()?, Some([].into())),
    ];
    compiler.keep_only(&open.into());
    let stands = left.map(|folder| compiler.folder.join(folder).exists());
    assert_eq!(stands, [true, true, false]);
    Ok(())
}

/// Breaks: remove what the build of an open request copies while it does; keep what one left that was cut, or the copy for a
/// closed request.
#[test]
fn a_copy_under_way_stays() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = ["acme/station/7.half", "acme/station/8.half"];
    let compiler = compiler(world.path(), &left)?;
    let stands = || left.map(|folder| compiler.folder.join(folder).exists());
    let open = [("acme/station".parse()?, Some([7].into()))].into();
    let turn = File::create(compiler.folder.join("acme/station.turn"))?;
    turn.lock()?;
    compiler.keep_only(&open);
    assert_eq!(stands(), [true, false]);
    drop(turn);
    compiler.keep_only(&open);
    assert_eq!(stands(), [false, false]);
    Ok(())
}

/// Break: let one folder that does not go keep those behind it.
#[test]
fn a_folder_that_does_not_go_keeps_no_other() -> Outcome {
    let world = tempfile::tempdir()?;
    let compiler = compiler(world.path(), &["acme/station/7", "acme/station/8"])?;
    let entries = fs::read_dir(compiler.folder.join("acme/station"))?;
    let folders = entries
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    let [first, next] = folders.as_slice() else {
        return Err("two folders".into());
    };
    fs::set_permissions(first, Permissions::from_mode(0o555))?;
    compiler.keep_only(&[("acme/station".parse()?, Some([].into()))].into());
    fs::set_permissions(first, Permissions::from_mode(0o755))?;
    assert!(first.exists(), "nothing in it may be removed");
    assert!(!next.exists());
    Ok(())
}

/// Breaks: read what a command points at as our own code; begin it with what another change left there; have its last commit
/// begin anew; or leave anything of it.
#[test]
fn a_change_that_a_command_points_at_builds_as_other_people_s_and_goes() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = ["acme/station/main", "acme/station/pointed"];
    let compiler = compiler(world.path(), &left)?;
    let target = |of: &str| compiler.folder.join(of).join("target");
    fs::write(target(left[0]).join("main"), "")?;
    fs::write(target(left[1]).join("another"), "")?;
    let program = world.path().join("co");
    let does = r#"finds=$(ls "$3/target"); touch "$3/target/one"; never $finds $6"#;
    fs::write(&program, script(does))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler
    };
    let made = |digit: &str, first| -> Result<Unmade, Box<dyn Error>> {
        let at = (Place::Pointed { first }, Pace::Awaited);
        let commit = digit.repeat(40).parse()?;
        let made = compiler.index(&"acme/station".parse()?, at, world.path(), &commit);
        Ok(made.expect_err("no commit"))
    };
    let says = |says: &str| Unmade::ByCommit(says.to_owned());
    assert_eq!(made("a", true)?, says("main --others"));
    assert_eq!(made("b", false)?, says("main one --others"));
    compiler.let_pointed_go(&"acme/station".parse()?);
    assert!(!compiler.folder.join(left[1]).exists());
    assert!(compiler.folder.join(left[0]).exists());
    Ok(())
}

/// Breaks: build a folder at its own path, where cargo compiles each package again; leave it at the common one; or lose, or
/// mix up, one whose daemon ended while it stood there.
#[test]
fn each_folder_of_a_repository_builds_at_one_path() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = ["acme/station/main", "acme/station/7"];
    let compiler = compiler(world.path(), &left)?;
    for folder in left {
        let of = folder.rsplit('/').next().unwrap_or(folder);
        fs::write(compiler.folder.join(folder).join("target").join(of), "")?;
    }
    // In the place of the program that compiles: it tells where it builds and what it finds there.
    let program = world.path().join("co");
    fs::write(
        &program,
        script("never $(basename \"$3\") $(ls \"$3/target\")"),
    )?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler
    };
    let commit = "a".repeat(40).parse()?;
    let made = |place| -> Result<Unmade, Box<dyn Error>> {
        let at = (place, Pace::Awaited);
        let made = compiler.index(&"acme/station".parse()?, at, world.path(), &commit);
        Ok(made.expect_err("no commit"))
    };
    let at = |finds: &str| Unmade::ByCommit(format!("building {finds}"));
    assert_eq!(made(Place::Main)?, at("main"));
    assert_eq!(made(Place::Request(7))?, at("7"));
    // As a daemon leaves it that ends while 7 builds.
    let station = compiler.folder.join("acme/station");
    let begun = || -> Outcome {
        symlink("7.stop", station.join("building.stop"))?;
        Ok(fs::rename(station.join("7"), station.join("building"))?)
    };
    begun()?;
    assert_eq!(made(Place::Main)?, at("main"));
    assert_eq!(made(Place::Request(7))?, at("7"));
    begun()?;
    compiler.keep_only(&[("acme/station".parse()?, Some([7].into()))].into());
    let stands = ["main", "7", "building"].map(|name| station.join(name).exists());
    assert_eq!(stands, [true, true, false]);
    // As one leaves it that ends before the folder stands there.
    symlink("7.stop", station.join("building.stop"))?;
    assert_eq!(made(Place::Main)?, at("main"));
    Ok(())
}

/// Names the folder of the daemon that a test starts as a program of its own, to end it in the middle of a build.
const DAEMON: &str = "CO_TEST_BUILDING_DAEMON";

/// A daemon that ends while a build of its goes on.
struct Cut {
    world: TempDir,
}

impl Cut {
    /// Where the build notes its pid as it begins, once for each that begins.
    fn begun(&self) -> PathBuf {
        self.world.path().join("begun")
    }

    /// A pipe with a name, where the next build tells that it begins: whoever reads it waits for that.
    fn told(&self) -> io::Result<PathBuf> {
        let told = self.world.path().join("told");
        mkfifo(&told, Mode::S_IRUSR | Mode::S_IWUSR)?;
        Ok(told)
    }

    fn compiler(world: &Path) -> Result<OwnCompiler, Box<dyn Error>> {
        Ok(OwnCompiler {
            program: world.join("co"),
            clippy: carried("a clippy")?,
            ..compiler(world, &[])?
        })
    }

    fn asks(world: &Path, place: Place, digit: &str) -> Result<Unmade, Box<dyn Error>> {
        let made = Cut::compiler(world)?.index(
            &"acme/station".parse()?,
            (place, Pace::Awaited),
            world,
            &digit.repeat(40).parse()?,
        );
        Ok(made.expect_err("no commit"))
    }

    /// In the test `test`: a daemon has the head `a` of `place` built and is killed, with its process group, as launchd does
    /// it. None in that daemon itself.
    fn of(test: &str, place: Place) -> Result<Option<Cut>, Box<dyn Error>> {
        if let Some(world) = env::var_os(DAEMON) {
            Cut::asks(Path::new(&world), place, "a")?;
            return Ok(None);
        }
        let cut = Cut {
            world: tempfile::tempdir()?,
        };
        let world = cut.world.path();
        let program = world.join("co");
        // It goes on until the file `end` is there, or until it is stopped.
        let does = "echo $$ >> begun\necho > told\nwhile [ ! -e end ] && [ ! -e \"$3.stop\" ]; do sleep 0.01; done\n[ -e \"$3.stop\" ] && [ ! -e end ] && exit 1\n. ./end";
        fs::write(&program, script(does))?;
        fs::set_permissions(&program, Permissions::from_mode(0o755))?;
        let told = cut.told()?;
        let mut daemon = Command::new(env::current_exe()?)
            .args(["--exact", test, "--nocapture"])
            .env(DAEMON, world)
            .stdout(Stdio::null())
            .process_group(0)
            .spawn()?;
        fs::read(&told)?;
        fs::remove_file(&told)?;
        killpg(Pid::from_raw(daemon.id().cast_signed()), Signal::SIGKILL)?;
        daemon.wait()?;
        Ok(Some(cut))
    }

    /// The pid of each build that began.
    fn pids(&self) -> io::Result<Vec<String>> {
        let begun = fs::read_to_string(self.begun())?;
        Ok(begun.lines().map(str::to_owned).collect())
    }

    fn ends(&self) -> io::Result<()> {
        self.ends_by("never $$")
    }

    /// Has each build do `last` and end.
    fn ends_by(&self, last: &str) -> io::Result<()> {
        self.world.path().join("end").replace_with(last.as_bytes())
    }

    fn runs(pid: &str) -> Result<bool, ParseIntError> {
        Ok(kill(Pid::from_raw(pid.parse()?), None).is_ok())
    }
}

/// Breaks: let a build end with its daemon; begin it again; or lose what came of it, by its end before the next daemon asks
/// or after.
#[test]
fn a_build_outlives_its_daemon_and_the_next_one_takes_what_came_of_it() -> Outcome {
    let name =
        "compiler::a_build_outlives_its_daemon_and_the_next_one_takes_what_came_of_it";
    for ended_before in [true, false] {
        let Some(cut) = Cut::of(name, Place::Request(7))? else {
            return Ok(());
        };
        let world = cut.world.path();
        let pids = cut.pids()?;
        let [pid] = pids.as_slice() else {
            return Err(format!("one build: {pids:?}").into());
        };
        assert!(Cut::runs(pid)?, "the daemon is dead, and it goes on");
        let made = thread::scope(|scope| {
            let next = (!ended_before)
                .then(|| scope.spawn(|| Cut::asks(world, Place::Request(7), "a").ok()));
            cut.ends()?;
            let Some(next) = next else {
                return Cut::asks(world, Place::Request(7), "a");
            };
            let made = next.join().map_err(|_| "it panicked")?;
            made.ok_or_else(|| "no answer".into())
        })?;
        assert_eq!(made, Unmade::ByCommit(pid.clone()), "{ended_before}");
        assert_eq!(cut.pids()?.len(), 1, "it was started once alone");
        let again = Cut::asks(world, Place::Request(7), "b")?;
        let pids = cut.pids()?;
        assert_eq!(pids.len(), 2, "another commit is built");
        assert_eq!(again, Unmade::ByCommit(pids[1].clone()));
        let beside = fs::read_dir(world.join("compiled/acme/station"))?;
        assert_eq!(beside.count(), 1, "the folder of 7 alone");
    }
    Ok(())
}

/// Break: name the clippy by its bytes, which differ in the next version though its source is the same, and what came of a
/// build is thrown away.
#[test]
fn what_came_of_a_build_serves_a_version_whose_clippy_was_built_once_more() -> Outcome {
    let name = "compiler::what_came_of_a_build_serves_a_version_whose_clippy_was_built_once_more";
    let Some(cut) = Cut::of(name, Place::Main)? else {
        return Ok(());
    };
    let world = cut.world.path();
    let compiler = Cut::compiler(world)?;
    let next = OwnCompiler {
        clippy: Carried {
            packed: saying("a clippy, built once more")?,
            ..compiler.clippy
        },
        ..compiler
    };
    cut.ends()?;
    let at = (Place::Main, Pace::Awaited);
    let commit = "a".repeat(40).parse()?;
    let made = next.index(&"acme/station".parse()?, at, world, &commit);
    let pids = cut.pids()?;
    assert_eq!(pids.len(), 1, "it was started once alone");
    assert_eq!(
        made.expect_err("no commit"),
        Unmade::ByCommit(pids[0].clone())
    );
    Ok(())
}

/// Breaks: take what came of another commit; a failure that may have passed since; an index that another version of this
/// program wrote; or what a build gave that got other folders of this machine.
#[test]
fn what_another_try_may_answer_otherwise_is_built_again() -> Outcome {
    let name = "compiler::what_another_try_may_answer_otherwise_is_built_again";
    let (none, one) = (r#""lent":[]"#, r#""lent":["--starts=/tools"]"#);
    for (digit, passing, told) in [
        ("b", false, None),
        ("a", true, None),
        ("a", false, Some((MAKER, "another maker"))),
        ("a", false, Some((none, one))),
    ] {
        let Some(cut) = Cut::of(name, Place::Request(7))? else {
            return Ok(());
        };
        let world = cut.world.path();
        if passing {
            cut.ends_by(r#"printf '{"not-now":"no network"}' > "$came""#)?;
        } else if let Some((told, otherwise)) = told {
            let asked = world.join("compiled/acme/station/7.asked");
            let text = fs::read_to_string(&asked)?;
            let other = text.replace(told, otherwise);
            assert_ne!(text, other);
            asked.replace_with(other.as_bytes())?;
            cut.ends()?;
        } else {
            cut.ends()?;
        }
        Cut::asks(world, Place::Request(7), digit)?;
        assert_eq!(cut.pids()?.len(), 2, "{digit} {passing}");
    }
    Ok(())
}

/// Break: wait for a build that died, or take it for one that ended.
#[test]
fn a_build_that_died_after_its_daemon_is_built_again() -> Outcome {
    let name = "compiler::a_build_that_died_after_its_daemon_is_built_again";
    let Some(cut) = Cut::of(name, Place::Request(7))? else {
        return Ok(());
    };
    kill(Pid::from_raw(cut.pids()?[0].parse()?), Signal::SIGKILL)?;
    cut.ends()?;
    let made = Cut::asks(cut.world.path(), Place::Request(7), "a")?;
    let pids = cut.pids()?;
    assert_eq!(pids.len(), 2);
    assert_eq!(made, Unmade::ByCommit(pids[1].clone()));
    Ok(())
}

/// Break: have a request of ours wait for the build of a stranger's head that no thread of this daemon knows of.
#[test]
fn a_stranger_s_build_of_a_dead_daemon_gives_way_to_ours() -> Outcome {
    let name = "compiler::a_stranger_s_build_of_a_dead_daemon_gives_way_to_ours";
    let Some(cut) = Cut::of(name, Place::Stranger(8))? else {
        return Ok(());
    };
    let world = cut.world.path();
    let told = cut.told()?;
    let ours = thread::scope(|scope| {
        let ours = scope.spawn(|| Cut::asks(world, Place::Request(7), "b").ok());
        // The one of ours begins once that of the stranger ended, which nothing but its stop does.
        fs::read(&told)?;
        cut.ends()?;
        ours.join().map_err(|_| io::Error::other("it panicked"))
    })?;
    assert_eq!(ours, Some(Unmade::ByCommit(cut.pids()?[1].clone())));
    Ok(())
}

/// Breaks: remove under a build the clippy that it compiles with, once another version of this program lays its own; or its
/// folder, once its repository is out of work. Or keep either after its end.
#[test]
fn what_a_build_needs_stays_until_its_end() -> Outcome {
    let name = "compiler::what_a_build_needs_stays_until_its_end";
    let Some(cut) = Cut::of(name, Place::Main)? else {
        return Ok(());
    };
    let next = OwnCompiler {
        clippy: carried("the next clippy")?,
        ..Cut::compiler(cut.world.path())?
    };
    let at = (Place::Main, Pace::Awaited);
    let build = |repo: &str| -> Outcome {
        let commit = "a".repeat(40).parse()?;
        let made = next.index(&repo.parse()?, at, cut.world.path(), &commit);
        made.map(drop).expect_err("no commit");
        Ok(())
    };
    let clippies = || -> io::Result<usize> {
        let laid = fs::read_dir(&next.folder)?.collect::<io::Result<Vec<_>>>()?;
        // Each with the program that stands before it.
        Ok(laid.iter().filter(|entry| entry.path().is_file()).count() / 2)
    };
    let station = next.folder.join("acme/station");
    next.keep_only(&[("acme/yard".parse()?, Some([].into()))].into());
    assert!(station.join("building").exists());
    // A build of another repository waits for nothing, but ends at once where it is told to.
    fs::create_dir_all(next.folder.join("acme/yard"))?;
    fs::write(next.folder.join("acme/yard/main.stop"), "")?;
    build("acme/yard")?;
    assert_eq!(clippies()?, 2, "that of the build and the next one's");
    cut.ends()?;
    build("acme/station")?;
    let last = OwnCompiler {
        clippy: carried("the last clippy")?,
        ..Cut::compiler(cut.world.path())?
    };
    let commit = "a".repeat(40).parse()?;
    let made = last.index(&"acme/yard".parse()?, at, cut.world.path(), &commit);
    made.map(drop).expect_err("no commit");
    assert_eq!(clippies()?, 1);
    last.keep_only(&[("acme/yard".parse()?, Some([].into()))].into());
    assert!(!station.exists());
    Ok(())
}

/// Break: let two builds of one repository go on at once, each at the common path.
#[test]
fn two_builds_of_a_repository_follow_each_other() -> Outcome {
    let world = tempfile::tempdir()?;
    // In the place of the program that compiles: a folder that is there already refuses the second.
    let program = world.path().join("co");
    let alone = world.path().join("alone");
    let does = format!(
        "mkdir {0} || never beside another\nsleep 0.2\nrmdir {0}\nnever alone",
        alone.display()
    );
    fs::write(&program, script(&does))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler(world.path(), &["acme/station/main"])?
    };
    let (repo, commit) = ("acme/station".parse()?, "a".repeat(40).parse()?);
    let made =
        |place| compiler.index(&repo, (place, Pace::Awaited), world.path(), &commit);
    let (ours, theirs) = thread::scope(|scope| {
        let theirs = scope.spawn(|| made(Place::Stranger(8)));
        (made(Place::Request(7)), theirs.join())
    });
    let alone = Unmade::ByCommit("alone".to_owned());
    assert_eq!(ours.expect_err("no commit"), alone);
    assert_eq!(theirs.expect("it ended").expect_err("no commit"), alone);
    Ok(())
}

/// Breaks: begin the build of a stranger's head anywhere but at main's; let it stay; or begin that of ours anew each time.
#[test]
fn a_stranger_s_build_begins_at_main_s_each_time() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = ["acme/station/main", "acme/station/7", "acme/station/8"];
    let compiler = compiler(world.path(), &left)?;
    for folder in left {
        let of = folder.rsplit('/').next().unwrap_or(folder);
        fs::write(compiler.folder.join(folder).join("target").join(of), "")?;
    }
    // In the place of the program that compiles: it tells as the fault of the commit what it finds, and leaves something.
    let program = world.path().join("co");
    fs::write(
        &program,
        script("finds=$(ls \"$3/target\")\ntouch \"$3/target/more\"\nnever $finds"),
    )?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler
    };
    let commit = "a".repeat(40).parse()?;
    let repo = "acme/station".parse()?;
    for (place, finds) in [
        (Place::Request(7), "7"),
        (Place::Request(7), "7 more"),
        (Place::Stranger(8), "main"),
        (Place::Stranger(8), "main"),
    ] {
        let at = (place, Pace::Awaited);
        let why = compiler
            .index(&repo, at, world.path(), &commit)
            .expect_err("no commit");
        assert_eq!(why, Unmade::ByCommit(finds.to_owned()), "{place:?}");
    }
    let stands = left.map(|folder| compiler.folder.join(folder).exists());
    assert_eq!(stands, [true, true, false]);
    Ok(())
}

/// Breaks: let a build go on that is told to stop; remove its folder while it goes on; tell it as one that failed; begin the same commit anew after it; or begin
/// a newer one, or one after a build that ended, in the folder that it left.
#[test]
fn a_stopped_build_goes_on_for_the_same_commit_alone() -> Outcome {
    let world = tempfile::tempdir()?;
    let compiler = compiler(world.path(), &["acme/station/main"])?;
    fs::write(compiler.folder.join("acme/station/main/target/main"), "")?;
    // In the place of the program that compiles: it tells what it finds, leaves something and goes on until it is stopped or the
    // test is gone, whether or not somebody read that it began.
    let program = world.path().join("co");
    let goes_on = world.path().join("goes-on");
    // A pipe with a name: whoever reads it waits until the build began.
    let begun = world.path().join("begun");
    let piped = Command::new("mkfifo").arg(&begun).status()?;
    assert!(piped.success());
    fs::write(
        &program,
        script(&format!(
            "finds=$(ls \"$3/target\")\ntouch \"$3/target/more\"\n[ -e {0} ] && {{ echo > {1} & }}\nwhile [ -e {0} ] && [ ! -e \"$3.stop\" ] && kill -0 $PPID; do sleep 0.01; done\nkill $! 2> /dev/null\nnever $finds",
            goes_on.display(),
            begun.display()
        )),
    )?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler
    };
    let repo = "acme/station".parse()?;
    let made = |digit: &str| -> Result<Unmade, Box<dyn Error>> {
        let commit = digit.repeat(40).parse()?;
        let at = (Place::Stranger(8), Pace::AtLeisure);
        let made = compiler.index(&repo, at, world.path(), &commit);
        Ok(made.expect_err("no commit"))
    };
    let stopped = |digit: &str| -> Outcome {
        fs::write(&goes_on, "")?;
        thread::scope(|scope| {
            scope.spawn(|| {
                fs::read(&begun).expect("it began");
                // A pass meanwhile leaves the folder where it builds.
                compiler.keep_only(&[(repo.clone(), Some([8].into()))].into());
                compiler.stop(&repo, 8);
            });
            assert_eq!(made(digit)?, Unmade::Stopped);
            Ok::<(), Box<dyn Error>>(())
        })?;
        Ok(fs::remove_file(&goes_on)?)
    };
    let finds = |what: &str| Unmade::ByCommit(what.to_owned());
    stopped("a")?;
    assert_eq!(made("a")?, finds("main more"));
    assert_eq!(made("a")?, finds("main"));
    stopped("a")?;
    assert_eq!(made("b")?, finds("main"));
    // One that is told to stop before it begins.
    compiler.stop(&repo, 8);
    assert_eq!(made("b")?, Unmade::Stopped);
    assert_eq!(made("b")?, finds("main"));
    let left = fs::read_dir(compiler.folder.join("acme/station"))?.count();
    assert_eq!(left, 1, "main's alone");
    Ok(())
}

/// Breaks: read the commit of main that a stranger's head is compared with as other people's, whose names are cut; read their
/// head as ours; or build that commit in main's folder.
#[test]
fn what_a_stranger_s_head_is_compared_with_is_read_as_ours() -> Outcome {
    let world = tempfile::tempdir()?;
    // In the place of the program that compiles: it tells the folder and what is asked of it beside the commit.
    let program = world.path().join("co");
    // The folder's own name is that of the file which stops its build.
    fs::write(
        &program,
        script("never $(basename \"$(readlink \"$3.stop\")\" .stop) $6"),
    )?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler(world.path(), &[])?
    };
    let commit = "a".repeat(40).parse()?;
    for (place, asked) in [
        (Place::Main, "main"),
        (Place::StrangersBase(8), "8"),
        (Place::Stranger(8), "8 --others"),
    ] {
        let at = (place, Pace::AtLeisure);
        let made = compiler.index(&"acme/station".parse()?, at, world.path(), &commit);
        assert_eq!(
            made.expect_err("no commit"),
            Unmade::ByCommit(asked.to_owned())
        );
    }
    Ok(())
}

/// Break: forget a stop that comes as the build of the commit of main ends, with which the head's build begins beside ours.
#[test]
fn a_stop_at_the_end_of_the_first_build_stops_the_head_s() -> Outcome {
    let world = tempfile::tempdir()?;
    // In the place of the program that compiles: it is told to stop once it has the index.
    let program = world.path().join("co");
    let does = r#"printf '{"commit":"%s","items":[]}' "$4" > "${5%.came}.index"
printf '"index"' > "$5"
[ -n "$6" ] || touch "$3.stop""#;
    fs::write(&program, script(does))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler(world.path(), &[])?
    };
    let made = |place, digit: &str| -> Result<Option<Unmade>, Box<dyn Error>> {
        let commit = digit.repeat(40).parse()?;
        let at = (place, Pace::AtLeisure);
        let repo = "acme/station".parse()?;
        Ok(compiler.index(&repo, at, world.path(), &commit).err())
    };
    assert_eq!(made(Place::StrangersBase(8), "a")?, None);
    assert_eq!(made(Place::Stranger(8), "b")?, Some(Unmade::Stopped));
    assert_eq!(made(Place::Stranger(8), "b")?, None);
    Ok(())
}

/// Breaks: try a stranger's code again that ended this program, or never one that lacked the network; take a line of its
/// log for the reason; or hide the signal that ended it.
#[test]
fn a_stranger_s_build_is_tried_again_for_the_network_alone() -> Outcome {
    let world = tempfile::tempdir()?;
    let program = world.path().join("co");
    let commit = "a".repeat(40).parse()?;
    let made = |does: &str, place| -> Result<Unmade, Box<dyn Error>> {
        fs::write(&program, script(does))?;
        fs::set_permissions(&program, Permissions::from_mode(0o755))?;
        let compiler = OwnCompiler {
            program: program.clone(),
            ..compiler(world.path(), &[])?
        };
        let at = (place, Pace::AtLeisure);
        let made = compiler.index(&"acme/station".parse()?, at, world.path(), &commit);
        Ok(made.expect_err("no commit"))
    };
    let said = |what: &str| what.to_owned();
    let theirs = Place::Stranger(8);
    let no_network = made(r#"printf '{"not-now":"no network"}' > "$came""#, theirs)?;
    assert_eq!(no_network, Unmade::ForNow(said("no network")));
    let broke = "echo it broke >&2; exit 1";
    assert_eq!(made(broke, theirs)?, Unmade::ByCommit(said("it broke")));
    assert_eq!(
        made(broke, Place::Request(7))?,
        Unmade::ForNow(said("it broke"))
    );
    let step =
        "echo '2026-12-27T22:01:13Z  INFO co_callers::fence: a fenced step ended' >&2";
    for (end, why) in [
        ("kill -9 $$", "signal 9 ended the build"),
        ("exit 1", "the build ended without a word"),
        ("echo it broke >&2; exit 1", "it broke"),
    ] {
        let made = made(&format!("{step}; {end}"), Place::Main)?;
        assert_eq!(made, Unmade::ForNow(said(why)));
    }
    Ok(())
}

/// Breaks: try a stranger's code again that takes too long; or never ours, which a busy machine may hold up.
#[test]
fn a_build_that_takes_too_long_is_tried_again_for_ours_alone() -> Outcome {
    let world = tempfile::tempdir()?;
    let program = world.path().join("co");
    fs::write(&program, "#!/bin/sh\nexec sleep 60\n")?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        longest: Duration::from_millis(200),
        ..compiler(world.path(), &[])?
    };
    let made = |place| -> Result<Unmade, Box<dyn Error>> {
        let (repo, commit) = ("acme/station".parse()?, "a".repeat(40).parse()?);
        let made = compiler.index(&repo, (place, Pace::AtLeisure), world.path(), &commit);
        Ok(made.expect_err("no commit"))
    };
    let late = "the code takes longer to read than a build may";
    assert_eq!(made(Place::Stranger(8))?, Unmade::ByCommit(late.to_owned()));
    let ours = made(Place::Request(7))?;
    assert!(matches!(ours, Unmade::ForNow(_)), "{ours:?}");
    Ok(())
}

/// What a program carries that was built without a clippy.
const NO_CLIPPY: Carried = Carried {
    packed: &[],
    code: "none",
    target: "here",
    profile: "test",
};

/// A clippy that says `said`, built from a source of its own.
fn carried(said: &str) -> Result<Carried, Box<dyn Error>> {
    Ok(Carried {
        packed: saying(said)?,
        code: said.replace(' ', "-").leak(),
        ..NO_CLIPPY
    })
}

/// `said` by a program, packed by gzip.
fn saying(said: &str) -> Result<&'static [u8], Box<dyn Error>> {
    let mut packed = GzEncoder::new(Vec::new(), Compression::default());
    write!(packed, "#!/bin/sh\necho {said}\n")?;
    Ok(packed.finish()?.leak())
}

/// Breaks: start a build without the clippy that the program carries, or with that of the version before; keep what a version
/// left; or lay it where a build may write.
#[test]
fn a_build_gets_the_clippy_that_the_program_carries() -> Outcome {
    let world = tempfile::tempdir()?;
    // In the place of the program that compiles: it tells as the fault of the commit what the clippy says.
    let program = world.path().join("co");
    fs::write(&program, script("never $(\"$CO_CLIPPY\")"))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let commit = "a".repeat(40).parse()?;
    for said in ["the first", "the first", "the next"] {
        let compiler = OwnCompiler {
            program: program.clone(),
            clippy: carried(said)?,
            ..compiler(world.path(), &[])?
        };
        let why = compiler
            .index(
                &"acme/station".parse()?,
                (Place::Main, Pace::Awaited),
                world.path(),
                &commit,
            )
            .expect_err("no commit");
        assert_eq!(why, Unmade::ByCommit(said.to_owned()));
        let entries = fs::read_dir(&compiler.folder)?.collect::<Result<Vec<_>, _>>()?;
        let files = entries.iter().filter(|entry| entry.path().is_file());
        assert_eq!(files.count(), 2, "beside the folders that builds write in");
    }
    Ok(())
}

/// Breaks: start the program before the compiler by a path that another version of this one has not, and cargo compiles all of
/// a workspace again; keep the path where the clippy is another, and what that finds is not looked for; leave a program
/// there that is no version of now; give one file two names, of which the sandbox may be told the other; or copy it for each
/// build.
#[test]
fn the_program_before_the_compiler_stays_at_one_path_as_long_as_the_clippy() -> Outcome {
    let world = tempfile::tempdir()?;
    let commit = "a".repeat(40).parse()?;
    let stands = |version: &str, clippy: &str| -> Result<String, Box<dyn Error>> {
        let program = world.path().join(format!("co-{version}"));
        let tells = format!("never {version} by $CO_BEFORE_COMPILER");
        fs::write(&program, script(&tells))?;
        fs::set_permissions(&program, Permissions::from_mode(0o755))?;
        let compiler = OwnCompiler {
            program: program.clone(),
            clippy: carried(clippy)?,
            ..compiler(world.path(), &[])?
        };
        let at = (Place::Main, Pace::Awaited);
        let builds = || -> Result<(String, u64), Box<dyn Error>> {
            let made =
                compiler.index(&"acme/station".parse()?, at, world.path(), &commit);
            let Unmade::ByCommit(why) = made.expect_err("no commit") else {
                return Err("it did not start".into());
            };
            let (says, path) = why.split_once(" by ").ok_or("no path")?;
            assert_eq!(says, version, "each version makes its own indexes");
            assert_eq!(fs::read(path)?, fs::read(&program)?, "{version}");
            let laid = fs::metadata(path)?;
            assert_eq!(laid.nlink(), 1, "it has one name");
            Ok((path.to_owned(), laid.ino()))
        };
        let first = builds()?;
        assert_eq!(builds()?, first, "it is laid once");
        Ok(first.0)
    };
    let first = stands("1", "one lint")?;
    assert_eq!(stands("2", "one lint")?, first);
    let other = stands("3", "two lints")?;
    assert_ne!(other, first);
    assert!(!Path::new(&first).exists());
    Ok(())
}

/// Breaks: pass over the clippy that somebody names, whose place may be written wrongly; take the one beside the program before
/// the one that it carries; or look for one where the program carries none.
#[test]
fn a_build_has_the_clippy_named_then_the_carried_one_then_the_one_beside() -> Outcome {
    let world = tempfile::tempdir()?;
    let laid = tempfile::tempdir()?;
    let beside = world.path().join("co-clippy-1.100.1");
    fs::write(&beside, "")?;
    let program = world.path().join("co");
    let plain = Env::default();
    let carries = carried("carried")?;
    let named = Env([("CO_CLIPPY".into(), "/no/clippy".into())].into());
    assert_eq!(
        carries.serves(&named, &program, laid.path())?,
        Path::new("/no/clippy")
    );
    let carried = carries.serves(&plain, &program, laid.path())?;
    assert_eq!(Command::new(carried).output()?.stdout, b"carried\n");
    assert_eq!(NO_CLIPPY.serves(&plain, &program, laid.path())?, beside);
    Ok(())
}

/// A repository whose build never ends, in the way that a daemon has it built.
#[cfg(target_os = "macos")]
struct Endless {
    world: TempDir,
    clone: PathBuf,
    commit: Sha,
    station: PathBuf,
    /// A pipe with a name, where a build may write: whoever reads it waits until the script runs, or the build ended.
    begun: PathBuf,
}

#[cfg(target_os = "macos")]
impl Endless {
    fn open() -> Result<Endless, Box<dyn Error>> {
        let world = tempfile::tempdir()?;
        let clone = world.path().join("station");
        fs::create_dir_all(clone.join("src"))?;
        clone.init("main");
        let package = "name = \"station\"\nversion = \"0.1.0\"\n";
        let manifest = format!("[package]\n{package}edition = \"2024\"\n");
        fs::write(clone.join("Cargo.toml"), manifest)?;
        let lock = format!("version = 4\n\n[[package]]\n{package}");
        fs::write(clone.join("Cargo.lock"), lock)?;
        fs::write(clone.join("src/lib.rs"), "")?;
        let left = ["acme/station/main", "acme/station/building"];
        let compiler = compiler(world.path(), &left)?;
        let station = compiler.folder.join("acme/station").canonicalize()?;
        let begun = station.join("building/target/begun");
        assert!(Command::new("mkfifo").arg(&begun).status()?.success());
        let script = format!(
            "fn main() {{\n    std::fs::write({begun:?}, std::process::id().to_string()).unwrap();\n    loop {{\n        std::thread::park();\n    }}\n}}\n"
        );
        fs::write(clone.join("build.rs"), script)?;
        let commit = clone.commit_all("a build that never ends").parse()?;
        symlink("7.stop", station.join("building.stop"))?;
        Ok(Endless {
            world,
            clone,
            commit,
            station,
            begun,
        })
    }

    /// The build, by this program with `more` words.
    fn make(&self, more: &[&str]) -> io::Result<std::process::Child> {
        let clippy = option_env!("TESTED_CLIPPY").unwrap_or(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../clippy/1.100.1/target/release/co-clippy"
        ));
        Command::new("/bin/sh")
            .args(["-c", "\"$@\"; ended=$?; : > \"$0\"; exit $ended"])
            .arg(&self.begun)
            .arg(env!("CARGO_BIN_EXE_co"))
            .args(["callers", "make"])
            .arg(self.station.join("building"))
            .arg(self.commit.as_str())
            .arg(self.came())
            .args(more)
            .env("CO_CLIPPY", clippy)
            .current_dir(&self.clone)
            .process_group(0)
            .spawn()
    }

    /// What tells what came of it.
    fn came(&self) -> PathBuf {
        self.station.join("7.came")
    }
}

/// Break: let a build of an index go on for ever where no daemon waits for it.
#[cfg(target_os = "macos")]
#[test]
fn a_build_ends_by_itself_once_it_took_too_long() -> Outcome {
    let endless = Endless::open()?;
    let mut make = endless.make(&["--longest", "5"])?;
    if !fs::read(&endless.begun)?.is_empty() {
        // Its script told its pid, so the end of the build comes after it.
        fs::read(&endless.begun)?;
    }
    assert_eq!(make.wait()?.code(), Some(1));
    assert!(!endless.came().exists(), "another try may give an index");
    LeftIn(&endless.station.join("building")).end()?;
    Ok(())
}

/// Break: let a folder come to the common path while a program of the build before, whose daemon ended, still runs and may
/// write there.
#[cfg(target_os = "macos")]
#[test]
fn what_a_dead_daemon_s_build_left_running_is_ended_first() -> Outcome {
    let endless = Endless::open()?;
    let (world, station) = (endless.world.path(), &endless.station);
    // In the place of the program that compiles: the folder of main has nothing to do with the one that went on.
    let program = world.join("co");
    fs::write(&program, script("never $(ls \"$3\")"))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler(world, &[])?
    };
    let mut make = endless.make(&[])?;
    let pid = fs::read_to_string(&endless.begun)?;
    // A build in the sandbox has a group of its own.
    killpg(Pid::from_raw(make.id().cast_signed()), Signal::SIGKILL)?;
    make.wait()?;
    assert!(!pid.is_empty(), "the build ended before its script ran");
    assert!(Cut::runs(&pid)?, "its watch is dead, and it goes on");
    let at = (Place::Main, Pace::Awaited);
    let repo = "acme/station".parse()?;
    let made = compiler.index(&repo, at, &endless.clone, &endless.commit);
    assert_eq!(
        made.expect_err("no commit"),
        Unmade::ByCommit("target".to_owned())
    );
    assert!(!Cut::runs(&pid)?);
    assert!(
        station.join("7/moment").exists(),
        "it has its own name again"
    );
    Ok(())
}

/// The compiler that reads the code lies in a folder of its own, also where another one stands first on `PATH`. Breaks: ask
/// rustup where it lies, or look a program of it up by its name.
#[cfg(target_os = "macos")]
#[test]
fn an_index_is_compiled_by_the_compiler_of_its_own_folder() -> Outcome {
    let world = tempfile::tempdir()?;
    let clone = world.path().join("station");
    fs::create_dir_all(clone.join("src"))?;
    clone.init("main");
    let package = "name = \"station\"\nversion = \"0.1.0\"\n";
    fs::write(
        clone.join("Cargo.toml"),
        format!("[package]\n{package}edition = \"2024\"\n"),
    )?;
    fs::write(
        clone.join("Cargo.lock"),
        format!("version = 4\n\n[[package]]\n{package}"),
    )?;
    fs::write(clone.join("src/lib.rs"), "pub fn depart() {}\n")?;
    let commit = clone.commit_all("a train").parse()?;
    let version = Compiler::SERVES.version();
    let sysroot = Command::new("rustc")
        .args([&format!("+{version}"), "--print", "sysroot"])
        .output()?;
    let sysroot = String::from_utf8(sysroot.stdout)?;
    let toolchains = OwnToolchains {
        folder: world.path().join("toolchains"),
        compiler: Compiler::SERVES,
        archives: &[],
    };
    fs::create_dir(&toolchains.folder)?;
    symlink(sysroot.trim(), toolchains.folder.join(version))?;
    let marks = world.path().join("marks");
    let rustups = world.path().join("home/.cargo/bin");
    fs::create_dir_all(&rustups)?;
    for name in ["cargo", "rustc", "rustup"] {
        let program = rustups.join(name);
        let marking =
            format!("#!/bin/sh\necho {name} >> '{}'\nexit 1\n", marks.display());
        fs::write(&program, marking)?;
        fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    }
    let mut env = Env::current();
    let path = env.0.remove(OsStr::new("PATH")).unwrap_or_default();
    let path = env::join_paths([rustups].into_iter().chain(env::split_paths(&path)))?;
    env.0.insert("PATH".into(), path.clone());
    env.0
        .insert("HOME".into(), world.path().join("home").into());
    env.0.insert("CO_CLIPPY".into(), TESTED.into());
    let compiler = OwnCompiler {
        env,
        program: env!("CARGO_BIN_EXE_co").into(),
        toolchains: Some(toolchains),
        ..compiler(world.path(), &[])?
    };
    let at = (Place::Main, Pace::AtLeisure);
    let index = compiler.index(&"acme/station".parse()?, at, &clone, &commit)?;
    assert_eq!(index.commit(), &commit);
    let made = world.path().canonicalize()?.join("made");
    fs::create_dir(&made)?;
    let make = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["callers", "make"])
        .arg(&made)
        .arg(commit.as_str())
        .arg(made.with_extension("came"))
        .args(["--toolchain", sysroot.trim()])
        .env("PATH", path)
        .env("CO_CLIPPY", TESTED)
        .current_dir(&clone)
        .status()?;
    assert!(make.success());
    assert!(made.with_extension("index").exists());
    assert!(!marks.exists(), "{}", fs::read_to_string(&marks)?);
    Ok(())
}

/// The daemon's own way, with the real compiler and by a link, as `co update` leaves one. Breaks: have cargo call the link,
/// which the sandbox starts no program behind; have it call another program than this one; read the folder's
/// files in place of the commit's; compile outside of the sandbox; hand a build script the
/// daemon's tokens; keep what a commit left that does not compile for an index; or tell more than its first error.
#[cfg(target_os = "macos")]
#[test]
fn this_program_compiles_the_index_of_a_commit() -> Outcome {
    let world = tempfile::tempdir()?;
    let clone = world.path().join("station");
    fs::create_dir_all(clone.join("src"))?;
    clone.init("main");
    let outside = world.path().join("outside");
    fs::write(&outside, "a secret")?;
    fs::write(
        clone.join("Cargo.toml"),
        "[package]\nname = \"station\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )?;
    fs::write(
        clone.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"station\"\nversion = \"0.1.0\"\n",
    )?;
    fs::write(
        clone.join("src/main.rs"),
        "fn main() {\n    depart();\n}\n\nfn depart() {}\n",
    )?;
    fs::write(
        clone.join("build.rs"),
        format!(
            "fn main() {{\n    assert!(std::env::var_os(\"STATION_TOKEN\").is_none());\n    assert!(std::fs::read({outside:?}).is_err());\n}}\n"
        ),
    )?;
    let good = clone.commit_all("a train").parse()?;
    fs::write(clone.join("src/main.rs"), "fn main() {\n    arrive();\n}\n")?;
    let bad = clone.commit_all("a call of nothing").parse()?;
    let mut env = Env::current();
    env.0.insert("STATION_TOKEN".into(), "a secret".into());
    env.0.insert("CO_CLIPPY".into(), TESTED.into());
    let link = world.path().join("co-current");
    symlink(env!("CARGO_BIN_EXE_co"), &link)?;
    let compiler = OwnCompiler {
        env,
        program: link,
        ..compiler(world.path(), &[])?
    };
    let repo = "acme/station".parse()?;
    let index = compiler.index(&repo, (Place::Main, Pace::AtLeisure), &clone, &good)?;
    assert_eq!(index.commit(), &good);
    let written = String::from_utf8(index.written()?)?;
    assert!(written.contains("depart"), "{written}");
    let left = compiler.folder.join("acme/station/main");
    assert!(left.exists(), "the next build goes on from this one");
    let why = compiler
        .index(&repo, (Place::Request(7), Pace::Awaited), &clone, &bad)
        .expect_err("it calls nothing");
    assert_eq!(
        why,
        Unmade::ByCommit("error[E0425]: cannot find function `arrive` in this scope, at src/main.rs:2:5".to_owned())
    );
    let why = compiler
        .index(&repo, (Place::Stranger(8), Pace::Awaited), &clone, &bad)
        .expect_err("it calls nothing");
    let ours = "error: the code does not compile here, without a network";
    assert_eq!(why, Unmade::ByCommit(ours.to_owned()), "a stranger's");
    let own = compiler.folder.join("acme/station/7/target");
    assert!(own.exists(), "it began as a copy of main's");
    Ok(())
}

/// Breaks: leave the source, the system or the way of building out of the clippy's name; have a second build of it take the
/// place of the first, which cargo may be starting; or take for it what a daemon left that ended while it wrote.
#[test]
fn a_clippy_is_laid_whole_and_once_for_each_that_is_built_otherwise() -> Outcome {
    let world = tempfile::tempdir()?;
    let laid = |clippy: Carried| -> Result<(PathBuf, Vec<u8>), Box<dyn Error>> {
        let at = clippy.serves(&Env::default(), Path::new("co"), world.path())?;
        let says = Command::new(&at).output()?.stdout;
        Ok((at, says))
    };
    let first = carried("one lint")?;
    let (at, _) = laid(first)?;
    fs::remove_file(&at)?;
    fs::write(at.with_extension("half"), "#!/bin/sh\necho one")?;
    assert_eq!(laid(first)?, (at.clone(), b"one lint\n".to_vec()));
    let once_more = Carried {
        packed: saying("one lint, built once more")?,
        ..first
    };
    assert_eq!(laid(once_more)?, (at.clone(), b"one lint\n".to_vec()));
    let cut_short = Carried {
        packed: &first.packed[..first.packed.len() / 2],
        code: "cut-short",
        ..first
    };
    assert!(laid(cut_short).is_err());
    let left = fs::read_dir(world.path())?.collect::<io::Result<Vec<_>>>()?;
    let named = left
        .iter()
        .filter(|entry| entry.path().extension().is_none());
    assert_eq!(named.count(), 0, "no part of it has its name");
    for other in [
        carried("two lints")?,
        Carried {
            target: "elsewhere",
            ..first
        },
        Carried {
            profile: "otherwise",
            ..first
        },
    ] {
        assert_ne!(laid(other)?.0, at, "{other:?}");
    }
    Ok(())
}

/// Breaks: compile again, for another version of this program, what the same clippy read; or keep what a clippy said once
/// another one serves.
#[cfg(target_os = "macos")]
#[test]
fn another_version_compiles_nothing_again_and_another_clippy_all() -> Outcome {
    let world = tempfile::tempdir()?;
    let clone = world.path().join("station");
    fs::create_dir_all(clone.join("src"))?;
    clone.init("main");
    let manifest =
        "[package]\nname = \"station\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let lock = "version = 4\n\n[[package]]\nname = \"station\"\nversion = \"0.1.0\"\n";
    fs::write(clone.join("Cargo.toml"), manifest)?;
    fs::write(clone.join("Cargo.lock"), lock)?;
    fs::write(clone.join("src/main.rs"), "fn main() {}\n")?;
    let commit = clone.commit_all("a train").parse()?;
    // The same clippy under two names.
    let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
    packed.write_all(&fs::read(TESTED)?)?;
    let one = Carried {
        packed: packed.finish()?.leak(),
        ..NO_CLIPPY
    };
    let two = Carried {
        code: "another source",
        ..one
    };
    // What each crate left, with the time at which it was compiled.
    let left = |version: &str,
                clippy|
     -> Result<BTreeMap<PathBuf, SystemTime>, Box<dyn Error>> {
        let program = world.path().join(format!("co-{version}"));
        fs::copy(env!("CARGO_BIN_EXE_co"), &program)?;
        fs::write(Settings::made_note(&program), env!("CARGO_BIN_EXE_co"))?;
        let compiler = OwnCompiler {
            program,
            clippy,
            ..compiler(world.path(), &[])?
        };
        let at = (Place::Main, Pace::Awaited);
        compiler.index(&"acme/station".parse()?, at, &clone, &commit)?;
        let mut left = BTreeMap::new();
        let mut folders = vec![compiler.folder.join("acme/station/main/target")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|ending| ending == "facts") {
                    let made = fs::metadata(&path)?.modified()?;
                    left.insert(path, made);
                }
            }
        }
        Ok(left)
    };
    let first = left("1", one)?;
    assert!(!first.is_empty(), "the clippy left facts");
    assert_eq!(left("2", one)?, first);
    let of_other = left("2", two)?;
    let anew = of_other
        .iter()
        .filter(|(path, made)| first.get(*path) != Some(made));
    assert_eq!(anew.count(), first.len());
    Ok(())
}

/// A commit of a repository `station` in `world`.
fn station(world: &Path) -> Result<Sha, Box<dyn Error>> {
    let station = world.join("station");
    fs::create_dir(&station)?;
    station.init("main");
    fs::write(station.join("lib.rs"), "")?;
    Ok(station.commit_all("a station").parse()?)
}

/// Breaks: give a folder that members write, one that the lock closes or that holds such a place, the home folder, or what co
/// keeps; or judge a link by its own name; let a
/// line change a variable of the sandbox; or give a stranger's build the folders of files.
#[test]
fn a_build_gets_the_folders_that_the_machine_opens_to_it() -> Outcome {
    let world = tempfile::tempdir()?;
    let path = world.path().canonicalize()?;
    let compiler = compiler(&path, &[])?;
    let home = compiler.home.path().to_owned();
    for folder in [
        "build",
        "tools/bin",
        "files",
        "open",
        "closed/below",
        "above/closed",
        "later",
        "deep/in",
        ".local/state/co/x",
    ] {
        fs::create_dir_all(home.join(folder))?;
    }
    fs::write(home.join("deep/in/shut.txt"), "")?;
    symlink(home.join("closed/below"), home.join("led"))?;
    fs::write(
        compiler.build.path().join("shell.toml"),
        r#"[lock]
on = true
who = { only = ["one"] }
places = ["~/closed", "~/above/closed", "~/later/closed", "~/deep/*/shut.txt"]
kept = ["~/tools", "~/files", "~/closed", "~/above", "~/later", "~/deep", "~/led", "~/gone", "~/.local"]
"#,
    )?;
    let table = |text: &str| -> Result<Given, Box<dyn Error>> {
        fs::write(compiler.build.path().join("compiles.toml"), text)?;
        Ok(Machine::of(&compiler.build)?.given(&compiler.build, &compiler.home)?)
    };
    let given = table("starts = [\"~/tools/bin\"]\n[reads]\nTOLD_FILES = \"~/files\"\n")?;
    assert!(given.refused.is_empty(), "{:?}", given.refused);
    let tools = Started::at(home.join("tools/bin"), Some("tools/bin".into()))?;
    assert_eq!(given.starts, [tools]);
    let files = format!("TOLD_FILES={}", home.join("files").display());
    assert_eq!(given.reads[0].to_string(), files);
    let above = home.parent().ok_or("a folder above")?.display().to_string();
    for (folder, why) in [
        ("~/open", "written by members"),
        ("~/closed/below", "is closed by"),
        ("~/led", "is closed by"),
        ("~/above", "is closed by"),
        // It is not there yet, but may come.
        ("~/later", "is closed by"),
        ("~/deep/in", "is closed by"),
        ("~/.local/state/co/x", "what co keeps"),
        ("~/.local", "what co keeps"),
        (above.as_str(), "the home folder"),
        ("~/gone", "is not there"),
    ] {
        for text in [
            format!("starts = [{folder:?}]\n"),
            format!("[reads]\nTOLD = {folder:?}\n"),
        ] {
            let given = table(&text)?;
            assert!(
                given.starts.is_empty() && given.reads.is_empty(),
                "{folder}"
            );
            let told = given.refused[0].to_string();
            assert!(told.contains(why), "{folder}: {told}");
        }
    }
    for name in [
        "PATH",
        "CARGO_HOME",
        "RUSTC",
        "RUSTUP_HOME",
        "DYLD_INSERT_LIBRARIES",
    ] {
        let given = table(&format!("[reads]\n{name} = \"~/files\"\n"))?;
        assert!(given.reads.is_empty(), "{name}");
        assert!(given.refused[0].to_string().contains(name), "{name}");
    }

    // Ours gets all of it, a stranger's the programs alone.
    let program = path.join("says");
    fs::write(&program, script(SAYS))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler
    };
    let text = "starts = [\"~/tools/bin\"]\n[reads]\nTOLD_FILES = \"~/files\"\n";
    fs::write(compiler.build.path().join("compiles.toml"), text)?;
    fs::write(compiler.build.path().join("projects.toml"), PROJECT)?;
    let commit = station(&path)?;
    for (place, reads) in [(Place::Request(7), true), (Place::Stranger(8), false)] {
        let at = (place, Pace::AtLeisure);
        let copy = path.join("station");
        let made = compiler.index(&"acme/station".parse()?, at, &copy, &commit);
        let Unmade::ByCommit(why) = made.expect_err("no index") else {
            return Err("another try gives no more".into());
        };
        assert!(why.contains("--starts="), "{place:?}: {why}");
        assert_eq!(why.contains("--reads="), reads, "{place:?}: {why}");
        assert_eq!(why.contains("do not get"), !reads, "{place:?}: {why}");
    }
    // Named by a task alone, or for its request, it may be anybody's.
    fs::write(compiler.build.path().join("projects.toml"), "")?;
    for place in [Place::Main, Place::Request(7)] {
        let (at, copy) = ((place, Pace::AtLeisure), path.join("station"));
        let made = compiler.index(&"acme/station".parse()?, at, &copy, &commit);
        let why = made.expect_err("no index").to_string();
        assert!(!why.contains("--reads="), "{place:?}: {why}");
        assert!(
            why.contains("that `projects.toml` names"),
            "{place:?}: {why}"
        );
    }
    Ok(())
}

/// Breaks: begin the build of a stranger's head at what a build with a folder of files wrote, or do so once the table names
/// the folder no more, though main's build wrote there before.
#[test]
fn a_stranger_s_build_finds_no_copy_of_a_folder_of_files() -> Outcome {
    let world = tempfile::tempdir()?;
    let path = world.path().canonicalize()?;
    let program = path.join("copies");
    fs::write(
        &program,
        script(
            r#"mkdir -p "$3/target"
for word in "$@"; do
    case "$word" in --reads=*) cp "${word#*=*=}/name" "$3/target/told" ;; esac
done
never "$(cat "$3/target/told" 2>&1 | sed 's/.*No such.*/nothing/')""#,
        ),
    )?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler(&path, &[])?
    };
    for folder in ["build", "files"] {
        fs::create_dir_all(path.join(folder))?;
    }
    fs::write(path.join("files/name"), "ours alone")?;
    fs::write(
        path.join("build/shell.toml"),
        "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = [\"~/closed\"]\nkept = [\"~/files\"]\n",
    )?;
    fs::write(path.join("build/projects.toml"), PROJECT)?;
    let commit = station(&path)?;
    let says = |place| -> Result<String, Box<dyn Error>> {
        let at = (place, Pace::AtLeisure);
        let made =
            compiler.index(&"acme/station".parse()?, at, &path.join("station"), &commit);
        Ok(made.expect_err("no index").to_string())
    };
    for table in ["[reads]\nTOLD_FILES = \"~/files\"\n", ""] {
        fs::write(path.join("build/compiles.toml"), table)?;
        let (ours, theirs) = (says(Place::Main)?, says(Place::Stranger(8))?);
        assert!(ours.contains("ours alone"), "{table}: {ours}");
        assert!(!theirs.contains("ours alone"), "{table}: {theirs}");
    }
    // Begun anew, main's folder holds nothing of it, so a stranger's begins there again.
    fs::remove_dir_all(compiler.folder.join("acme/station/main"))?;
    says(Place::Main)?;
    fs::write(
        compiler.folder.join("acme/station/main/target/told"),
        "from main",
    )?;
    assert!(says(Place::Stranger(8))?.contains("from main"));
    Ok(())
}
