//! The compiler that this program starts for the company: rustc and cargo in a folder of its own, laid from the archives of
//! the Rust project, each taken by its SHA-256.

use std::{
    ffi::OsString,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_callers::Compiler;
use co_command::curl::CurlCall;
use co_core::{
    Command,
    CommandRunner,
    Env,
    IfThere as _,
    RunError,
};
use co_run::{
    PastBuilds as _,
    WithoutToolchain as _,
};
use co_sys::FileLock;
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

/// How long the server has to take the connection.
const CONNECT: Duration = Duration::from_secs(30);
/// How long the fetch of one archive may take.
const FETCH: Duration = Duration::from_secs(10 * 60);
/// How long the unpacking of one may take.
const UNPACK: Duration = Duration::from_secs(5 * 60);
/// The most bytes that an archive has.
const LARGEST: u64 = 500_000_000;
/// The programs of the system that bring one.
const CURL: &str = "/usr/bin/curl";
const TAR: &str = "/usr/bin/tar";

/// One part of a compiler, as the Rust project gives it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Archive {
    /// Its address.
    pub url: &'static str,
    /// Its SHA-256.
    pub sha256: &'static str,
}

/// The parts of [`Compiler::V1_100_1`] for macOS on Apple's chips: those that build a program, and those that a clippy of
/// ours links. The numbers are the `xz_hash` of https://static.rust-lang.org/dist/channel-rust-1.100.1.toml.
const V1_100_1: [Archive; 5] = [
    Archive {
        url: "https://static.rust-lang.org/dist/2026-11-27/rustc-1.100.1-aarch64-apple-darwin.tar.xz",
        sha256: "48a4996564c1abca4cc127fb6c4a074fa3f30a5a4e28541352410507dd994201",
    },
    Archive {
        url: "https://static.rust-lang.org/dist/2026-11-27/cargo-1.100.1-aarch64-apple-darwin.tar.xz",
        sha256: "cac3f5071773bce283547d7077c6503762d416f30eaf6cfdb0fca7664bd1887f",
    },
    Archive {
        url: "https://static.rust-lang.org/dist/2026-11-27/rust-std-1.100.1-aarch64-apple-darwin.tar.xz",
        sha256: "8095a1b29a4ea8cc9233515a47aacc7708c2ff79a5b9b914242ce4dff1627b84",
    },
    Archive {
        url: "https://static.rust-lang.org/dist/2026-11-27/rustc-dev-1.100.1-aarch64-apple-darwin.tar.xz",
        sha256: "2a11cbf5d155d4efa91672daab5f88b5b203d4c2abd7c0370f351f01a26981f3",
    },
    Archive {
        url: "https://static.rust-lang.org/dist/2026-11-27/llvm-tools-1.100.1-aarch64-apple-darwin.tar.xz",
        sha256: "82033b7ab7a1dfbf4a34e7520cc8d1c743561db5ddd26b0c555bf624dc30790f",
    },
];

/// Why the compiler is not there.
#[derive(Debug, Error)]
pub enum ToolchainError {
    /// An archive did not come, or did not unpack.
    #[error("the compiler was not laid: {0}")]
    Run(#[from] RunError),
    /// Another file came.
    #[error("the compiler was not laid: {url} has the SHA-256 {got}, not {named}")]
    Other {
        /// Its address.
        url: &'static str,
        /// The SHA-256 of what came.
        got: String,
        /// The one that this program names.
        named: &'static str,
    },
    /// A file or folder did not read, write or go.
    #[error("the compiler was not laid: {}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// The compilers in a folder that this program alone writes, each in a folder of its version's name.
#[derive(Clone, Debug)]
pub struct OwnToolchains {
    /// That folder.
    pub folder: PathBuf,
    /// The parts of the compiler that serves.
    pub archives: &'static [Archive],
}

/// A compiler that is laid whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnToolchain {
    /// Its folder, by its path without links.
    root: PathBuf,
    /// The home of its cargo, by its path without links.
    home: PathBuf,
}

impl OwnToolchains {
    /// Those in the update's folder `builds`; none on a system for which this program names no archives: there the machine's
    /// own compiler serves.
    pub fn of(builds: &Path) -> Option<OwnToolchains> {
        cfg!(all(target_os = "macos", target_arch = "aarch64")).then(|| OwnToolchains {
            folder: builds.join("toolchains"),
            archives: &V1_100_1,
        })
    }

    /// The compiler that serves, fetched and unpacked by `runner` where it is not there yet. It gets its name once it is
    /// whole, and one caller at a time lays it.
    pub fn laid(
        &self,
        runner: &dyn CommandRunner,
    ) -> Result<OwnToolchain, ToolchainError> {
        let version = Compiler::SERVES.version();
        let laid = self.folder.join(version);
        fs::create_dir_all(&self.folder).map_err(io_at(&self.folder))?;
        let lock = self.folder.join("lock");
        let held = FileLock::open(&lock).map_err(io_at(&lock))?;
        if !laid.try_exists().map_err(io_at(&laid))? {
            let half = self.folder.join(format!("{version}.half"));
            fs::remove_dir_all(&half).if_there().map_err(io_at(&half))?;
            fs::create_dir(&half).map_err(io_at(&half))?;
            for archive in self.archives {
                archive.unpack(&half, runner)?;
            }
            fs::rename(&half, &laid).map_err(io_at(&laid))?;
        }
        drop(held);
        let folder = self.folder.canonicalize().map_err(io_at(&self.folder))?;
        Ok(OwnToolchain {
            root: laid.canonicalize().map_err(io_at(&laid))?,
            home: folder.join("cargo-home"),
        })
    }
}

impl Archive {
    /// Fetches it and unpacks its files into `root`, once its SHA-256 is the one named here.
    fn unpack(
        &self,
        root: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<(), ToolchainError> {
        let fetch = CurlCall::to(self.url, FETCH)
            .by(Path::new(CURL))
            .flag("fail")
            .text("proto", "=https")
            .number("connect-timeout", CONNECT.as_secs())
            .number("max-filesize", LARGEST)
            .command(CONNECT);
        let bytes = runner.run(&fetch)?.checked()?.stdout;
        let got = hex::encode(Sha256::digest(&bytes));
        if got != self.sha256 {
            return Err(ToolchainError::Other {
                url: self.url,
                got,
                named: self.sha256,
            });
        }
        let file = root.with_extension("tar.xz");
        fs::write(&file, bytes).map_err(io_at(&file))?;
        // Below the archive's own folder and the part's lie the files; beside the part's lies an installer, which stays out.
        let words = [
            TAR,
            "-xf",
            &file.to_string_lossy(),
            "-C",
            &root.to_string_lossy(),
            "--strip-components",
            "2",
        ]
        .map(str::to_owned);
        runner.run(&Command::new(words, UNPACK))?.checked()?;
        fs::remove_file(&file).map_err(io_at(&file))
    }
}

impl OwnToolchain {
    /// Its folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Its cargo.
    pub fn cargo(&self) -> PathBuf {
        self.root.join("bin").join("cargo")
    }

    /// `env` for a program that may start cargo: this compiler and no other, whatever the caller's settings name.
    pub fn env(&self, env: Env) -> Env {
        let bin = self.root.join("bin");
        let mut env = env.with_compiler(&bin).without_toolchain();
        for (name, path) in [
            ("CARGO_HOME", self.home.clone()),
            ("RUSTC", bin.join("rustc")),
            ("RUSTDOC", bin.join("rustdoc")),
        ] {
            env.0.insert(OsString::from(name), path.into());
        }
        env
    }
}

/// An error at `path`.
fn io_at(path: &Path) -> impl Fn(io::Error) -> ToolchainError {
    move |source| ToolchainError::Io {
        path: path.to_owned(),
        source,
    }
}
