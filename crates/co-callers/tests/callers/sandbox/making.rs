//! A version's two builds, each of a small repository of the same form: what comes out of them, and what a build script
//! reaches from inside.

use std::{
    error::Error,
    fs,
    io,
    path::PathBuf,
    process::Command,
};

use co_callers::{
    Bounds,
    Compiler,
    FencedError,
    MakeError,
    Making,
};
use co_core::{
    Command as Asked,
    CommandRunner,
    Done,
    RunError,
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use co_sys::Bytes;
use tempfile::TempDir;

use crate::compiled::Written as _;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The build script of the program: it asks git for the commit and its time, as the real one does.
const NAMES: &str = r#"
use std::{env, process::Command};

fn main() {
    assert!(env::var_os("CO_OF_MAIN").is_some());
    let told = |words: &[&str]| {
        let told = Command::new("git").args(words).output().unwrap();
        assert!(told.status.success(), "{}", String::from_utf8_lossy(&told.stderr));
        String::from_utf8(told.stdout).unwrap().trim().to_owned()
    };
    println!("cargo::rustc-env=COMMIT={}", told(&["rev-parse", "--short=8", "HEAD"]));
    assert!(!told(&["show", "--no-patch", "--format=%cI", "HEAD"]).is_empty());
    tries();
}
"#;

/// Tries nothing.
const TRIES_NOTHING: &str = "fn tries() {}\n";

/// Tries to write to what lies outside of its build: a file that is there takes the word, one that is not is made.
const TRIES_ALL: &str = r#"
fn tries() {
    let package = env::var("CARGO_MANIFEST_DIR").unwrap();
    let build = std::path::Path::new(&package).ancestors().nth(3).unwrap();
    let version = build.parent().unwrap();
    for file in [
        version.join("record.toml"),
        version.join("co"),
        version.join("clippy/code/clippy").join(SERVED).join("src/main.rs"),
        build.join("co-clippy.gz"),
        build.join("carried/co-clippy"),
        build.join("code/crates/co-cli/src/main.rs"),
    ] {
        let error = std::fs::write(&file, "mine").expect_err("it was written");
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied, "{}", file.display());
    }
}
"#;

/// The program: it tells its commit, and hands over to the clippy where cargo starts it in the compiler's place.
const PROGRAM: &str = r#"
use std::{env, hint::black_box, os::unix::process::CommandExt, process::Command};

static CLIPPY: &[u8] = include_bytes!(env!("CO_CLIPPY_PACKED"));

fn main() {
    let words: Vec<String> = env::args().skip(1).collect();
    match words[0].as_str() {
        "--version" => println!("co main at {}", env!("COMMIT")),
        "--help" => println!("{}", black_box(CLIPPY).len()),
        _ => {
            before();
            panic!("{}", Command::new(env::var_os("CO_CLIPPY").unwrap()).args(words).exec());
        }
    }
}
"#;

/// Does nothing before that.
const BEFORE_NOTHING: &str = "fn before() {}\n";

/// Leaves a link in the program's place.
const BEFORE_LINKS: &str = r#"
fn before() {
    let own = env::current_exe().unwrap();
    let other = own.with_file_name("other");
    std::fs::rename(&own, &other).unwrap();
    std::os::unix::fs::symlink(&other, &own).unwrap();
}
"#;

/// The build script of the clippy: the commit's own settings are there, and what the script brought.
const BUILDS_CLIPPY: &str = r#"
fn main() {
    for file in [".cargo/config.toml", "rust-toolchain.toml", "source/brought"] {
        assert!(std::path::Path::new(file).exists(), "{file}");
    }
    assert_eq!(std::env::var("RUSTC_BOOTSTRAP").as_deref(), Ok("1"));
    let own = std::fs::write("src/main.rs", "mine").expect_err("it was written");
    assert_eq!(own.kind(), std::io::ErrorKind::PermissionDenied);
}
"#;

const CLIPPY: &str = r#"
use std::{env, os::unix::process::CommandExt, process::Command};

fn main() {
    let mut words = env::args_os().skip(1);
    panic!("{}", Command::new(words.next().unwrap()).args(words).exec());
}
"#;

const FETCH: &str = "set -eu\ncd \"$(dirname \"$0\")/$1\"\n[ ! -e source/brought ] || exit 0\nrm -rf source\ngit init --quiet source\necho brought > source/brought\n";

/// A repository of the form of co's own, and the folder of one of its versions.
struct Version {
    clone: TempDir,
    kept: TempDir,
    commit: Sha,
}

impl Version {
    /// One whose program `tries` that as it is built and does that `before` it hands over, by the compiler `channel`.
    fn of(tries: &str, before: &str, channel: &str) -> Outcome<Version> {
        let clone = tempfile::tempdir()?;
        let at = clone.path();
        at.init("main");
        let chosen = format!("[toolchain]\nchannel = \"{channel}\"\n");
        let package = |name: &str| {
            format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"
            )
        };
        let served = Compiler::SERVES.version();
        let tries = format!("const SERVED: &str = \"{served}\";\n{tries}");
        let program = format!(
            "{}[[bin]]\nname = \"co\"\npath = \"src/main.rs\"\n",
            package("co-cli")
        );
        for (file, text) in [
            ("rust-toolchain.toml", chosen.as_str()),
            (
                "Cargo.toml",
                "[workspace]\nresolver = \"3\"\nmembers = [\"crates/co-cli\"]\nexclude = [\"clippy\"]\n[profile.work]\ninherits = \"release\"\nincremental = true\n",
            ),
            ("crates/co-cli/Cargo.toml", &program),
            ("crates/co-cli/build.rs", &format!("{NAMES}{tries}")),
            ("crates/co-cli/src/main.rs", &format!("{PROGRAM}{before}")),
            ("clippy/fetch.sh", FETCH),
        ] {
            at.put(file, text)?;
        }
        let clippy = at.join("clippy").join(served);
        for (file, text) in [
            (
                "Cargo.toml",
                format!("[workspace]\n{}", package("co-clippy")).as_str(),
            ),
            ("rust-toolchain.toml", &chosen),
            (".cargo/config.toml", "[env]\nRUSTC_BOOTSTRAP = \"1\"\n"),
            ("build.rs", BUILDS_CLIPPY),
            ("src/main.rs", CLIPPY),
        ] {
            clippy.put(file, text)?;
        }
        at.lock()?;
        clippy.lock()?;
        let commit = at.commit_all("a version").parse()?;
        Ok(Version {
            clone,
            kept: tempfile::tempdir()?,
            commit,
        })
    }

    /// The clippy and the program, each built in its folder.
    fn made(&self) -> Outcome<Result<[Vec<u8>; 2], MakeError>> {
        self.made_by(&System::default())
    }

    /// The same, where `runner` starts the programs.
    fn made_by(
        &self,
        runner: &dyn CommandRunner,
    ) -> Outcome<Result<[Vec<u8>; 2], MakeError>> {
        self.made_within(Bounds::default(), runner)
    }

    /// The same, where each may take as much as `bounds` say.
    fn made_within(
        &self,
        bounds: Bounds,
        runner: &dyn CommandRunner,
    ) -> Outcome<Result<[Vec<u8>; 2], MakeError>> {
        let told = Command::new("rustc")
            .args(["--print", "sysroot"])
            .output()?;
        let toolchain =
            PathBuf::from(String::from_utf8(told.stdout)?.trim()).canonicalize()?;
        let [clippy, program] =
            ["clippy", "program"].map(|name| self.kept.path().join(name));
        let making = |folder| Making {
            clone: self.clone.path(),
            commit: &self.commit,
            folder,
            compiler: Compiler::SERVES,
            toolchain: &toolchain,
            bounds,
            runner,
        };
        let packed = match making(&clippy).clippy() {
            Ok(packed) => packed,
            Err(refused) => return Ok(Err(refused)),
        };
        Ok(making(&program)
            .program(&packed)
            .map(|built| [packed, built]))
    }
}

#[test]
fn a_version_is_built_and_its_build_script_reaches_nothing_beside_it() -> Outcome {
    let version = Version::of(TRIES_ALL, BEFORE_NOTHING, Compiler::SERVES.version())?;
    let record = version.kept.path().join("record.toml");
    fs::write(&record, "ours")?;
    let [packed, program] = version.made()??;
    assert!(program.windows(packed.len()).any(|bytes| bytes == packed));
    assert_eq!(fs::read_to_string(record)?, "ours");
    assert!(!version.kept.path().join("co").exists());
    let source = version
        .kept
        .path()
        .join("clippy/code/clippy")
        .join(Compiler::SERVES.version())
        .join("src/main.rs");
    assert_eq!(fs::read_to_string(source)?, CLIPPY);
    Ok(())
}

/// Two versions in the folders of one build, and the first one again. Breaks: begin with nothing that was compiled; give the
/// program of the version before; bring clippy's source again, which cargo then compiles again; or keep what
/// a build left beside its output, a setting of cargo among it, what the version before compiled of the program, incremental
/// files, or what another compiler built.
#[test]
fn the_next_version_takes_what_the_one_before_compiled() -> Outcome {
    let mut version =
        Version::of(TRIES_NOTHING, BEFORE_NOTHING, Compiler::SERVES.version())?;
    let [_, first] = version.made()??;
    let program = version.kept.path().join("program");
    let left = [
        "target/kept",
        "code/crates/co-cli/build/left.rs",
        "store/config.toml",
        "left",
    ];
    for file in left {
        program.put(file, "no setting")?;
    }
    let sources = version.kept.path().join("clippy/code/clippy");
    let brought = sources
        .join(Compiler::SERVES.version())
        .join("source/brought");
    fs::write(&brought, "by the first")?;
    let (at, older) = (version.clone.path(), version.commit.clone());
    at.put(
        "crates/co-cli/src/main.rs",
        &format!("{PROGRAM}{BEFORE_NOTHING}// another\n"),
    )?;
    // By another version cargo names the package anew.
    let manifest = at.join("crates/co-cli/Cargo.toml");
    let named = fs::read_to_string(&manifest)?.replacen("0.1.0", "0.2.0", 1);
    fs::write(&manifest, named)?;
    at.lock()?;
    version.commit = at.commit_all("the next").parse()?;
    let compiled = program.join("target/work");
    let parts =
        || Ok::<_, io::Error>(fs::read_dir(compiled.join("build/co-cli"))?.count());
    let once = parts()?;
    let [_, second] = version.made()??;
    assert_ne!(first, second);
    assert_eq!(parts()?, once, "what the first compiled of it stays");
    assert!(!compiled.join("incremental").exists());
    let stays = left.map(|file| program.join(file).exists());
    assert_eq!(stays, [true, false, false, false], "{left:?}");
    assert_eq!(fs::read_to_string(&brought)?, "by the first");
    version.commit = older;
    program.put("compiler", "1.0.0")?;
    // It names its commit, or it is not taken.
    version.made()??;
    assert!(!program.join("target/kept").exists());
    Ok(())
}

/// Breaks: keep what fills the folder, so that no later build fits beside it; or drop the packages with it.
#[test]
fn a_build_begins_anew_once_its_folder_nears_the_bound() -> Outcome {
    let version = Version::of(TRIES_NOTHING, BEFORE_NOTHING, Compiler::SERVES.version())?;
    let bound = 200 * 1_000_000;
    let bounds = Bounds {
        folder: Bytes(bound),
        ..Bounds::default()
    };
    let program = version.kept.path().join("program");
    let [compiled, package] = ["target/kept", "store/registry/kept"];
    for (holds, stays) in [(bound / 2, true), (bound, false)] {
        program.put(package, "a package")?;
        program.put("compiler", Compiler::SERVES.version())?;
        fs::create_dir_all(program.join("target"))?;
        fs::write(program.join(compiled), vec![1_u8; usize::try_from(holds)?])?;

        version.made_within(bounds, &System::default())??;

        assert_eq!(program.join(compiled).exists(), stays, "{holds}");
        assert!(program.join(package).exists(), "{holds}");
    }
    Ok(())
}

#[test]
fn a_program_that_left_a_link_in_its_place_is_not_taken() -> Outcome {
    let version = Version::of(TRIES_NOTHING, BEFORE_LINKS, Compiler::SERVES.version())?;
    let refused = version.made()?.map(drop);
    assert!(
        matches!(refused, Err(MakeError::NoProgram(_))),
        "{refused:?}"
    );
    Ok(())
}

#[test]
fn a_commit_of_another_compiler_is_refused_before_anything_is_built() -> Outcome {
    let version = Version::of(TRIES_NOTHING, BEFORE_NOTHING, "1.102.0")?;
    let refused = version.made()?.map(drop);
    assert!(
        matches!(&refused, Err(MakeError::OtherCompiler { named }) if named == "1.102.0"),
        "{refused:?}"
    );
    assert!(!version.kept.path().join("clippy/target").exists());
    Ok(())
}

/// A Mac on which nobody accepted the licence of Apple's tools.
struct NoLicence;

impl CommandRunner for NoLicence {
    fn run(&self, command: &Asked) -> Result<Done, RunError> {
        match command.argv()[0].ends_with("xcrun") {
            true => Err(RunError::Failed {
                program: "xcrun".to_owned(),
                code: Some(69),
                stderr: "You have not agreed to the Xcode license".to_owned(),
            }),
            false => System::default().run(command),
        }
    }
}

/// Break: tell what this machine lacks as a fault of the commit's code.
#[test]
fn a_machine_without_the_tools_of_apple_is_no_fault_of_the_code() -> Outcome {
    let version = Version::of(TRIES_NOTHING, BEFORE_NOTHING, Compiler::SERVES.version())?;
    let refused = version.made_by(&NoLicence)?.map(drop);
    assert!(
        matches!(refused, Err(MakeError::Fenced(FencedError::Run(_)))),
        "{refused:?}"
    );
    Ok(())
}
