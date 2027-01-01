//! The step of a trial that has the program make an index, with a script in the place of the program.

use std::{
    env,
    error::Error,
    fs,
    path::PathBuf,
    process::Command,
    time::{
        Duration,
        Instant,
    },
};

use co_cli::{
    cmd::update::trial::station::{
        Indexed,
        Station,
    },
    unwound::Unwound,
};
use co_core::Env;
use co_fixtures::{
    Program as _,
    github::Repo as _,
};
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Set in the process that a signal goes to.
const ALONE: &str = "STATION_ALONE";

struct World {
    folder: TempDir,
    station: Station,
}

impl World {
    /// A program that does `does` once it was asked for an index: `$folder` is that of the build, and `$came` the file that
    /// tells what came of it.
    fn new(does: &str) -> Outcome<World> {
        World::asked("callers make", does)
    }

    /// The same of a program that is asked by the words `make`, and brings a script that says them.
    fn asked(make: &str, does: &str) -> Outcome<World> {
        let folder = tempfile::tempdir()?;
        let at = |name: &str| folder.path().join(name);
        fs::create_dir(at("i"))?;
        fs::write(at("answers"), "")?;
        for version in ["1.99.0", "1.100.1", "1.200.0"] {
            fs::create_dir_all(at("toolchains").join(version))?;
        }
        fs::create_dir(at("samples"))?;
        fs::write(at("samples/compiler.txt"), "1.100.1")?;
        let script = include_str!("../../src/cmd/update/trial/index.sh");
        fs::write(at("samples/index.sh"), script.replace("callers make", make))?;
        at("co").script(&format!(
            "#!/bin/sh\n[ \"$1 $2 $3 ${{0##*/}}\" = '{make} --toolchain co-current' ] || exit 9\n\
             echo \"$4\" > '{}'\nfolder=$7 came=$9\n[ \"$(git rev-parse HEAD)\" = \"$8\" ] || exit 8\n{does}\n",
            at("told").display()
        ))?;
        let station = Station {
            program: at("co"),
            folder: at("i"),
            samples: at("samples"),
            toolchains: at("toolchains"),
            env: Env::current(),
            hosts: vec![format!("file://{}", at("answers").display())],
            longest: Station::LONGEST,
        };
        Ok(World { folder, station })
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn run(&self) -> Result<Indexed, String> {
        let unwound = Unwound::hold().map_err(|why| why.to_string())?;
        self.station.run(&unwound).map_err(|why| why.to_string())
    }
}

/// Breaks: start the program by its own name, where the daemon starts a link; take the newest compiler
/// that is laid, or refuse a program whose own one is not, or that
/// carries no clippy.
#[test]
fn a_program_makes_its_index_with_the_compiler_that_it_reads_with() -> Outcome {
    let world = World::new(
        "printf 'x depart y' > \"$folder.index\"; echo '\"index\"' > \"$came\"",
    )?;
    assert_eq!(world.run(), Ok(Indexed::Made(10)));
    let own = fs::canonicalize(world.at("toolchains/1.100.1"))?;
    assert_eq!(
        fs::read_to_string(world.at("told"))?.trim(),
        own.display().to_string()
    );

    let world = World::new("exit 3")?;
    fs::write(world.at("samples/compiler.txt"), "1.101.0")?;
    let why = "it reads code with Rust 1.101.0, which co has not laid here";
    assert_eq!(world.run(), Ok(Indexed::NotTried(why.to_owned())));
    fs::write(world.at("samples/compiler.txt"), "")?;
    let why = "it carries no clippy to read code with";
    assert_eq!(world.run(), Ok(Indexed::NotTried(why.to_owned())));
    assert!(!world.at("told").exists(), "it was started");
    Ok(())
}

/// Break: ask a program in the words of the version that tries it, so that no version could change them.
#[test]
fn a_program_is_asked_in_the_words_that_it_brings() -> Outcome {
    let world = World::asked(
        "indexes build",
        "printf depart > \"$folder.index\"; echo '\"index\"' > \"$came\"",
    )?;
    assert_eq!(world.run(), Ok(Indexed::Made(6)));
    Ok(())
}

/// Breaks: sign the commit as the user's settings ask, run a hook of theirs, or commit to the repository that the caller names.
#[test]
fn the_git_of_whoever_tries_changes_nothing() -> Outcome {
    let mut world =
        World::new("printf depart > \"$folder.index\"; echo '\"index\"' > \"$came\"")?;
    let theirs = world.at("theirs");
    fs::create_dir(&theirs)?;
    theirs.init("main");
    fs::write(theirs.join("a"), "")?;
    let before = theirs.commit_all("theirs");
    let settings = "[commit]\ngpgsign = true\n[gpg]\nprogram = /usr/bin/false\n";
    fs::write(world.at(".gitconfig"), settings)?;
    // The script that stands for the program asks git too.
    let program = fs::read_to_string(world.at("co"))?;
    world
        .at("co")
        .script(&program.replacen('\n', "\nunset GIT_DIR\n", 1))?;
    world.station.env.0.extend([
        ("HOME".into(), world.at("").into()),
        ("GIT_DIR".into(), theirs.join(".git").into()),
    ]);
    assert_eq!(world.run(), Ok(Indexed::Made(6)));
    assert_eq!(theirs.head(), before);
    Ok(())
}

/// Break: take any end for an index, or say nothing of why there is none.
#[test]
fn a_program_that_makes_no_index_fails_and_says_why() -> Outcome {
    for (does, why) in [
        (
            "printf arrive > \"$folder.index\"; echo '\"index\"' > \"$came\"",
            "does not hold `depart`",
        ),
        (
            "echo '{\"never\":\"no manifest\"}' > \"$came\"",
            "gives none: no manifest",
        ),
        (
            "echo '{\"failed\":\"no fence\"}' > \"$came\"",
            "failed: no fence",
        ),
        ("echo '{\"perhaps\":1}' > \"$came\"", "does not know"),
        (
            "echo 'a fault'; exit 3",
            "does not tell what came of it:\na fault",
        ),
    ] {
        let said = World::new(does)?.run().expect_err(does);
        assert!(said.contains(why), "{said}");
    }
    Ok(())
}

/// Breaks: call a version bad for a host that is down, or for what its build says may pass.
#[test]
fn what_is_no_fault_of_the_program_is_told_as_not_tried() -> Outcome {
    let world = World::new("echo '{\"not-now\":\"no network\"}' > \"$came\"")?;
    assert_eq!(world.run(), Ok(Indexed::NotTried("no network".to_owned())));

    let mut world = World::new("exit 3")?;
    world.station.hosts = vec![format!("file://{}", world.at("gone").display())];
    let said = world.run();
    assert!(
        matches!(&said, Ok(Indexed::NotTried(why)) if why.contains("gone does not answer")),
        "{said:?}"
    );
    assert!(!world.at("told").exists(), "it was started");

    // The host goes while the build runs.
    let world = World::new("rm \"${0%/*}/../answers\"; exit 3")?;
    let said = world.run();
    assert!(matches!(&said, Ok(Indexed::NotTried(_))), "{said:?}");
    Ok(())
}

/// Break: wait for a build without an end, or kill it before it could end what runs in its sandbox.
#[test]
fn a_build_that_takes_too_long_is_told_to_stop() -> Outcome {
    let does = "echo waits; until [ -e \"$folder.stop\" ]; do sleep 0.1; done; echo > \"$folder.ended\"";
    let mut world = World::new(does)?;
    world.station.longest = Duration::from_millis(500);
    let began = Instant::now();
    let said = world.run().expect_err("it takes too long");
    assert!(
        said.contains("took longer than") && said.ends_with("waits"),
        "{said}"
    );
    assert!(
        world.at("i/build.ended").exists() && began.elapsed() < Duration::from_secs(20)
    );
    Ok(())
}

/// Breaks: go on with a build whose trial a signal ended; kill it before it could end what runs in its sandbox.
#[test]
fn a_signal_tells_the_build_to_stop() -> Outcome {
    // The signal goes to the whole process, so a process of its own runs the trial.
    if env::var_os(ALONE).is_none() {
        let alone = Command::new(env::current_exe()?)
            .args(["--exact", "station::a_signal_tells_the_build_to_stop"])
            .env(ALONE, "1")
            .output()?;
        let said = String::from_utf8_lossy(&alone.stdout);
        assert!(
            alone.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return Ok(());
    }
    let does = "kill -TERM $PPID; until [ -e \"$folder.stop\" ]; do sleep 0.1; done; echo > \"$folder.ended\"";
    let world = World::new(does)?;
    let began = Instant::now();
    assert_eq!(world.run(), Err("ended by signal 15".to_owned()));
    assert!(
        world.at("i/build.ended").exists() && began.elapsed() < Duration::from_secs(20)
    );
    Ok(())
}
