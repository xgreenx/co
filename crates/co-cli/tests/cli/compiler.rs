//! The index that the daemon has this program compile, in a sandbox that `sandbox-exec` starts, which macOS alone has.

use std::{
    error::Error,
    fs::{
        self,
        Permissions,
    },
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::Command,
    sync::Mutex,
    thread,
};

use co_cli::cmd::daemon::compiler::{
    Carried,
    OwnCompiler,
};
use co_core::{
    Build,
    Env,
    Home,
};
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

type Outcome = Result<(), Box<dyn Error>>;

/// A compiler whose builds left something for each of `repos` in `world`.
fn compiler(world: &Path, repos: &[&str]) -> Result<OwnCompiler, Box<dyn Error>> {
    let folder = world.join("compiled");
    for repo in repos {
        fs::create_dir_all(folder.join(repo).join("target"))?;
    }
    Ok(OwnCompiler {
        folder,
        program: env!("CARGO_BIN_EXE_co").into(),
        clippy: Carried(&[]),
        home: Home::at(world),
        build: Build::at(world.join("build")),
        env: Env::current(),
        laying: Mutex::default(),
    })
}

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

/// Breaks: build on a full disk; or take back there what the builds of this one repository left alone.
#[test]
fn a_full_disk_gets_back_what_every_build_left() -> Outcome {
    let world = tempfile::tempdir()?;
    let compiler = compiler(world.path(), &["acme/station", "other/yard"])?;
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
    for repo in ["acme/station", "other/yard"] {
        assert!(!compiler.folder.join(repo).exists(), "{repo}");
    }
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
    compiler.keep_only(&[("acme/station".parse()?, [7].into())].into());
    let stands = left.map(|folder| compiler.folder.join(folder).exists());
    assert_eq!(stands, [true, true, false, false]);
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
        "#!/bin/sh\necho $(ls \"$3/target\")\ntouch \"$3/target/more\"\nexit 3\n",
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

/// Breaks: let a build go on that is told to stop; tell it as one that failed; begin the same commit anew after it; or begin
/// a newer one, or one after a build that ended, in the folder that it left.
#[test]
fn a_stopped_build_goes_on_for_the_same_commit_alone() -> Outcome {
    let world = tempfile::tempdir()?;
    let compiler = compiler(world.path(), &["acme/station/main"])?;
    fs::write(compiler.folder.join("acme/station/main/target/main"), "")?;
    // In the place of the program that compiles: it tells what it finds, leaves something and goes on until it is stopped.
    let program = world.path().join("co");
    let goes_on = world.path().join("goes-on");
    // A pipe with a name: whoever reads it waits until the build began.
    let begun = world.path().join("begun");
    let piped = Command::new("mkfifo").arg(&begun).status()?;
    assert!(piped.success());
    fs::write(
        &program,
        format!(
            "#!/bin/sh\necho $(ls \"$3/target\")\ntouch \"$3/target/more\"\n[ -e {0} ] && echo > {1}\nwhile [ -e {0} ] && [ ! -e \"$3.stop\" ]; do sleep 0.01; done\nexit 3\n",
            goes_on.display(),
            begun.display()
        ),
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
    fs::write(&program, "#!/bin/sh\necho $(basename \"$3\") $6\nexit 3\n")?;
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
    let script = "#!/bin/sh\nprintf '{\"commit\":\"%s\",\"items\":[]}' \"$4\" > \"$5\"\n[ -n \"$6\" ] || touch \"$3.stop\"\n";
    fs::write(&program, script)?;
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

/// Breaks: try a stranger's code again that ended this program, or never one that lacked the network.
#[test]
fn a_stranger_s_build_is_tried_again_for_the_network_alone() -> Outcome {
    let world = tempfile::tempdir()?;
    let program = world.path().join("co");
    let commit = "a".repeat(40).parse()?;
    let made = |script: &str, place| -> Result<Unmade, Box<dyn Error>> {
        fs::write(&program, format!("#!/bin/sh\n{script}\n"))?;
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
    let no_network = made("echo no network; exit 75", theirs)?;
    assert_eq!(no_network, Unmade::ForNow(said("no network")));
    let broke = "echo it broke >&2; exit 1";
    assert_eq!(made(broke, theirs)?, Unmade::ByCommit(said("it broke")));
    assert_eq!(
        made(broke, Place::Request(7))?,
        Unmade::ForNow(said("it broke"))
    );
    Ok(())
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
    fs::write(&program, "#!/bin/sh\n\"$CO_CLIPPY\"\nexit 3\n")?;
    fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    let commit = "a".repeat(40).parse()?;
    for said in ["the first", "the first", "the next"] {
        let compiler = OwnCompiler {
            program: program.clone(),
            clippy: Carried(saying(said)?),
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
        assert_eq!(files.count(), 1, "beside the folders that builds write in");
    }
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
    let carries = Carried(saying("carried")?);
    let named = Env([("CO_CLIPPY".into(), "/no/clippy".into())].into());
    assert_eq!(
        carries.serves(&named, &program, laid.path())?,
        Path::new("/no/clippy")
    );
    let carried = carries.serves(&plain, &program, laid.path())?;
    assert_eq!(Command::new(carried).output()?.stdout, b"carried\n");
    assert_eq!(Carried(&[]).serves(&plain, &program, laid.path())?, beside);
    Ok(())
}

/// The daemon's own way, with the real compiler and by a link, as `co update` leaves one. Breaks: have cargo call the link,
/// which the sandbox starts no program behind; have it call another program than this one; read the folder's
/// files in place of the commit's; compile outside of the sandbox; hand a build script the
/// daemon's tokens; keep what a commit left that does not compile for an index; or tell more than its first error.
#[cfg(target_os = "macos")]
#[test]
fn this_program_compiles_the_index_of_a_commit() -> Outcome {
    use co_fixtures::github::Repo as _;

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
    // The one that this test is built with, else what `cargo build --release` makes in the clippy's folder.
    let clippy = option_env!("TESTED_CLIPPY").unwrap_or(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../clippy/1.100.1/target/release/co-clippy"
    ));
    env.0.insert("CO_CLIPPY".into(), clippy.into());
    let link = world.path().join("co-current");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_co"), &link)?;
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
