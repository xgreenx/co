//! The compiler in a folder of its own, laid from archives that the test packs.

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsStr,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    process::Command as Process,
    sync::{
        Barrier,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    thread,
};

use co_callers::{
    Compiler,
    MakeError,
};
use co_cli::cmd::toolchain::{
    Archive,
    OwnToolchain,
    OwnToolchains,
    ToolchainError,
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    System,
};
use co_run::ProgramFolders;
use sha2::{
    Digest as _,
    Sha256,
};
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// The system, for which curl brings the one archive that is packed.
struct Server {
    world: TempDir,
    archive: Vec<u8>,
    /// How often it was fetched.
    fetched: AtomicUsize,
}

impl CommandRunner for Server {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        if command.argv().first().map(String::as_str) != Some("/usr/bin/curl") {
            return System::default().run(command);
        }
        self.fetched.fetch_add(1, Ordering::SeqCst);
        Ok(Done {
            program: "curl".to_owned(),
            code: Some(0),
            signal: None,
            stdout: self.archive.clone(),
            stderr: Vec::new(),
        })
    }
}

impl Server {
    /// One whose archive has a cargo, below its own folder and its part's as the Rust project packs one, and an installer
    /// beside the part.
    fn open() -> Result<Server, Box<dyn Error>> {
        let world = tempfile::tempdir()?;
        let packed = world.path().join("packed");
        let bin = packed.join("cargo-1/cargo/bin");
        fs::create_dir_all(&bin)?;
        fs::write(bin.join("cargo"), "a cargo")?;
        fs::write(packed.join("cargo-1/install.sh"), "an installer")?;
        let tar = Process::new("tar")
            .args(["-cf", "-", "-C"])
            .arg(&packed)
            .arg("cargo-1")
            .output()?;
        assert!(tar.status.success());
        Ok(Server {
            world,
            archive: tar.stdout,
            fetched: AtomicUsize::new(0),
        })
    }

    /// The compilers whose one part has the SHA-256 `named`.
    fn toolchains(&self, named: String) -> OwnToolchains {
        OwnToolchains {
            folder: self.world.path().join("toolchains"),
            compiler: Compiler::SERVES,
            archives: Vec::leak(vec![Archive {
                url: "https://station.test/cargo.tar.xz",
                sha256: named.leak(),
            }]),
        }
    }

    /// Those of the archive that it gives.
    fn whole(&self) -> OwnToolchains {
        self.toolchains(hex::encode(Sha256::digest(&self.archive)))
    }

    /// What lies in the folder `within` the compilers'.
    fn lies(&self, within: &str) -> Result<Vec<String>, Box<dyn Error>> {
        let mut names = fs::read_dir(self.world.path().join("toolchains").join(within))?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<Result<Vec<_>, io::Error>>()?;
        names.sort();
        Ok(names)
    }
}

/// Breaks: fetch it at each start; or lay the installer too.
#[test]
fn a_compiler_is_laid_once() -> Outcome {
    let server = Server::open()?;
    let toolchains = server.whole();
    let first = toolchains.laid(&server)?;
    assert_eq!(fs::read_to_string(first.cargo())?, "a cargo");
    assert_eq!(server.lies(Compiler::SERVES.version())?, ["bin"]);
    assert_eq!(toolchains.laid(&server)?, first);
    assert_eq!(server.fetched.load(Ordering::SeqCst), 1);
    Ok(())
}

/// Break: know the compiler that serves alone.
#[test]
fn a_commit_names_each_compiler_that_this_program_brings_and_no_other() -> Outcome {
    let names = |channel: &str| {
        Compiler::named_in(&format!("[toolchain]\nchannel = \"{channel}\"\n"))
    };
    assert_eq!(names("1.101.0")?, Compiler::SERVES);
    assert_eq!(names("1.100.1")?, Compiler::V1_100_1);
    for channel in ["1.101", "stable", "1.99.0"] {
        let refused = names(channel);
        assert!(
            matches!(&refused, Err(MakeError::OtherCompiler { named }) if named == channel),
            "{refused:?}"
        );
    }
    Ok(())
}

/// Breaks: lay the compiler before in the folder of the one that serves; or fetch the parts of one for the other.
#[test]
fn each_compiler_lies_in_a_folder_of_its_own_and_has_its_own_parts() -> Outcome {
    let server = Server::open()?;
    let serves = server.whole();
    let before = OwnToolchains {
        compiler: Compiler::V1_100_1,
        ..serves.clone()
    };
    serves.laid(&server)?;
    before.laid(&server)?;
    assert_eq!(server.lies("")?, ["1.100.1", "1.101.0", "lock"]);
    for compiler in Compiler::KNOWN {
        let of = serves.with(compiler);
        assert_eq!((of.compiler, &of.folder), (compiler, &serves.folder));
        let named = ["rustc", "cargo", "rust-std", "rustc-dev", "llvm-tools"]
            .map(|part| format!("/{part}-{}-", compiler.version()));
        assert_eq!(of.archives.len(), named.len());
        for (archive, named) in of.archives.iter().zip(named) {
            assert!(archive.url.contains(&named), "{}", archive.url);
        }
    }
    Ok(())
}

/// Breaks: remove the one that serves where nobody names it, or what is no compiler.
#[test]
fn a_compiler_that_nobody_names_goes() -> Outcome {
    let server = Server::open()?;
    let toolchains = server.whole();
    toolchains.keep(&[])?;
    toolchains.laid(&server)?;
    for name in ["1.99.0", "1.100.1", "cargo-home"] {
        fs::create_dir(toolchains.folder.join(name))?;
    }
    toolchains.keep(&[Compiler::V1_100_1])?;
    let left = ["1.100.1", "1.101.0", "cargo-home", "lock"];
    assert_eq!(server.lies("")?, left);
    toolchains.keep(&[])?;
    assert_eq!(server.lies("")?, left[1..]);
    Ok(())
}

/// Break: unpack an archive before its SHA-256 is compared.
#[test]
fn an_archive_of_another_sha_256_is_not_laid() -> Outcome {
    let server = Server::open()?;
    let toolchains = server.toolchains("0".repeat(64));
    let why = toolchains.laid(&server).expect_err("another archive");
    assert!(matches!(why, ToolchainError::Fetch(_)), "{why}");
    let half = format!("{}.half", Compiler::SERVES.version());
    assert_eq!(server.lies("")?, [half.as_str(), "lock"]);
    assert!(server.lies(&half)?.is_empty());
    Ok(())
}

/// Break: go on from the half that a killed program left.
#[test]
fn a_half_laid_compiler_is_laid_anew() -> Outcome {
    let server = Server::open()?;
    let version = Compiler::SERVES.version();
    let half = server
        .world
        .path()
        .join(format!("toolchains/{version}.half"));
    fs::create_dir_all(&half)?;
    fs::write(half.join("left"), "")?;
    server.whole().laid(&server)?;
    assert_eq!(server.lies(version)?, ["bin"]);
    assert_eq!(server.lies("")?, [version, "lock"]);
    Ok(())
}

/// Break: lay it without the lock.
#[test]
fn two_at_once_lay_one_compiler() -> Outcome {
    let server = Server::open()?;
    let toolchains = server.whole();
    let both = Barrier::new(2);
    let lay = || {
        both.wait();
        toolchains.laid(&server).map_err(|e| e.to_string())
    };
    let laid = thread::scope(|scope| {
        [scope.spawn(lay), scope.spawn(lay)].map(|one| one.join().expect("it lays"))
    });
    assert_eq!(laid[0], laid[1]);
    assert!(laid[0].is_ok(), "{laid:?}");
    assert_eq!(server.fetched.load(Ordering::SeqCst), 1);
    Ok(())
}

/// Breaks: leave rustup's folder on `PATH`; put the compiler behind the caller's folders; or keep a wrapper, flags or a
/// home of cargo's that the caller names.
#[test]
fn what_it_starts_finds_this_compiler_alone() -> Outcome {
    let server = Server::open()?;
    let own: OwnToolchain = server.whole().laid(&server)?;
    let home = tempfile::tempdir()?;
    let at = |below: &str| home.path().join(below).display().to_string();
    fs::create_dir_all(at(".cargo/bin"))?;
    fs::write(at(".cargo/bin/rustup"), "")?;
    let path = format!("{}:/usr/bin:/opt/cargo/bin", at(".cargo/bin"));
    let given = [
        ("PATH", &*path),
        ("HOME", home.path().to_str().ok_or("a name")?),
        ("CARGO_HOME", "/opt/cargo"),
        ("RUSTC", "/opt/rustc"),
        ("RUSTC_WRAPPER", "/opt/wrapper"),
        ("RUSTUP_TOOLCHAIN", "nightly"),
        ("RUSTFLAGS", "-C linker=/opt/linker"),
        ("RUSTDOCFLAGS", "-C linker=/opt/linker"),
    ];
    let env = Env(given
        .map(|(name, value)| (name.into(), value.into()))
        .into());
    let bin = own.root().join("bin");
    let path = format!("{}:/usr/bin:{}", bin.display(), at(".foundry/bin"));
    let cargo_home = own.root().with_file_name("cargo-home");
    let named: BTreeMap<&OsStr, PathBuf> = [
        ("CARGO_HOME", cargo_home.as_path()),
        ("HOME", home.path()),
        ("PATH", Path::new(&path)),
        ("RUSTC", bin.join("rustc").as_path()),
        ("RUSTDOC", bin.join("rustdoc").as_path()),
    ]
    .map(|(name, value)| (OsStr::new(name), value.to_owned()))
    .into();
    let env = own.env(env, &ProgramFolders::default()).0;
    let told = env.iter();
    let told: BTreeMap<_, _> = told
        .map(|(name, value)| (name.as_os_str(), PathBuf::from(value)))
        .collect();
    assert_eq!(told, named);
    Ok(())
}
