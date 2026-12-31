//! The step of a trial that has the program make an index, with a script in the place of the program.

use std::{
    error::Error,
    fs,
    path::PathBuf,
    time::{
        Duration,
        Instant,
    },
};

use co_cli::cmd::update::trial::station::{
    Indexed,
    Station,
};
use co_fixtures::Program as _;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

struct World {
    folder: TempDir,
    station: Station,
}

impl World {
    /// A program that does `does` once it was asked for an index: `$folder` is that of the build, and `$came` the file that
    /// tells what came of it.
    fn new(does: &str) -> Outcome<World> {
        let folder = tempfile::tempdir()?;
        let at = |name: &str| folder.path().join(name);
        fs::create_dir(at("i"))?;
        fs::write(at("answers"), "")?;
        for version in ["1.9.9", "1.100.1", "1.101.0.half", "1.99.0"] {
            fs::create_dir_all(at("toolchains").join(version))?;
        }
        at("co").script(&format!(
            "#!/bin/sh\n[ \"$1 $2 $3 ${{0##*/}}\" = 'callers make --toolchain co-current' ] || exit 9\n\
             echo \"$4\" > '{}'\nfolder=$5 came=$7\n[ \"$(git rev-parse HEAD)\" = \"$6\" ] || exit 8\n{does}\n",
            at("told").display()
        ))?;
        let mut station =
            Station::of(&at("co"), at("i"), &at("toolchains"))?.ok_or("none")?;
        station.hosts = vec![format!("file://{}", at("answers").display())];
        Ok(World { folder, station })
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn run(&self) -> Result<Indexed, String> {
        self.station.run().map_err(|why| why.to_string())
    }
}

/// Breaks: start the program by its own name, where the daemon starts a link; take the compiler whose name comes last as a word,
/// or one that is half laid.
#[test]
fn a_program_makes_its_index_with_the_newest_compiler_that_is_laid() -> Outcome {
    let world = World::new(
        "printf 'x depart y' > \"$folder.index\"; echo '\"index\"' > \"$came\"",
    )?;
    assert_eq!(world.run(), Ok(Indexed::Made(10)));
    let newest = fs::canonicalize(world.at("toolchains/1.100.1"))?;
    assert_eq!(
        fs::read_to_string(world.at("told"))?.trim(),
        newest.display().to_string()
    );
    let none = Station::of(&world.at("co"), world.at("i"), &world.at("elsewhere"))?;
    assert!(none.is_none());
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
