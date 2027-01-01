//! The compiler that reads every Rust project.

use std::{
    env,
    io,
    os::unix::process::CommandExt as _,
    path::{
        Path,
        PathBuf,
    },
    process,
};

/// A version of the compiler that this program builds with. A clippy of ours, in `clippy/<version>`, links the compiler
/// itself, so it reads code with its own version alone, whatever version the project names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compiler {
    /// Rust 1.100.1.
    V1_100_1,
    /// Rust 1.101.0.
    V1_101_0,
}

impl Compiler {
    /// The one that reads the projects.
    pub const SERVES: Compiler = Compiler::V1_101_0;

    /// Those that build a version of co: the one that reads the projects, and the one before it. One commit of co moves its
    /// `rust-toolchain.toml`, the folder of its clippy and [`Compiler::SERVES`] to the next one together: a build takes the
    /// clippy from the folder of the compiler that the commit names.
    pub const KNOWN: [Compiler; 2] = [Compiler::SERVES, Compiler::V1_100_1];

    /// Its number, by which rustup and the folder of its clippy name it.
    pub const fn version(self) -> &'static str {
        match self {
            Compiler::V1_100_1 => "1.100.1",
            Compiler::V1_101_0 => "1.101.0",
        }
    }

    /// Its clippy: the one that `CO_CLIPPY` names, else the one beside `program`.
    pub fn clippy_beside(self, program: &Path) -> PathBuf {
        let beside = || program.with_file_name(format!("co-clippy-{}", self.version()));
        env::var_os(CLIPPY).map_or_else(beside, PathBuf::from)
    }
}

/// The variable that names the clippy, by which cargo's wrapper knows whom it hands over to.
pub const CLIPPY: &str = "CO_CLIPPY";

/// The variable that names the clippy which co's own tests read code with, as they are built.
pub const TESTED_CLIPPY: &str = "TESTED_CLIPPY";

/// Hands over to the clippy where cargo called this program in the compiler's place; none where somebody else called it.
/// The clippy links libraries of the compiler, and the system tells nobody where they are whom a program of its own
/// starts, such as its sandbox: so the last program before the clippy tells it.
pub fn hand_over() -> Option<io::Error> {
    let clippy = env::var_os(CLIPPY)?;
    let words: Vec<_> = env::args_os().skip(1).collect();
    // Cargo names the compiler first: `<toolchain>/bin/rustc`.
    let rustc = Path::new(words.first()?);
    if !rustc.ends_with("bin/rustc") {
        return None;
    }
    let root = rustc.parent().and_then(Path::parent).map(Path::to_owned);
    let search = match cfg!(target_os = "macos") {
        true => "DYLD_LIBRARY_PATH",
        false => "LD_LIBRARY_PATH",
    };
    let mut command = process::Command::new(clippy);
    command.args(words);
    if let Some(root) = root {
        command.env(search, root.join("lib")).env("SYSROOT", root);
    }
    Some(command.exec())
}
