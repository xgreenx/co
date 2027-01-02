//! The index that the daemon has this program compile, by stand-ins of the program that compiles.

use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fs::{
        self,
        File,
        Permissions,
    },
    io::{
        self,
        Read as _,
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

use co_callers::{
    Bounds,
    Limits,
    MAKER,
    ReadBy,
    Shelf,
    Started,
    USUAL,
};
use co_cli::cmd::{
    compiles::{
        Given,
        Machine,
    },
    daemon::compiler::{
        Carried,
        OwnCompiler,
        beside::Came,
    },
};
use co_core::{
    At,
    Build,
    Env,
    Home,
    Replace as _,
    Repo,
    Sha,
    company,
    daemon::Restart,
};
use co_fixtures::github::Repo as _;
use co_github::Hooks;
use co_run::{
    Lane,
    Runs,
    What,
};
use co_sys::Bytes;
use co_watch::{
    callersindex::{
        Compiles as _,
        Left,
        Place,
        ToRead,
        Unmade,
    },
    openchanges::Here,
    pushed::BranchFolder,
};

use flate2::{
    Compression,
    read::GzDecoder,
    write::GzEncoder,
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

use crate::run::TWO_TESTS;

mod away;
#[cfg(target_os = "macos")]
pub(crate) mod sandbox;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The clippy that compiles in these tests: the one that they are built with, else what `cargo build --release` makes in its
/// folder.
pub(crate) const TESTED: &str = match option_env!("TESTED_CLIPPY") {
    Some(named) => named,
    None => concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../clippy/1.101.0/target/release/co-clippy"
    ),
};

/// A script in the place of the program that compiles, which `never` has tell why the commit gives no index.
fn script(does: &str) -> String {
    let never = r#"came=$5
never() { printf '{"never":"%s"}' "$*" > "$came"; exit; }"#;
    format!("#!/bin/sh\n{never}\n{does}\n")
}

/// What a [`script`] does that tells the words after its fifth but for the limits, a line's end written as JSON has it.
const SAYS: &str = r#"shift 5
never "$(echo "$*" | sed 's/ *--part=[^ ]* --facts-mb=[^ ]*//' | awk '{ printf "%s%s", end, $0; end = "\\n" }')""#;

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
        hooks: Hooks::of(&["acme".to_owned()]),
        here: Here { places: Vec::new() },
        env: Env::current(),
        laying: Mutex::default(),
        open: Mutex::default(),
        longest: None,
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
        lane,
        ..What::of("ada", world.path(), ["cargo", "test"])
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
            Place::Main,
            world.path(),
            ToRead::of(&commit, &USUAL),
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

/// Breaks: wait for the next build with what goes on a full disk, while no run of the queue starts there; or take it from a
/// repository where somebody builds, whose folder may be copied.
#[test]
fn a_full_disk_gets_it_back_while_nobody_builds() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = ["acme/station/main", "acme/station/7", "acme/yard/main"];
    let compiler = compiler(world.path(), &left)?;
    let open = [
        ("acme/station".parse()?, Some([Place::Request(7)].into())),
        ("acme/yard".parse()?, Some([].into())),
    ]
    .into();
    let stands = || left.map(|folder| compiler.folder.join(folder).exists());
    compiler.keep_only(&open);
    assert_eq!(stands(), [true; 3], "the disk has room");

    fill(world.path())?;
    let turn = File::create(compiler.folder.join("acme/yard.turn"))?;
    turn.lock()?;
    compiler.keep_only(&open);
    assert_eq!(stands(), [false, false, true]);
    drop(turn);
    compiler.keep_only(&open);
    assert_eq!(stands(), [false; 3]);
    Ok(())
}

/// How a script in the compiler's place fails.
const FAILS: &str = r#"{ printf '{"failed":"it wrote too much"}' > "$came"; exit 1; }"#;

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
        let commit = digit.repeat(40).parse()?;
        let made = compiler.index(
            &"acme/station".parse()?,
            Place::Main,
            world.path(),
            ToRead::of(&commit, &USUAL),
        );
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
        let made = compiler
            .index(
                &"acme/station".parse()?,
                place,
                world.path(),
                ToRead::of(&commit, &USUAL),
            )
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
    compiler
        .keep_only(&[("acme/station".parse()?, Some([Place::Request(7)].into()))].into());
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
    let open = [("acme/station".parse()?, Some([Place::Request(7)].into()))].into();
    let turn = File::create(compiler.folder.join("acme/station.turn"))?;
    turn.lock()?;
    compiler.keep_only(&open);
    assert_eq!(stands(), [true, false]);
    drop(turn);
    compiler.keep_only(&open);
    assert_eq!(stands(), [false, false]);
    Ok(())
}

/// Marks the folder of a branch below `folder` as built in `hours` ago.
fn used(folder: &Path, hours: u64) -> Outcome {
    let mark = File::create(folder.with_extension("used"))?;
    Ok(mark.set_modified(SystemTime::now() - Duration::from_secs(hours * 60 * 60))?)
}

/// Breaks: remove the folder of an open request that nobody built for days; that of a branch between two pushes, or in the
/// middle of a build; keep it once its request is merged; or keep the one that a request of ours had by its number.
#[test]
fn the_folder_of_an_open_request_stays_and_another_goes_after_its_rest() -> Outcome {
    let world = tempfile::tempdir()?;
    let of = |branch| BranchFolder::of(branch).to_string();
    let left = [
        of("open"),
        of("fresh"),
        of("merged"),
        of("never"),
        "7".to_owned(),
    ];
    let left = left.map(|name| format!("acme/station/{name}"));
    let compiler = compiler(world.path(), &left.each_ref().map(String::as_str))?;
    for (folder, hours) in left.iter().zip([48, 1, 3]) {
        used(&compiler.folder.join(folder), hours)?;
    }
    let stands = || {
        left.each_ref()
            .map(|folder| compiler.folder.join(folder).exists())
    };
    let open = Place::Branch(BranchFolder::of("open"));
    let open = [("acme/station".parse()?, Some([open].into()))].into();
    let turn = File::create(compiler.folder.join("acme/station.turn"))?;
    turn.lock()?;
    compiler.keep_only(&open);
    assert_eq!(stands(), [true, true, true, true, false]);
    drop(turn);
    compiler.keep_only(&open);
    assert_eq!(stands(), [true, true, false, false, false]);
    let mark = compiler.folder.join(&left[2]).with_extension("used");
    assert!(!mark.exists());
    Ok(())
}

/// Breaks: keep the folder of a branch for its rest once its request is merged; or have one go that is built in again after
/// that, for a request still to come.
#[test]
fn the_folder_of_a_branch_goes_with_its_request() -> Outcome {
    let world = tempfile::tempdir()?;
    let branch = BranchFolder::of("mend");
    let left = format!("acme/station/{branch}");
    let compiler = compiler(world.path(), &[&left])?;
    let folder = compiler.folder.join(&left);
    let look = |open: &[Place]| -> Result<bool, Box<dyn Error>> {
        let open = open.iter().copied().collect();
        compiler.keep_only(&[("acme/station".parse()?, Some(open))].into());
        Ok(folder.exists())
    };
    used(&folder, 0)?;
    assert!(look(&[])?, "its request is still to come");
    assert!(look(&[Place::Branch(branch)])?);
    used(&folder, 0)?;
    assert!(look(&[])?, "a build after the last look");
    assert!(look(&[Place::Branch(branch)])?);
    assert!(!look(&[])?, "its request is merged");
    Ok(())
}

/// Breaks: have the folders of merged branches wait for a look while nobody builds; take one while somebody does; let the mark
/// of an open request stay while others build, or a build for one write it; take the folder of a request still to come; or leave
/// what was put aside, now or by a daemon that ended.
#[test]
fn the_end_of_a_build_has_the_folders_of_merged_branches_go() -> Outcome {
    let world = tempfile::tempdir()?;
    let program = world.path().join("co");
    fs::write(&program, script("never built"))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let [merged, built, coming] = ["merged", "built", "coming"].map(BranchFolder::of);
    let left = [merged, built, coming].map(|branch| format!("acme/station/{branch}"));
    let compiler = OwnCompiler {
        program,
        ..compiler(world.path(), &left.each_ref().map(String::as_str))?
    };
    let folders = left.map(|folder| compiler.folder.join(folder));
    let stand = || folders.each_ref().map(|folder| folder.exists());
    let aside = |name: &str| compiler.folder.join(format!("acme/station/gone-{name}"));
    let aside = ["before".to_owned(), merged.to_string(), built.to_string()]
        .map(|name| aside(&name));
    fs::create_dir(&aside[0])?;
    let (repo, commit): (Repo, Sha) = ("acme/station".parse()?, "a".repeat(40).parse()?);
    let look = |open: &[Place]| {
        let open = open.iter().copied().collect();
        compiler.keep_only(&[(repo.clone(), Some(open))].into());
    };
    let builds = |place| {
        let made =
            compiler.index(&repo, place, world.path(), ToRead::of(&commit, &USUAL));
        let why = made.expect_err("no index");
        assert_eq!(why, Unmade::ByCommit("built".to_owned()));
    };
    used(&folders[0], 0)?;
    used(&folders[2], 0)?;

    let turn = File::create(compiler.folder.join("acme/station.turn"))?;
    turn.lock()?;
    look(&[Place::Branch(merged), Place::Branch(built)]);
    look(&[Place::Branch(built)]);
    assert_eq!(stand(), [true; 3], "somebody builds");
    drop(turn);
    builds(Place::Branch(built));
    assert_eq!(stand(), [false, true, true]);

    let station = compiler.folder.join("acme/station");
    let mut kept = Restart::of(&station, Duration::from_secs(20))?;
    let turn = File::create(compiler.folder.join("acme/station.turn"))?;
    turn.lock()?;
    look(&[]);
    drop(turn);
    builds(Place::Main);
    assert_eq!(stand(), [false, false, true]);
    while aside.iter().any(|folder| folder.exists()) {
        assert!(kept.wait(), "what was put aside stays");
    }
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
/// begin anew; leave anything of it; or begin where main is other people's with what a build of that left, which can take a test
/// out of the list.
#[test]
fn a_change_that_a_command_points_at_builds_as_other_people_s_and_goes() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = [
        "acme/station/main",
        "acme/station/pointed",
        "nobody/station/main",
    ];
    let compiler = compiler(world.path(), &left)?;
    let target = |of: &str| compiler.folder.join(of).join("target");
    fs::write(target(left[0]).join("main"), "")?;
    fs::write(target(left[1]).join("another"), "")?;
    fs::write(target(left[2]).join("main"), "")?;
    let program = world.path().join("co");
    let does = r#"mkdir -p "$3/target"; finds=$(ls "$3/target"); touch "$3/target/one"; never $finds ${6%--part*}"#;
    fs::write(&program, script(does))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler
    };
    let made = |repo: &str, digit: &str, left| -> Result<Unmade, Box<dyn Error>> {
        let at = Place::Pointed { left };
        let commit = digit.repeat(40).parse()?;
        let made = compiler.index(
            &repo.parse()?,
            at,
            world.path(),
            ToRead::of(&commit, &USUAL),
        );
        Ok(made.expect_err("no commit"))
    };
    let says = |says: &str| Unmade::ByCommit(says.to_owned());
    let (station, theirs) = ("acme/station", "nobody/station");
    assert_eq!(made(station, "a", Left::ByOthers)?, says("main --others"));
    let on_its_start = made(station, "b", Left::ByItsStart)?;
    assert_eq!(on_its_start, says("main one --others"));
    let by_itself = made(station, "b", Left::ByItself)?;
    assert_eq!(by_itself, says("main one --others"));
    assert_eq!(made(theirs, "a", Left::ByOthers)?, says("--others"));
    assert_eq!(made(theirs, "b", Left::ByItsStart)?, says("one --others"));
    compiler.let_pointed_go(&"acme/station".parse()?);
    assert!(!compiler.folder.join(left[1]).exists());
    assert!(compiler.folder.join(left[0]).exists());
    Ok(())
}

/// Breaks: read a repository as our own that a task alone names, on its main branch or for its request; read as other
/// people's one of a project, of this computer or of an account of the App; or keep for the first what a build with a folder
/// of files left.
#[test]
fn a_repository_that_a_task_alone_names_is_read_as_other_people_s() -> Outcome {
    let world = tempfile::tempdir()?;
    let program = world.path().join("co");
    fs::write(&program, script("never $(ls \"$3\") ${6%--part*}"))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let mut compiler = OwnCompiler {
        program,
        ..compiler(world.path(), &["acme/station", "nobody/station"])?
    };
    let commit = "a".repeat(40).parse()?;
    let says = |compiler: &OwnCompiler, repo: &str, place| -> Result<_, Box<dyn Error>> {
        let made = compiler.index(
            &repo.parse()?,
            place,
            world.path(),
            ToRead::of(&commit, &USUAL),
        );
        Ok(made.expect_err("no commit").to_string())
    };
    let places = [Place::Main, Place::Request(7)];
    for place in places {
        assert_eq!(says(&compiler, "acme/station", place)?, "", "{place:?}");
        let told = says(&compiler, "nobody/station", place)?;
        assert_eq!(told, "--others", "{place:?}");
    }
    let main = compiler.folder.join("nobody/station/main");
    fs::write(main.join("told"), "")?;
    assert_eq!(
        says(&compiler, "nobody/station", Place::Main)?,
        "told --others"
    );
    fs::write(main.with_extension("had-reads"), "")?;
    assert_eq!(says(&compiler, "nobody/station", Place::Main)?, "--others");
    let projects = world.path().join("build/projects.toml");
    fs::create_dir_all(world.path().join("build"))?;
    fs::write(&projects, "station = [\"nobody/station\"]\n")?;
    assert_eq!(says(&compiler, "nobody/station", Place::Main)?, "");
    fs::remove_file(&projects)?;
    compiler.here.places.push(company::Place {
        repo: "nobody/station".parse()?,
        checkout: "station".to_owned(),
        main: "main".to_owned(),
    });
    assert_eq!(says(&compiler, "nobody/station", Place::Main)?, "");
    Ok(())
}

/// A clone below `world` of a package with one function, and its commit.
fn a_station(world: &Path) -> Outcome<(PathBuf, Sha)> {
    let clone = world.join("station");
    fs::create_dir_all(clone.join("src"))?;
    clone.init("main");
    let package = "name = \"station\"\nversion = \"0.1.0\"\n";
    let manifest = format!("[package]\n{package}edition = \"2024\"\n");
    fs::write(clone.join("Cargo.toml"), manifest)?;
    let lock = format!("version = 4\n\n[[package]]\n{package}");
    fs::write(clone.join("Cargo.lock"), lock)?;
    fs::write(clone.join("src/lib.rs"), "pub fn depart() {}\n")?;
    let commit: Sha = clone.commit_all("a train").parse()?;
    Ok((clone, commit))
}

/// Breaks: leave the code of functions in the folder of the build where the index answers another machine, or out of the answer.
#[test]
fn the_code_of_functions_lies_beside_an_answer() -> Outcome {
    let world = tempfile::tempdir()?;
    let (clone, commit) = a_station(world.path())?;
    let (build, answer) = (world.path().join("build"), world.path().join("answer"));
    fs::create_dir(&build)?;
    let made = Command::new(env!("CARGO_BIN_EXE_co"))
        .args(["callers", "make"])
        .arg(&build)
        .arg(commit.as_str())
        .arg(&answer)
        .args(["--in-a-fence", "--functions"])
        .args(["--answers", &format!("acme/station@{commit}")])
        .current_dir(&clone)
        .env("CO_CLIPPY", TESTED)
        .output()?;
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{said}");
    let mut answered = String::new();
    GzDecoder::new(File::open(&answer)?).read_to_string(&mut answered)?;
    let laid = fs::read_dir(answer.with_extension("flows"))?;
    let mut count = 0;
    for one in laid {
        let name = one?.file_name().to_string_lossy().into_owned();
        assert!(
            answered.contains(&format!("{{\"file\":\"{name}\"}}")),
            "{answered}"
        );
        count += 1;
    }
    assert!(count > 0, "{answered}");
    Ok(())
}

/// Breaks: lose the code of an index's functions as the folder of its build gets its own name again, goes, or is built in once
/// more before a shelf keeps the index; or leave files that no index has.
#[test]
fn the_code_of_functions_comes_to_the_shelf() -> Outcome {
    let world = tempfile::tempdir()?;
    let (clone, commit) = a_station(world.path())?;
    // The system has no sandbox of its own everywhere. Cargo starts the same program for each crate.
    let program = world.path().join("co");
    let does = format!(
        "#!/bin/sh\n[ \"$1\" = callers ] && set -- \"$@\" --in-a-fence\nexec '{}' \"$@\"\n",
        env!("CARGO_BIN_EXE_co")
    );
    fs::write(&program, does)?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let mut env = Env::current();
    env.0.insert("CO_CLIPPY".into(), TESTED.into());
    let compiler = OwnCompiler {
        program,
        env,
        ..compiler(world.path(), &[])?
    };
    let repo: Repo = "acme/station".parse()?;
    let by = ReadBy {
        functions: true,
        ..ReadBy::default()
    };
    let made = || {
        let read = ToRead::of(&commit, &by);
        compiler.index(&repo, Place::Main, &clone, read)
    };
    let (first, second) = (made()?, made()?);
    let station = compiler.folder.join("acme/station");
    fs::remove_dir_all(station.join("main"))?;
    let left = station.join("taken-1-one.flows");
    fs::create_dir(&left)?;
    compiler.keep_only(&[(repo.clone(), Some([Place::Main].into()))].into());
    assert!(!left.exists(), "a daemon that ended left it");
    for (state, index) in [("first", first), ("second", second)] {
        let state = world.path().join(state);
        Shelf::of(&state, &repo).keep(&index, None)?;
        let written = String::from_utf8(index.written()?)?;
        let room = fs::read_dir(state.join("indexes/acme/station/flows"))?;
        let mut kept = 0;
        for one in room {
            let name = one?.file_name().to_string_lossy().into_owned();
            kept += usize::from(written.contains(&format!("{{\"file\":\"{name}\"}}")));
        }
        assert!(kept > 0, "{written}");
    }
    let code = fs::read_dir(&station)?.filter_map(Result::ok);
    let code = code.filter(|one| one.file_name().to_string_lossy().contains("flows"));
    assert_eq!(code.count(), 0, "it goes with its index");
    Ok(())
}

/// Breaks: keep a list of tests of other people's code from a folder where another commit was built first;
/// or lose that of the first build in an empty folder, or of ours.
#[test]
fn only_the_first_build_of_others_in_a_folder_gives_a_list_of_tests() -> Outcome {
    let world = tempfile::tempdir()?;
    let program = world.path().join("co");
    let index = TWO_TESTS.replace("COMMIT", &"a".repeat(40));
    fs::write(world.path().join("list"), index)?;
    let gives =
        r#"cp "$(dirname "$0")/list" "${came%.came}.index"; printf '"index"' > "$came""#;
    fs::write(&program, script(gives))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler(world.path(), &[])?
    };
    let commit = "a".repeat(40).parse()?;
    for (repo, place, lists) in [
        ("acme/station", Place::Main, true),
        ("nobody/station", Place::Main, false),
        (
            "nobody/station",
            Place::Pointed {
                left: Left::ByOthers,
            },
            true,
        ),
        (
            "nobody/station",
            Place::Pointed {
                left: Left::ByItself,
            },
            true,
        ),
        (
            "nobody/station",
            Place::Pointed {
                left: Left::ByItsStart,
            },
            false,
        ),
    ] {
        let index = compiler.index(
            &repo.parse()?,
            place,
            world.path(),
            ToRead::of(&commit, &USUAL),
        )?;
        let written = String::from_utf8(index.written()?)?;
        assert_eq!(written.contains("reads_one"), lists, "{repo} {place:?}");
    }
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
        let made = compiler.index(
            &"acme/station".parse()?,
            place,
            world.path(),
            ToRead::of(&commit, &USUAL),
        );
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
    compiler
        .keep_only(&[("acme/station".parse()?, Some([Place::Request(7)].into()))].into());
    let stands = ["main", "7", "building"].map(|name| station.join(name).exists());
    assert_eq!(stands, [true, true, false]);
    // As one leaves it that ends before the folder stands there.
    symlink("7.stop", station.join("building.stop"))?;
    assert_eq!(made(Place::Main)?, at("main"));
    Ok(())
}

/// Names the folder of the daemon that a test starts as a program of its own, to end it in the middle of a build.
const DAEMON: &str = "CO_TEST_BUILDING_DAEMON";
/// Names the place where that daemon builds, for a test that has one build at each of several.
const BUILDS_AT: &str = "CO_TEST_BUILDS_AT";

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
            place,
            world,
            ToRead::of(&digit.repeat(40).parse()?, &USUAL),
        );
        Ok(made.expect_err("no commit"))
    }

    /// In the test `test`: a daemon has the head `a` of `place` built and is killed, with its process group, as launchd does
    /// it. None in that daemon itself, which builds at no other place that the test names.
    fn of(test: &str, place: Place) -> Result<Option<Cut>, Box<dyn Error>> {
        let at = format!("{place:?}");
        if let Some(world) = env::var_os(DAEMON) {
            if env::var(BUILDS_AT)? == at {
                Cut::asks(Path::new(&world), place, "a")?;
            }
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
            .env(BUILDS_AT, at)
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
    let commit = "a".repeat(40).parse()?;
    let made = next.index(
        &"acme/station".parse()?,
        Place::Main,
        world,
        ToRead::of(&commit, &USUAL),
    );
    let pids = cut.pids()?;
    assert_eq!(pids.len(), 1, "it was started once alone");
    assert_eq!(
        made.expect_err("no commit"),
        Unmade::ByCommit(pids[0].clone())
    );
    Ok(())
}

/// Breaks: take what came of another commit, or of other features; a failure that may have passed since; an index that another version of this
/// program wrote; or what a build gave that got other folders of this machine, or might take less; or one without its list of tests
/// for one that has it.
#[test]
fn what_another_try_may_answer_otherwise_is_built_again() -> Outcome {
    let name = "compiler::what_another_try_may_answer_otherwise_is_built_again";
    let (none, one) = (r#""lent":[]"#, r#""lent":["--starts=/tools"]"#);
    for (digit, passing, told) in [
        ("b", false, None),
        ("a", true, None),
        ("a", false, Some((MAKER, "another maker"))),
        ("a", false, Some((none, one))),
        ("a", false, Some((none, r#""lent":["--feature=more"]"#))),
        ("a", false, Some((r#""facts_mb":256"#, r#""facts_mb":255"#))),
        ("a", false, Some((r#""lists":true"#, r#""lists":false"#))),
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

/// The end of its daemon may be why it failed. Breaks: take that failure for the commit's; or try it a third time.
#[test]
fn a_build_of_others_that_failed_after_its_daemon_is_built_once_more() -> Outcome {
    let name =
        "compiler::a_build_of_others_that_failed_after_its_daemon_is_built_once_more";
    let Some(cut) = Cut::of(name, OTHERS)? else {
        return Ok(());
    };
    cut.ends_by(r#"printf '{"failed":"%s"}' $$ > "$came""#)?;
    let made = Cut::asks(cut.world.path(), OTHERS, "a")?;
    let pids = cut.pids()?;
    assert_eq!(pids.len(), 2);
    assert_eq!(made, Unmade::ByCommit(pids[1].clone()));
    Ok(())
}

/// Breaks: tell nothing of a build that a daemon before began and that goes on; or take one of this daemon for such a build, or
/// one that ended; or take one of which nothing is known for this daemon's.
#[test]
fn a_daemon_knows_whether_a_build_of_the_one_before_goes_on() -> Outcome {
    let name = "compiler::a_daemon_knows_whether_a_build_of_the_one_before_goes_on";
    let Some(cut) = Cut::of(name, Place::Request(7))? else {
        return Ok(());
    };
    let world = cut.world.path();
    let compiler = Cut::compiler(world)?;
    assert!(compiler.builds_for_one_before());
    cut.ends()?;
    Cut::asks(world, Place::Request(7), "a")?;
    assert!(!compiler.builds_for_one_before(), "it ended");
    fs::remove_file(world.join("end"))?;
    let told = cut.told()?;
    let own = thread::scope(|scope| {
        let own = scope.spawn(|| Cut::asks(world, Place::Request(7), "b").ok());
        fs::read(&told)?;
        let is_of_one_before = compiler.builds_for_one_before();
        cut.ends()?;
        own.join().map_err(|_| io::Error::other("it panicked"))?;
        io::Result::Ok(is_of_one_before)
    })?;
    assert!(!own, "this daemon began it");
    fs::create_dir_all(world.join("compiled/acme/yard"))?;
    let turn = File::create(world.join("compiled/acme/yard.turn"))?;
    turn.lock()?;
    assert!(compiler.builds_for_one_before(), "nobody told whose it is");
    Ok(())
}

/// Break: have a request of ours wait for the build of what a command pointed at that no thread of this daemon knows of.
#[test]
fn a_pointed_build_of_a_dead_daemon_gives_way_to_ours() -> Outcome {
    let name = "compiler::a_pointed_build_of_a_dead_daemon_gives_way_to_ours";
    let Some(cut) = Cut::of(name, OTHERS)? else {
        return Ok(());
    };
    let world = cut.world.path();
    let told = cut.told()?;
    let ours = thread::scope(|scope| {
        let ours = scope.spawn(|| Cut::asks(world, Place::Request(7), "b").ok());
        // The one of ours begins once the other ended, which nothing but its stop does.
        fs::read(&told)?;
        cut.ends()?;
        ours.join().map_err(|_| io::Error::other("it panicked"))
    })?;
    assert_eq!(ours, Some(Unmade::ByCommit(cut.pids()?[1].clone())));
    Ok(())
}

/// Breaks: have a push wait for the build of the main branch or of what a command points at; or stop
/// that of a request of ours.
#[test]
fn a_push_stops_each_build_but_that_of_a_request_of_ours() -> Outcome {
    let name = "compiler::a_push_stops_each_build_but_that_of_a_request_of_ours";
    let pointed = Place::Pointed {
        left: Left::ByOthers,
    };
    let branch = Place::Branch(BranchFolder::of("mend"));
    for (place, stops) in [
        (Place::Main, true),
        (pointed, true),
        (Place::Request(7), false),
    ] {
        let Some(cut) = Cut::of(name, place)? else {
            continue;
        };
        let world = cut.world.path();
        let first = cut.pids()?[0].clone();
        let told = cut.told()?;
        Cut::compiler(world)?.yields(&"acme/station".parse()?);
        let made = thread::scope(|scope| {
            let push = scope.spawn(|| Cut::asks(world, branch, "b").ok());
            if stops {
                // The one of the push begins once the other ended, which nothing but its stop does.
                fs::read(&told)?;
                cut.ends()?;
            } else {
                assert!(Cut::runs(&first).expect("a pid"), "it goes on");
                let stop = world.join("compiled/acme/station/7.stop");
                assert!(!stop.exists(), "nothing tells it to stop");
                fs::remove_file(&told)?;
                cut.ends()?;
            }
            push.join().map_err(|_| io::Error::other("it panicked"))
        })?;
        let pids = cut.pids()?;
        assert_eq!(pids.len(), 2, "{place:?}");
        assert_eq!(made, Some(Unmade::ByCommit(pids[1].clone())), "{place:?}");
    }
    Ok(())
}

/// Breaks: stop the build that a daemon before began for a command, as the next daemon asks for the same; or begin it again.
#[test]
fn what_a_command_asked_a_dead_daemon_for_goes_on() -> Outcome {
    let name = "compiler::what_a_command_asked_a_dead_daemon_for_goes_on";
    let pointed = Place::Pointed {
        left: Left::ByOthers,
    };
    let Some(cut) = Cut::of(name, pointed)? else {
        return Ok(());
    };
    let world = cut.world.path();
    let made = thread::scope(|scope| {
        let next = scope.spawn(|| Cut::asks(world, pointed, "a").ok());
        // It goes on for a moment, in which the next daemon asks, and fails where that one stops it.
        cut.ends_by("sleep 0.5\n[ -e \"$3.stop\" ] && exit 1\nnever $$")?;
        next.join().map_err(|_| io::Error::other("it panicked"))
    })?;
    let pids = cut.pids()?;
    assert_eq!(
        (pids.len(), made),
        (1, Some(Unmade::ByCommit(pids[0].clone())))
    );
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
    let build = |repo: &str| -> Outcome {
        let commit = "a".repeat(40).parse()?;
        let made = next.index(
            &repo.parse()?,
            Place::Main,
            cut.world.path(),
            ToRead::of(&commit, &USUAL),
        );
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
    let made = last.index(
        &"acme/yard".parse()?,
        Place::Main,
        cut.world.path(),
        ToRead::of(&commit, &USUAL),
    );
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
        |place| compiler.index(&repo, place, world.path(), ToRead::of(&commit, &USUAL));
    let (ours, theirs) = thread::scope(|scope| {
        let theirs = scope.spawn(|| made(OTHERS));
        (made(Place::Request(7)), theirs.join())
    });
    let alone = Unmade::ByCommit("alone".to_owned());
    assert_eq!(ours.expect_err("no commit"), alone);
    assert_eq!(theirs.expect("it ended").expect_err("no commit"), alone);
    Ok(())
}

/// Break: begin the build of a request of ours anew each time.
#[test]
fn a_build_of_a_request_goes_on_from_its_last() -> Outcome {
    let world = tempfile::tempdir()?;
    let left = ["acme/station/main", "acme/station/7"];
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
    for finds in ["7", "7 more"] {
        let at = Place::Request(7);
        let why = compiler
            .index(&repo, at, world.path(), ToRead::of(&commit, &USUAL))
            .expect_err("no commit");
        assert_eq!(why, Unmade::ByCommit(finds.to_owned()));
    }
    Ok(())
}

/// Breaks: try other people's code again that ended this program, or never one that lacked the network; take any line of its
/// log for the reason, however it reads; or hide the signal that ended it.
#[test]
fn a_build_of_others_is_tried_again_for_the_network_alone() -> Outcome {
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
        let made = compiler.index(
            &"acme/station".parse()?,
            place,
            world.path(),
            ToRead::of(&commit, &USUAL),
        );
        Ok(made.expect_err("no commit"))
    };
    let said = |what: &str| what.to_owned();
    let no_network = made(r#"printf '{"not-now":"no network"}' > "$came""#, OTHERS)?;
    assert_eq!(no_network, Unmade::ForNow(said("no network")));
    let broke =
        r#"printf '{"failed":"it broke"}' > "$came"; echo another word >&2; exit 1"#;
    assert_eq!(made(broke, OTHERS)?, Unmade::ByCommit(said("it broke")));
    assert_eq!(
        made(broke, Place::Request(7))?,
        Unmade::ForNow(said("it broke"))
    );
    let step = "echo 'co: a fenced step ended, or any other line' >&2";
    for (end, why) in [
        ("kill -9 $$", "signal 9 ended the build"),
        ("exit 1", "the build ended without a word"),
        (broke, "it broke"),
    ] {
        let made = made(&format!("{step}; {end}"), Place::Main)?;
        assert_eq!(made, Unmade::ForNow(said(why)));
    }
    Ok(())
}

/// Breaks: try other people's code again that takes too long; or never ours, which a busy machine may hold up.
#[test]
fn a_build_that_takes_too_long_is_tried_again_for_ours_alone() -> Outcome {
    let world = tempfile::tempdir()?;
    let program = world.path().join("co");
    fs::write(&program, "#!/bin/sh\nexec sleep 60\n")?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        longest: Some(Duration::from_millis(200)),
        ..compiler(world.path(), &[])?
    };
    let made = |place| -> Result<Unmade, Box<dyn Error>> {
        let (repo, commit) = ("acme/station".parse()?, "a".repeat(40).parse()?);
        let made =
            compiler.index(&repo, place, world.path(), ToRead::of(&commit, &USUAL));
        Ok(made.expect_err("no commit"))
    };
    let late = "the code takes longer to read than a build may";
    assert_eq!(made(OTHERS)?, Unmade::ByCommit(late.to_owned()));
    let ours = made(Place::Request(7))?;
    assert!(matches!(ours, Unmade::ForNow(_)), "{ours:?}");
    Ok(())
}

/// Where other people's code is built, which finds nothing of a build before.
pub(crate) const OTHERS: Place = Place::Pointed {
    left: Left::ByOthers,
};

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
                Place::Main,
                world.path(),
                ToRead::of(&commit, &USUAL),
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
        let builds = || -> Result<(String, u64), Box<dyn Error>> {
            let made = compiler.index(
                &"acme/station".parse()?,
                Place::Main,
                world.path(),
                ToRead::of(&commit, &USUAL),
            );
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
    let beside = world.path().join("co-clippy-1.101.0");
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

/// A commit of a repository `station` in `world`.
fn station(world: &Path) -> Result<Sha, Box<dyn Error>> {
    let station = world.join("station");
    fs::create_dir(&station)?;
    station.init("main");
    fs::write(station.join("lib.rs"), "")?;
    Ok(station.commit_all("a station").parse()?)
}

/// Breaks: give a folder that members write, one that the lock closes or that holds such a place, the home folder, or what co
/// keeps; or judge a link by its own name; let a line change a variable of the sandbox; or give a build of others the folders
/// of files.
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
        "RUSTDOC",
        "CO_CLIPPY",
        "RUSTUP_HOME",
        "DYLD_INSERT_LIBRARIES",
    ] {
        let given = table(&format!("[reads]\n{name} = \"~/files\"\n"))?;
        assert!(given.reads.is_empty(), "{name}");
        assert!(given.refused[0].to_string().contains(name), "{name}");
    }

    // Ours gets all of it, one of others the programs alone.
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
    for (place, reads) in [(Place::Request(7), true), (OTHERS, false)] {
        let copy = path.join("station");
        let made = compiler.index(
            &"acme/station".parse()?,
            place,
            &copy,
            ToRead::of(&commit, &USUAL),
        );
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
        let (at, copy) = (place, path.join("station"));
        let made = compiler.index(
            &"acme/station".parse()?,
            at,
            &copy,
            ToRead::of(&commit, &USUAL),
        );
        let why = made.expect_err("no index").to_string();
        assert!(!why.contains("--reads="), "{place:?}: {why}");
        assert!(
            why.contains("that `projects.toml` names"),
            "{place:?}: {why}"
        );
    }
    Ok(())
}

/// Breaks: tell what a build went without beside a cause that may pass, such as a compiler that is not installed; or join it
/// to the commit's own fault without a full stop.
#[test]
fn a_cause_that_may_pass_is_told_alone() -> Outcome {
    let world = tempfile::tempdir()?;
    let path = world.path().canonicalize()?;
    let compiler = compiler(&path, &[])?;
    fs::create_dir_all(compiler.home.path().join("files"))?;
    fs::create_dir_all(compiler.build.path())?;
    let program = path.join("co");
    let compiler = OwnCompiler {
        program: program.clone(),
        ..compiler
    };
    let commit = station(&path)?;
    let made = |came: &str| -> Result<Unmade, Box<dyn Error>> {
        fs::write(&program, script(&format!("printf '{came}' > \"$came\"")))?;
        fs::set_permissions(&program, Permissions::from_mode(0o755))?;
        let copy = path.join("station");
        let made = compiler.index(
            &"acme/station".parse()?,
            OTHERS,
            &copy,
            ToRead::of(&commit, &USUAL),
        );
        Ok(made.expect_err("no index"))
    };
    let lock = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = []\nkept = [\"~/files\"]\n";
    fs::write(compiler.build.path().join("shell.toml"), lock)?;
    let table = compiler.build.path().join("compiles.toml");
    for (folder, lacked) in [("~/files", "do not get"), ("~/gone", "is not there")] {
        fs::write(&table, format!("[reads]\nTOLD_FILES = \"{folder}\"\n"))?;
        let not_installed = made(r#"{"not-now":"no solc"}"#)?;
        assert_eq!(not_installed, Unmade::ForNow("no solc".to_owned()));
        let by_commit = made(r#"{"never":"it broke"}"#)?.to_string();
        assert!(
            by_commit.starts_with("it broke.\nIt was built without ")
                && by_commit.contains(lacked),
            "{folder}: {by_commit}"
        );
    }
    Ok(())
}

/// Breaks: begin a build of others at what a build with a folder of files wrote, or do so once the table names
/// the folder no more, though main's build wrote there before.
#[test]
fn a_build_of_others_finds_no_copy_of_a_folder_of_files() -> Outcome {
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
        let made = compiler.index(
            &"acme/station".parse()?,
            place,
            &path.join("station"),
            ToRead::of(&commit, &USUAL),
        );
        Ok(made.expect_err("no index").to_string())
    };
    for table in ["[reads]\nTOLD_FILES = \"~/files\"\n", ""] {
        fs::write(path.join("build/compiles.toml"), table)?;
        let (ours, theirs) = (says(Place::Main)?, says(OTHERS)?);
        assert!(ours.contains("ours alone"), "{table}: {ours}");
        assert!(!theirs.contains("ours alone"), "{table}: {theirs}");
    }
    // Begun anew, main's folder holds nothing of it, so one of others begins there again.
    fs::remove_dir_all(compiler.folder.join("acme/station/main"))?;
    says(Place::Main)?;
    fs::write(
        compiler.folder.join("acme/station/main/target/told"),
        "from main",
    )?;
    assert!(says(OTHERS)?.contains("from main"));
    Ok(())
}

/// Breaks: read one repository with the features of another, or with the limits as they are without the table; pass over a
/// key, a feature, a repository or a limit that is written wrong; or call a repository without features one that has some
/// where the table does not read; or keep the indexes of reviewed heads for another time than it says.
#[test]
fn the_table_says_how_each_repository_is_read() -> Outcome {
    let world = tempfile::tempdir()?;
    let compiler = compiler(world.path(), &[])?;
    fs::create_dir_all(compiler.build.path())?;
    let [one, two] = ["acme/one", "acme/two"].map(|repo| repo.parse::<Repo>());
    let (one, two) = (one?, two?);
    let repos = BTreeSet::from([one.clone(), two.clone()]);
    let says = |text: &str| -> io::Result<_> {
        fs::write(compiler.build.path().join("compiles.toml"), text)?;
        Ok(compiler.settings(&repos))
    };
    assert_eq!(compiler.settings(&repos)[&one], USUAL);
    let told = says(
        "functions = [\"acme/one\"]\n[features]\n\"acme/one\" = [\"more\", \"a/rest\"]\n[limits]\npart = \"1h\"\nfacts_mb = 512\n",
    )?;
    let limits = Limits {
        part: Duration::from_secs(60 * 60),
        facts_mb: 512,
    };
    let features = BTreeSet::from(["more".parse()?, "a/rest".parse()?]);
    assert_eq!(
        told[&one],
        ReadBy {
            features,
            limits,
            functions: true,
            target: None
        }
    );
    let features = BTreeSet::new();
    assert_eq!(
        told[&two],
        ReadBy {
            features,
            limits,
            functions: false,
            target: None
        }
    );
    let days = |days: i64| SignedDuration::from_hours(24 * days);
    assert_eq!(compiler.keeps_reviewed(), days(3));
    says("[keeps]\nreviewed_days = 5\n")?;
    assert_eq!(compiler.keeps_reviewed(), days(5));
    for wrong in [
        "[keeps]\nreviewed_days = -1\n",
        "[keeps]\ndays = 1\n",
        "[limits]\nlongest = \"1h\"\n",
        "[limits]\npart = \"0s\"\n",
        "[limits]\npart = \"-1h\"\n",
        "[limits]\npart = \"25h\"\n",
        "[limits]\nfacts_mb = 0\n",
        "[features]\n\"acme/one\" = [\"--all\"]\n",
        "functions = [\"acme\"]\n",
        "[features]\nacme = [\"more\"]\n",
    ] {
        assert!(says(wrong)?.is_empty(), "{wrong}");
        assert!(Machine::of(&compiler.build).is_err(), "{wrong}");
        assert_eq!(compiler.keeps_reviewed(), days(3), "{wrong}");
    }
    Ok(())
}

/// Break: begin a build that is not told the features or the limits.
#[test]
fn a_build_is_told_its_features_and_its_limits() -> Outcome {
    let world = tempfile::tempdir()?;
    let program = world.path().join("co");
    let words = "shift 5; never \"$(echo \"$*\")\"";
    fs::write(&program, script(words))?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let compiler = OwnCompiler {
        program,
        ..compiler(world.path(), &[])?
    };
    let (repo, commit) = ("acme/station".parse()?, "a".repeat(40).parse()?);
    let read_by = ReadBy {
        features: ["more".parse()?, "a/rest".parse()?].into(),
        limits: Limits {
            part: Duration::from_secs(90 * 60),
            facts_mb: 512,
        },
        functions: true,
        target: None,
    };
    let at = Place::Request(7);
    let made = compiler.index(&repo, at, world.path(), ToRead::of(&commit, &read_by));
    let words =
        "--feature=more --feature=a/rest --functions --part=1h 30m --facts-mb=512";
    let told = made.expect_err("no commit").to_string();
    assert_eq!(told, words);
    Ok(())
}

/// Whoever starts a build names the fence that stands around it already, as a run on a machine without macOS does. Breaks: put
/// a second one inside; pass over a folder that the build is to find; take a word for the compiler from the caller or the
/// project; where the system has no fence, compile without that word; or answer another machine by the commit that this one
/// knows, without the tree that was read, or where the build failed.
#[test]
fn a_build_in_its_caller_s_fence_gets_no_other() -> Outcome {
    let world = tempfile::tempdir()?;
    let at = world.path().canonicalize()?;
    let (clone, made) = (at.join("station"), at.join("made"));
    let (programs, timetable) = (at.join("programs"), at.join("timetable"));
    for folder in [&clone.join("src"), &made, &programs, &timetable] {
        fs::create_dir_all(folder)?;
    }
    clone.init("main");
    let package = "name = \"station\"\nversion = \"0.1.0\"\n";
    let manifest = format!("[package]\n{package}edition = \"2024\"\n");
    fs::write(clone.join("Cargo.toml"), manifest)?;
    let lock = format!("version = 4\n\n[[package]]\n{package}");
    fs::write(clone.join("Cargo.lock"), lock)?;
    let script = "fn main() {\n    assert!(std::process::Command::new(\"whistle\").status().unwrap().success());\n    assert!(std::path::Path::new(&std::env::var_os(\"TIMETABLE\").unwrap()).is_dir());\n}\n";
    fs::write(clone.join("build.rs"), script)?;
    // A `-Dwarnings` of the caller's or of the project's would refuse the function that nobody calls.
    fs::write(
        clone.join("src/main.rs"),
        "fn main() {}\n\nfn depart() {}\n",
    )?;
    fs::create_dir(clone.join(".cargo"))?;
    let settings = "[build]\nrustflags = [\"-Dwarnings\"]\n";
    fs::write(clone.join(".cargo/config.toml"), settings)?;
    let commit = clone.commit_all("a train");
    let whistle = programs.join("whistle");
    fs::write(&whistle, "#!/bin/sh\n")?;
    fs::set_permissions(&whistle, Permissions::from_mode(0o755))?;
    let came = made.with_extension("came");
    let make = |more: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["callers", "make"])
            .arg(&made)
            .arg(&commit)
            .arg(&came)
            .arg(format!("--starts={}", programs.display()))
            .arg(format!("--reads=TIMETABLE={}", timetable.display()))
            .args(more)
            .env("CO_CLIPPY", TESTED)
            .env("RUSTFLAGS", "-Dwarnings")
            .current_dir(&clone)
            .status()
    };
    let told = || -> Result<Came, Box<dyn Error>> {
        Ok(serde_json::from_slice(&fs::read(&came)?)?)
    };
    let asked = "2222222222222222222222222222222222222222";
    let answers = format!("--answers=a/station@{asked}");
    if cfg!(not(target_os = "macos")) {
        assert!(!make(&[&answers])?.success() && !came.exists());
        make(&[])?;
        let told = told()?;
        assert!(
            matches!(&told, Came::Failed(why) if why.contains("starts no sandbox here")),
            "{told:?}"
        );
    }
    make(&["--in-a-fence"])?;
    let told = told()?;
    assert!(matches!(told, Came::Index), "{told:?}");
    let index = fs::read_to_string(made.with_extension("index"))?;
    assert!(index.contains("depart"), "{index}");
    assert!(!index.contains("was not read"), "{index}");
    let made_it = make(&["--in-a-fence", &answers])?;
    assert!(made_it.success(), "{made_it}");
    let mut answer = String::new();
    GzDecoder::new(File::open(&came)?).read_to_string(&mut answer)?;
    assert!(
        answer.contains(asked) && answer.contains("depart"),
        "{answer}"
    );
    assert!(!answer.contains(&commit), "{answer}");
    let tree = clone.run(&["rev-parse", "HEAD^{tree}"]);
    assert!(answer.contains(&format!("\"tree\":\"{tree}\"")), "{answer}");
    Ok(())
}
