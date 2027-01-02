//! The same in the sandbox of macOS, with the real compiler.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    sync::mpsc::{
        self,
        Receiver,
    },
};

use co_callers::{
    Compiler,
    LeftIn,
};
use co_cli::cmd::toolchain::OwnToolchains;
use co_core::company::Settings;
use co_fixtures::{
    ExitsWithin as _,
    Program as _,
};

use super::*;

/// A run of the queue sets it, and `xcrun` then starts `xcodebuild` for each question: seconds in place of a hundredth of
/// one, and more beside other builds. The daemon has none.
const NO_CACHE: &str = "xcrun_nocache";

/// How long a build has to begin its script, or to end once it took too long: a second or two on a machine with nothing else
/// to do.
const WAITS: Duration = Duration::from_secs(120);

/// What the first writer said into the pipe of a build that never ends. The pipe stays open: whoever opens it to write waits
/// for a reader.
struct Begun {
    /// The pid of the build's script; empty where the build ended before that ran.
    pid: String,
    pipe: File,
}

/// A repository whose build never ends, in the way that a daemon has it built.
struct Endless {
    world: TempDir,
    clone: PathBuf,
    commit: Sha,
    station: PathBuf,
    /// A pipe with a name, where a build may write: whoever reads it waits until the script runs, or the build ended.
    begun: PathBuf,
}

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
            "/../../clippy/1.101.0/target/release/co-clippy"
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

    /// Opens the pipe, which waits for a writer.
    fn listens(&self) -> Receiver<io::Result<Begun>> {
        let (tells, told) = mpsc::channel();
        let begun = self.begun.clone();
        thread::spawn(move || {
            let reads = || {
                let mut pipe = File::open(begun)?;
                // One read takes what one writer wrote: so few bytes go into a pipe at once.
                let mut pid = [0; 32];
                let read = pipe.read(&mut pid)?;
                let pid = String::from_utf8_lossy(&pid[..read]).into_owned();
                Ok(Begun { pid, pipe })
            };
            tells.send(reads())
        });
        told
    }

    /// What tells what came of it.
    fn came(&self) -> PathBuf {
        self.station.join("7.came")
    }
}

/// Break: let a build of an index go on for ever where no daemon waits for it.
#[test]
fn a_build_ends_by_itself_once_it_took_too_long() -> Outcome {
    let endless = Endless::open()?;
    let listens = endless.listens();
    let mut make = endless.make(&["--longest", "5"])?;
    let begun = listens
        .recv_timeout(WAITS)
        .map_err(|_| "neither the build's script nor its end wrote into the pipe")??;
    let ended = make
        .exits_within(WAITS)
        .ok_or("the build goes on past its longest time")?;
    drop(begun.pipe);
    assert_eq!(ended.code(), Some(1));
    assert!(!endless.came().exists(), "another try may give an index");
    LeftIn(&endless.station.join("building")).end()?;
    Ok(())
}

/// Break: let a folder come to the common path while a program of the build before, whose daemon ended, still runs and may
/// write there.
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
    let listens = endless.listens();
    let mut make = endless.make(&[])?;
    let Begun { pid, pipe } = listens
        .recv_timeout(WAITS)
        .map_err(|_| "neither the build's script nor its end wrote into the pipe")??;
    // A build in the sandbox has a group of its own.
    killpg(Pid::from_raw(make.id().cast_signed()), Signal::SIGKILL)?;
    make.exits_within(WAITS).ok_or("what was killed goes on")?;
    drop(pipe);
    assert!(!pid.is_empty(), "the build ended before its script ran");
    assert!(Cut::runs(&pid)?, "its watch is dead, and it goes on");
    let repo = "acme/station".parse()?;
    let made = compiler.index(
        &repo,
        Place::Main,
        &endless.clone,
        ToRead::of(&endless.commit, &USUAL),
    );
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
    // By the variable, which rustup's `rustc` obeys and a toolchain's own passes over: that one knows no `+version`.
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .env("RUSTUP_TOOLCHAIN", version)
        .output()?;
    assert!(sysroot.status.success(), "{sysroot:?}");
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
    env.0.remove(OsStr::new(NO_CACHE));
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
    let index = compiler.index(
        &"acme/station".parse()?,
        Place::Main,
        &clone,
        ToRead::of(&commit, &USUAL),
    )?;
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
        .env_remove(NO_CACHE)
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
/// daemon's tokens; leave out why a commit does not compile; or tell other people's own words.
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
    env.0.remove(OsStr::new(NO_CACHE));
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
    let index = compiler.index(&repo, Place::Main, &clone, ToRead::of(&good, &USUAL))?;
    assert_eq!(index.commit(), &good);
    let written = String::from_utf8(index.written()?)?;
    assert!(written.contains("depart"), "{written}");
    let left = compiler.folder.join("acme/station/main");
    assert!(left.exists(), "the next build goes on from this one");
    let lacks = |place: Place| -> Result<String, Box<dyn Error>> {
        let index = compiler.index(&repo, place, &clone, ToRead::of(&bad, &USUAL))?;
        let index = String::from_utf8(index.written()?)?;
        let why = index.split_once(r#""The code of the top folder was not read":""#);
        let (_, why) = why.ok_or("it compiled")?;
        Ok(why.split('"').next().unwrap_or_default().to_owned())
    };
    let own = lacks(Place::Request(7))?;
    let error = "cannot find function `arrive` in this scope, at src/main.rs:2:5";
    assert!(own.contains(error), "{own}");
    let theirs = lacks(OTHERS)?;
    assert!(
        theirs.contains("does not compile here") && !theirs.contains("arrive"),
        "of others: {theirs}"
    );
    let own = compiler.folder.join("acme/station/7/target");
    assert!(own.exists(), "it began as a copy of main's");
    Ok(())
}

/// Breaks: compile again, for another version of this program, what the same clippy read; or keep what a clippy said once
/// another one serves.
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
        program.copy_of(env!("CARGO_BIN_EXE_co").as_ref())?;
        fs::write(Settings::made_note(&program), env!("CARGO_BIN_EXE_co"))?;
        let compiler = OwnCompiler {
            program,
            clippy,
            ..compiler(world.path(), &[])?
        };
        compiler.index(
            &"acme/station".parse()?,
            Place::Main,
            &clone,
            ToRead::of(&commit, &USUAL),
        )?;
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
