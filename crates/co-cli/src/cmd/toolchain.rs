//! The compiler that this program starts for the company: rustc and cargo in a folder of its own, laid from the archives of
//! the Rust project, each taken by its SHA-256.

use std::{
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_callers::Compiler;
use co_core::{
    Command,
    CommandRunner,
    Env,
    IfThere as _,
    RunError,
};
use co_run::{
    PastBuilds as _,
    ProgramFolders,
    WithoutToolchain as _,
};
use co_sys::FileLock;
use thiserror::Error;

use super::update::fetch::{
    Download,
    FetchError,
};

/// How long the unpacking of one may take.
const UNPACK: Duration = Duration::from_secs(5 * 60);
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

/// The same of [`Compiler::V1_101_0`], of https://static.rust-lang.org/dist/channel-rust-1.101.0.toml.
const V1_101_0: [Archive; 5] = [
    Archive {
        url: "https://static.rust-lang.org/dist/2026-12-24/rustc-1.101.0-aarch64-apple-darwin.tar.xz",
        sha256: "363255fc6383e76914f449499d3262fffa7cedbd1f3141f43a042656372ed1f4",
    },
    Archive {
        url: "https://static.rust-lang.org/dist/2026-12-24/cargo-1.101.0-aarch64-apple-darwin.tar.xz",
        sha256: "b0605e3bfa84d23e6566f91c8b7451b75f45ea20bb43ebb86c646c48ddfc6d37",
    },
    Archive {
        url: "https://static.rust-lang.org/dist/2026-12-24/rust-std-1.101.0-aarch64-apple-darwin.tar.xz",
        sha256: "7122678529507c84881fe191fa2be6d28014b9cbf73723853d161680bffe2b0d",
    },
    Archive {
        url: "https://static.rust-lang.org/dist/2026-12-24/rustc-dev-1.101.0-aarch64-apple-darwin.tar.xz",
        sha256: "cc302b0e7e72d17c40c621b25aa2dafd634db6f08fe28a73260bb9597c6be6b4",
    },
    Archive {
        url: "https://static.rust-lang.org/dist/2026-12-24/llvm-tools-1.101.0-aarch64-apple-darwin.tar.xz",
        sha256: "eefa29c768842aa2f5276cd81eab1d6406f92e500a31b3f8016be0c092f6ef7e",
    },
];

/// Why the compiler is not there.
#[derive(Debug, Error)]
pub enum ToolchainError {
    /// An archive did not come, or another file came.
    #[error("the compiler was not laid: {0}")]
    Fetch(#[from] FetchError),
    /// An archive did not unpack.
    #[error("the compiler was not laid: {0}")]
    Run(#[from] RunError),
    /// A file or folder did not read, write or go.
    #[error("the compiler was not laid: {}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// The folder of the compilers in that of the update.
pub(crate) const TOOLCHAINS: &str = "toolchains";

/// The compilers in a folder that this program alone writes, each in a folder of its version's name.
#[derive(Clone, Debug)]
pub struct OwnToolchains {
    /// That folder.
    pub folder: PathBuf,
    /// The one of them that is laid.
    pub compiler: Compiler,
    /// Its parts.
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
    /// Those in the update's folder `builds`, of which the one that serves is laid; none on a system for which this program names no archives: there the machine's
    /// own compiler serves.
    pub fn of(builds: &Path) -> Option<OwnToolchains> {
        cfg!(all(target_os = "macos", target_arch = "aarch64")).then(|| OwnToolchains {
            folder: builds.join(TOOLCHAINS),
            compiler: Compiler::SERVES,
            archives: Archive::parts(Compiler::SERVES),
        })
    }

    /// The same folder, in which `compiler` is laid.
    pub fn with(&self, compiler: Compiler) -> OwnToolchains {
        OwnToolchains {
            folder: self.folder.clone(),
            compiler,
            archives: Archive::parts(compiler),
        }
    }

    /// The compiler, fetched and unpacked by `runner` where it is not there yet. It gets its name once it is
    /// whole, and one caller at a time lays it.
    pub fn laid(
        &self,
        runner: &dyn CommandRunner,
    ) -> Result<OwnToolchain, ToolchainError> {
        let version = self.compiler.version();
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

    /// Removes each compiler from the folder but the one that serves and those of `named`. Whoever needs one of them again
    /// lays it anew.
    pub fn keep(&self, named: &[Compiler]) -> Result<(), ToolchainError> {
        let Some(folders) = fs::read_dir(&self.folder)
            .if_there()
            .map_err(io_at(&self.folder))?
        else {
            return Ok(());
        };
        let lock = self.folder.join("lock");
        let held = FileLock::open(&lock).map_err(io_at(&lock))?;
        for folder in folders {
            let folder = folder.map_err(io_at(&self.folder))?.file_name();
            let stays = |compiler: &Compiler| folder == compiler.version();
            let is_one = folder
                .to_str()
                .is_some_and(|name| name.split('.').all(|n| n.parse::<u32>().is_ok()));
            if is_one && !named.iter().chain([&Compiler::SERVES]).any(stays) {
                let old = self.folder.join(&folder);
                fs::remove_dir_all(&old).map_err(io_at(&old))?;
            }
        }
        drop(held);
        Ok(())
    }
}

impl Archive {
    /// The parts of `compiler`.
    const fn parts(compiler: Compiler) -> &'static [Archive] {
        match compiler {
            Compiler::V1_100_1 => &V1_100_1,
            Compiler::V1_101_0 => &V1_101_0,
        }
    }

    /// Fetches it and unpacks its files into `root`, once its SHA-256 is the one named here.
    fn unpack(
        &self,
        root: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<(), ToolchainError> {
        let bytes = Download::of(self.url).by(Path::new(CURL)).pinned(
            self.sha256,
            &Env::current(),
            runner,
        )?;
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

    /// `env` for a program that may start cargo: this compiler and no other, whatever the caller's settings name, and the
    /// programs of `folders` but rustup's.
    pub fn env(&self, env: Env, folders: &ProgramFolders) -> Env {
        let bin = self.root.join("bin");
        let mut env = env.with_compiler(&bin, folders).without_toolchain();
        for flags in ["RUSTFLAGS", "RUSTDOCFLAGS"] {
            env.0.remove(OsStr::new(flags));
        }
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
